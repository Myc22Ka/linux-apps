//! Animated wallpaper: mpv drawn inside the xfdesktop window, paused when nobody can see it.
use crate::config::{asset, Config};
use gtk::{gdk, glib, prelude::*};
use std::{fs, io::{Read, Write}, os::unix::{net::UnixStream, process::CommandExt}, path::{Path, PathBuf}};
use std::{process::{Child, Command, Stdio}, time::{Duration, Instant}};
use x11rb::{connection::Connection, protocol::xproto::*, rust_connection::RustConnection};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
struct Atoms { clients: Atom, active: Atom, state: Atom, vert: Atom, horz: Atom, full: Atom, hidden: Atom }

pub struct Wallpaper {
    conn: RustConnection,
    root: Window,
    a: Atoms,
    mpv: Option<Child>,
    started: Instant,
    failures: u32,
    win: Window,
    paused: bool,
    video: PathBuf,
    sock: PathBuf,
}

pub fn covers(state: &[Atom], vert: Atom, horz: Atom, full: Atom, hidden: Atom) -> bool {
    let has = |a| state.contains(&a);
    !has(hidden) && (has(full) || (has(vert) && has(horz)))
}

pub fn on_ac() -> bool {
    let read = |p: PathBuf| fs::read_to_string(p).unwrap_or_default().trim().to_string();
    fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|e| e.path())
        .find(|p| read(p.join("type")) == "Mains").is_none_or(|p| read(p.join("online")) == "1")
}

fn xfconf(args: &[&str]) -> String {
    Command::new("xfconf-query").args(["-c", "xfce4-desktop"]).args(args).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}
/// Hides XFCE's own icons; returns the previous style if they were visible.
pub fn hide_xfce_icons() -> Option<i32> {
    let old = xfconf(&["-p", "/desktop-icons/style"]).parse().unwrap_or(2);
    if old != 0 { set_xfce_icons(0) }
    (old != 0).then_some(old)
}
pub fn set_xfce_icons(style: i32) { xfconf(&["-p", "/desktop-icons/style", "-n", "-t", "int", "-s", &style.to_string()]); }

fn video_path(cfg: &Config) -> PathBuf { if cfg.video.is_empty() { asset("night-lake.mp4") } else { cfg.video.clone().into() } }

