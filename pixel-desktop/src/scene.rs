//! Imports GIFs: converts them once to H.264, which the graphics chip can decode.
use gtk::{glib, prelude::*};
use std::{fs, hash::{DefaultHasher, Hash, Hasher}, io::Read, path::{Path, PathBuf}, process::Command};

pub fn is_gif(p: &Path) -> bool {
    let mut b = [0; 4];
    fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"GIF8"
}

fn run(cmd: &mut Command) -> Result<String, String> {
    let o = cmd.output().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if o.status.success() { return Ok(String::from_utf8_lossy(&o.stdout).trim().into()) }
    Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("nieznany błąd").into())
}

/// Extra repeats that make a short loop last at least ten seconds, so that mpv rarely has to rewind.
fn repeats(seconds: f64) -> u32 { if seconds > 0.01 { ((10. / seconds).ceil() - 1.).clamp(0., 200.) as u32 } else { 0 } }

/// Returns the converted video, reusing an earlier conversion of the same file.
pub fn import_gif(src: &Path, (w, h): (i32, i32), dir: &Path) -> Result<PathBuf, String> {
    let meta = fs::metadata(src).map_err(|e| e.to_string())?;
    let mut id = DefaultHasher::new();
    (src, meta.len(), meta.modified().ok(), w, h).hash(&mut id);
    let dir = dir.join(format!("{:016x}", id.finish()));
    let out = dir.join(src.file_stem().unwrap_or_default()).with_extension("mp4");
    if out.exists() { return Ok(out) }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let probe = run(Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width:format=duration", "-of", "default=nk=1:nw=1"]).arg(src))?;
    let mut lines = probe.lines();
    let width: i32 = lines.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let seconds: f64 = lines.next().and_then(|v| v.parse().ok()).unwrap_or(0.);
    let flags = if width < 640 { "neighbor" } else { "lanczos" }; // keep small pixel art crisp
    let (w, h) = (w / 2 * 2, h / 2 * 2);
    let tmp = dir.join("part.mp4");
    let done = run(Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-y", "-stream_loop", &repeats(seconds).to_string(), "-i"]).arg(src)
        .args(["-an", "-t", "120", "-vf", &format!("fps=25,scale={w}:{h}:force_original_aspect_ratio=increase:flags={flags}:out_color_matrix=bt709:out_range=tv,crop={w}:{h},format=yuv420p"),
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-bf", "0", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]).arg(&tmp))
        .and_then(|_| fs::rename(&tmp, &out).map_err(|e| e.to_string()));
    if done.is_err() { let _ = fs::remove_file(&tmp); let _ = fs::remove_dir(&dir); }
    done.map(|_| out)
}

/// Converts on another thread; `done` runs on the UI thread.
pub fn import(src: PathBuf, done: impl Fn(Result<PathBuf, String>) + 'static) {
    let size = gtk::gdk::Display::default().and_then(|d| d.primary_monitor().or_else(|| d.monitor(0)))
        .map_or((1920, 1080), |m| (m.geometry().width() * m.scale_factor(), m.geometry().height() * m.scale_factor()));
    let (tx, rx) = std::sync::mpsc::channel();
    let dir = glib::user_data_dir().join("pixel-desktop/scenes");
    std::thread::spawn(move || tx.send(import_gif(&src, size, &dir)));
    glib::timeout_add_local(std::time::Duration::from_millis(150), move || match rx.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        r => { done(r.unwrap_or_else(|_| Err("konwersja przerwana".into()))); glib::ControlFlow::Break }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_loops_are_repeated() {
        assert_eq!((repeats(1.), repeats(3.), repeats(30.), repeats(0.)), (9, 3, 0, 0));
    }
    #[test]
    fn converts_a_gif_once() {
        let d = std::env::temp_dir().join(format!("pixel-desktop-gif-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let gif = d.join("mój kot.gif");
        run(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=101x57:r=10:d=1"]).arg(&gif)).unwrap();
        assert!(is_gif(&gif));
        let out = import_gif(&gif, (640, 361), &d).unwrap();
        assert_eq!(out.file_name().unwrap(), "mój kot.mp4");
        let info = run(Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_name,width,height:format=duration", "-of", "csv=p=0:nk=1"]).arg(&out)).unwrap();
        let mut l = info.lines();
        assert_eq!(l.next(), Some("h264,640,360"));
        assert!((l.next().unwrap().parse::<f64>().unwrap() - 10.).abs() < 0.5, "{info}");
        let made = fs::metadata(&out).unwrap().modified().unwrap();
        assert_eq!(fs::metadata(import_gif(&gif, (640, 361), &d).unwrap()).unwrap().modified().unwrap(), made);
        fs::write(d.join("bad.gif"), "GIF8 broken").unwrap();
        assert!(import_gif(&d.join("bad.gif"), (640, 360), &d).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