/// A still of the scene, used as the regular XFCE wallpaper while the animation is off.
fn set_still(video: &Path) {
    let Some(mon) = gdk::Display::default().and_then(|d| d.primary_monitor().or_else(|| d.monitor(0))) else { return };
    let (w, h) = (mon.geometry().width() * mon.scale_factor(), mon.geometry().height() * mon.scale_factor());
    let still = if video == asset("night-lake.mp4") { asset("night-lake.png") } else {
        let dir = glib::user_cache_dir().join("pixel-desktop");
        let stamp = fs::metadata(video).and_then(|m| m.modified()).ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let p = dir.join(format!("{}-{stamp}-{w}x{h}.png", video.file_stem().unwrap_or_default().to_string_lossy()));
        if !p.exists() {
            let _ = fs::create_dir_all(dir);
            let _ = Command::new("ffmpeg").args(["-v", "error", "-y", "-i"]).arg(video).args(["-frames:v", "1", "-vf",
                &format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}")]).arg(&p).status();
        }
        p
    };
    if !still.exists() { return }
    let list = xfconf(&["-l"]);
    let mut props: Vec<String> = list.lines().filter(|l| l.ends_with("/last-image")).map(Into::into).collect();
    if props.is_empty() {
        props = mon.model().map(|m| format!("/backdrop/screen0/monitor{m}/workspace0/last-image")).into_iter().collect();
    }
    for p in props { xfconf(&["-p", &p, "-n", "-t", "string", "-s", &still.to_string_lossy()]); }
}

impl Wallpaper {
    pub fn new() -> Res<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atom = |n: &str| -> Res<Atom> { Ok(conn.intern_atom(false, n.as_bytes())?.reply()?.atom) };
        let a = Atoms { clients: atom("_NET_CLIENT_LIST")?, active: atom("_NET_ACTIVE_WINDOW")?, state: atom("_NET_WM_STATE")?,
            vert: atom("_NET_WM_STATE_MAXIMIZED_VERT")?, horz: atom("_NET_WM_STATE_MAXIMIZED_HORZ")?,
            full: atom("_NET_WM_STATE_FULLSCREEN")?, hidden: atom("_NET_WM_STATE_HIDDEN")? };
        Ok(Wallpaper { conn, root, a, mpv: None, started: Instant::now(), failures: 0, win: 0, paused: false,
            video: PathBuf::new(), sock: glib::user_runtime_dir().join("pixel-desktop-mpv.sock") })
    }

    fn prop32(&self, w: Window, p: Atom, t: AtomEnum) -> Vec<u32> {
        self.conn.get_property(false, w, p, t, 0, 4096).ok().and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }
    fn desktop_window(&self) -> Window {
        self.prop32(self.root, self.a.clients, AtomEnum::WINDOW).into_iter().find(|&w| {
            self.conn.get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64).ok().and_then(|c| c.reply().ok())
                .is_some_and(|r| r.value.starts_with(b"xfdesktop\0"))
        }).unwrap_or(0)
    }
    fn covered(&self) -> bool {
        let Some(&w) = self.prop32(self.root, self.a.active, AtomEnum::WINDOW).first().filter(|&&w| w != 0) else { return false };
        covers(&self.prop32(w, self.a.state, AtomEnum::ATOM), self.a.vert, self.a.horz, self.a.full, self.a.hidden)
    }
    fn set_pause(&self, v: bool) -> std::io::Result<()> {
        let mut s = UnixStream::connect(&self.sock)?;
        s.set_read_timeout(Some(Duration::from_millis(300)))?;
        writeln!(s, r#"{{"command":["set_property","pause",{v}]}}"#)?;
        s.read(&mut [0; 256]).map(|_| ())
    }
    pub fn stop(&mut self) {
        if let Some(mut c) = self.mpv.take() {
            unsafe { libc::kill(c.id() as i32, libc::SIGTERM); }
            let _ = c.wait();
        }
    }
    fn start(&mut self, pause: bool) {
        self.started = Instant::now();
        self.paused = pause;
        let mut cmd = Command::new("mpv");
        cmd.args(["--no-config", "--hwdec=auto-safe", "--vo=gpu", "--profile=fast", "--loop-file=inf", "--panscan=1", "--no-audio",
            "--no-osc", "--no-osd-bar", "--osd-level=0", "--no-input-default-bindings", "--input-vo-keyboard=no", "--input-cursor=no",
            "--cursor-autohide=no", "--stop-screensaver=no", "--load-scripts=no", "--ytdl=no", "--really-quiet"])
            .arg(format!("--wid={}", self.win)).arg(format!("--input-ipc-server={}", self.sock.display()))
            .arg(format!("--pause={}", if pause { "yes" } else { "no" })).arg("--").arg(&self.video).stdin(Stdio::null());
        // mpv must not outlive us, even after a crash
        unsafe { cmd.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
        match cmd.spawn() { Ok(c) => self.mpv = Some(c), Err(e) => { eprintln!("mpv: {e}"); self.failures += 1 } }
    }

    /// Called every few seconds and after each settings change.
    pub fn tick(&mut self, cfg: &Config) {
        let video = video_path(cfg);
        if video != self.video { self.stop(); set_still(&video); self.video = video; self.failures = 0; }
        if !cfg.wallpaper { self.failures = 0; return self.stop() }
        let want = (cfg.pause_on_battery && !on_ac()) || (cfg.pause_when_covered && self.covered());
        if self.mpv.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
            self.mpv = None;
            self.failures = if self.started.elapsed() < Duration::from_secs(20) { self.failures + 1 } else { 0 };
        }
        let win = self.desktop_window();
        if win != self.win { self.stop(); self.win = win }
        if self.mpv.is_none() {
            if win != 0 && self.failures < 4 && self.video.exists() { self.start(want) }
        } else if want != self.paused && self.set_pause(want).is_ok() { self.paused = want }
    }
}
impl Drop for Wallpaper { fn drop(&mut self) { self.stop() } }

#[cfg(test)]
mod tests {
    use super::covers;
    #[test]
    fn covered_states() {
        assert!(covers(&[1, 2], 1, 2, 3, 4));
        assert!(covers(&[3], 1, 2, 3, 4));
        assert!(!covers(&[1], 1, 2, 3, 4));
        assert!(!covers(&[1, 2, 4], 1, 2, 3, 4));
        assert!(!covers(&[], 1, 2, 3, 4));
    }
}
