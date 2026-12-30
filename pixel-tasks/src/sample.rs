//! Reads processes and hardware counters from /proc and /sys; rates are differences between two samples.
use std::{collections::{HashMap, HashSet}, fs, os::unix::fs::MetadataExt, path::Path, time::Instant};

/// A process is a pid plus its start time, so a reused pid is never mistaken for the old process.
pub type Id = (i32, u64);

#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: i32, pub ppid: i32, pub start: u64, pub name: String, pub uid: u32, pub state: char, pub threads: u32, pub nice: i32,
    /// Percent of the whole processor.
    pub cpu: f64,
    /// Private memory in bytes (resident minus shared).
    pub mem: u64,
    /// Bytes per second, read + written.
    pub disk: f64, pub gpu: f64,
}
impl Proc { pub fn id(&self) -> Id { (self.pid, self.start) } }

#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub cpu: f64, pub cores: Vec<f64>, pub mhz: f64, pub load: String, pub uptime: u64,
    pub mem_total: u64, pub mem_used: u64, pub cached: u64, pub swap_total: u64, pub swap_used: u64,
    pub read: f64, pub write: f64, pub down: f64, pub up: f64, pub gpu: f64, pub gpu_mhz: Option<u64>,
    pub temps: Vec<(String, f64)>, pub fan: Option<u64>, pub batteries: Vec<(String, u64, String, f64)>,
}
impl Machine { pub fn mem(&self) -> f64 { pct(self.mem_used as f64, self.mem_total as f64) } }

#[derive(Default)]
struct Before { ticks: u64, io: u64, gpu: u64 }

#[derive(Default)]
pub struct Sampler {
    before: HashMap<Id, Before>, cpu: Vec<(u64, u64)>, disk: (u64, u64), net: (u64, u64), last: Option<Instant>,
    drm: HashSet<Id>, round: u32,
}

pub fn read(p: impl AsRef<Path>) -> String { fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default() }
fn number(p: impl AsRef<Path>) -> Option<u64> { read(p).trim().parse().ok() }
fn pct(a: f64, b: f64) -> f64 { if b > 0. { (a / b * 100.).clamp(0., 100.) } else { 0. } }
fn entries(p: &str) -> impl Iterator<Item = fs::DirEntry> { fs::read_dir(p).into_iter().flatten().flatten() }
pub fn pids() -> impl Iterator<Item = i32> { entries("/proc").filter_map(|e| e.file_name().to_str()?.parse().ok()) }

/// Parses /proc/pid/stat. The name is in parentheses and may itself hold spaces and parentheses.
pub fn parse_stat(s: &str) -> Option<(Proc, u64)> {
    let (a, z) = (s.find('(')?, s.rfind(')')?);
    let f: Vec<&str> = s.get(z + 1..)?.split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok());
    let p = Proc {
        pid: s[..a].trim().parse().ok()?, name: s[a + 1..z].into(), state: f.first()?.chars().next()?, ppid: n(1)? as i32,
        nice: n(16)? as i32, threads: n(17)? as u32, start: n(19)? as u64, ..Default::default()
    };
    Some((p, (n(11)? + n(12)?) as u64))
}
pub fn start_of(pid: i32) -> Option<u64> { parse_stat(&read(format!("/proc/{pid}/stat"))).map(|p| p.0.start) }

/// The kernel cuts names to 15 characters; the command line has the rest.
fn full_name(pid: i32, short: String) -> String {
    if short.len() < 15 { return short }
    let c = read(format!("/proc/{pid}/cmdline"));
    c.split('\0').take(2).filter_map(|a| a.rsplit('/').next()).find(|b| b.starts_with(&short)).map(|b| b.split(' ').next().unwrap_or(b).to_string()).unwrap_or(short)
}

/// Nanoseconds of GPU time from the DRM entries in fdinfo, each client counted once.
fn gpu_time(pid: i32) -> Option<u64> {
    let mut seen = HashSet::new();
    let mut sum = None;
    for e in entries(&format!("/proc/{pid}/fd")) {
        if !fs::read_link(e.path()).is_ok_and(|l| l.starts_with("/dev/dri")) { continue }
        let (id, ns) = parse_fdinfo(&read(format!("/proc/{pid}/fdinfo/{}", e.file_name().to_string_lossy())));
        if seen.insert(id) { *sum.get_or_insert(0) += ns }
    }
    sum
}
fn parse_fdinfo(s: &str) -> (String, u64) {
    let mut r = (String::new(), 0);
    for (k, v) in s.lines().filter_map(|l| l.split_once(':')) {
        if k == "drm-client-id" { r.0 = v.trim().into() }
        else if k.starts_with("drm-engine-") && !k.starts_with("drm-engine-capacity") { r.1 += v.trim().trim_end_matches(" ns").parse::<u64>().unwrap_or(0) }
    }
    r
}

impl Sampler {
    pub fn sample(&mut self) -> (Machine, Vec<Proc>) {
        let now = Instant::now();
        let secs = self.last.replace(now).map(|l| now.duration_since(l).as_secs_f64()).filter(|s| *s > 0.01);
        let rate = |new: u64, old: u64| secs.map_or(0., |s| new.saturating_sub(old) as f64 / s);
        let mut m = self.machine(&rate);
        let (page, hz) = unsafe { (libc::sysconf(libc::_SC_PAGESIZE) as u64, libc::sysconf(libc::_SC_CLK_TCK) as f64) };
        let cores = m.cores.len().max(1) as f64;
        let look_for_gpu = self.round % 8 == 0; // walking every descriptor is slow, new GPU users can wait a few rounds
        self.round += 1;
        let (mut out, mut before) = (vec![], HashMap::new());
        for pid in pids() {
            let Some((mut p, ticks)) = parse_stat(&read(format!("/proc/{pid}/stat"))) else { continue };
            p.uid = fs::metadata(format!("/proc/{pid}")).map(|m| m.uid()).unwrap_or(0);
            p.name = full_name(pid, p.name);
            let statm: Vec<u64> = read(format!("/proc/{pid}/statm")).split(' ').filter_map(|v| v.trim().parse().ok()).collect();
            if let [_, rss, shared, ..] = statm[..] { p.mem = rss.saturating_sub(shared) * page }
            let io = read(format!("/proc/{pid}/io")).lines().filter_map(|l| l.strip_prefix("read_bytes: ").or(l.strip_prefix("write_bytes: "))?.parse::<u64>().ok()).sum();
            let mut gpu = 0;
            if look_for_gpu || self.drm.contains(&p.id()) {
                match gpu_time(pid) { Some(t) => { gpu = t; self.drm.insert(p.id()); } None => { self.drm.remove(&p.id()); } }
            }
            if let Some(b) = self.before.get(&p.id()) {
                p.cpu = (rate(ticks, b.ticks) / hz / cores * 100.).min(100.);
                p.disk = rate(io, b.io);
                if b.gpu > 0 { p.gpu = (rate(gpu, b.gpu) / 1e7).min(100.) }
            }
            before.insert(p.id(), Before { ticks, io, gpu });
            out.push(p);
        }
        self.drm.retain(|i| before.contains_key(i));
        self.before = before;
        m.gpu = out.iter().map(|p| p.gpu).sum::<f64>().min(100.);
        (m, out)
    }

    fn machine(&mut self, rate: &dyn Fn(u64, u64) -> f64) -> Machine {
        let mut m = Machine::default();
        let cpu: Vec<(u64, u64)> = read("/proc/stat").lines().take_while(|l| l.starts_with("cpu")).map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|v| v.parse().ok()).collect();
            let all: u64 = v.iter().sum();
            (all - v.get(3).unwrap_or(&0) - v.get(4).unwrap_or(&0), all)
        }).collect();
        let used: Vec<f64> = cpu.iter().enumerate().map(|(i, c)| self.cpu.get(i).map_or(0., |o| pct(c.0.saturating_sub(o.0) as f64, c.1.saturating_sub(o.1) as f64))).collect();
        if let [all, cores @ ..] = &used[..] { m.cpu = *all; m.cores = cores.to_vec() }
        self.cpu = cpu;
        let mhz: Vec<u64> = entries("/sys/devices/system/cpu").filter_map(|e| number(e.path().join("cpufreq/scaling_cur_freq"))).collect();
        if !mhz.is_empty() { m.mhz = mhz.iter().sum::<u64>() as f64 / mhz.len() as f64 / 1000. }
        m.load = read("/proc/loadavg").split(' ').take(3).collect::<Vec<_>>().join(" ");
        m.uptime = read("/proc/uptime").split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mi: HashMap<String, u64> = read("/proc/meminfo").lines().filter_map(|l| { let (k, v) = l.split_once(':')?; Some((k.into(), v.trim().trim_end_matches(" kB").parse::<u64>().ok()? * 1024)) }).collect();
        let g = |k: &str| mi.get(k).copied().unwrap_or(0);
        m.mem_total = g("MemTotal"); m.mem_used = m.mem_total.saturating_sub(g("MemAvailable")); m.cached = g("Cached");
        m.swap_total = g("SwapTotal"); m.swap_used = m.swap_total.saturating_sub(g("SwapFree"));
        // only real devices: loops, zram, bridges and tunnels would count the same bytes twice
        let mut d = (0, 0);
        for l in read("/proc/diskstats").lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() > 9 && Path::new("/sys/block").join(f[2]).join("device").exists() { d.0 += f[5].parse().unwrap_or(0) * 512; d.1 += f[9].parse().unwrap_or(0) * 512 }
        }
        let mut n = (0, 0);
        for (k, v) in read("/proc/net/dev").lines().filter_map(|l| l.split_once(':')) {
            let f: Vec<u64> = v.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if f.len() > 8 && Path::new("/sys/class/net").join(k.trim()).join("device").exists() { n.0 += f[0]; n.1 += f[8] }
        }
        (m.read, m.write, m.down, m.up) = (rate(d.0, self.disk.0), rate(d.1, self.disk.1), rate(n.0, self.net.0), rate(n.1, self.net.1));
        self.disk = d; self.net = n;
        m.gpu_mhz = entries("/sys/class/drm").find_map(|e| number(e.path().join("gt_act_freq_mhz")));
        for e in entries("/sys/class/hwmon") {
            let p = e.path();
            let label = match read(p.join("name")).trim() { "coretemp" | "k10temp" | "zenpower" => "Procesor", "nvme" | "drivetemp" => "Dysk", "amdgpu" | "nouveau" => "Karta graficzna", n if n.starts_with("iwlwifi") => "Wi-Fi", _ => "" };
            if let (false, Some(t)) = (label.is_empty(), number(p.join("temp1_input"))) { m.temps.push((label.into(), t as f64 / 1000.)) }
            if m.fan.is_none() { m.fan = number(p.join("fan1_input")) }
        }
        m.temps.sort_by(|a, b| a.0.cmp(&b.0));
        for e in entries("/sys/class/power_supply") {
            let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if let (true, Some(c)) = (n.starts_with("BAT"), number(p.join("capacity"))) {
                let state = match read(p.join("status")).trim() { "Charging" => "ładuje się", "Discharging" => "w użyciu", "Full" => "pełna", _ => "czeka" };
                m.batteries.push((n, c, state.into(), number(p.join("power_now")).unwrap_or(0) as f64 / 1e6));
            }
        }
        m.batteries.sort_by(|a, b| a.0.cmp(&b.0));
        m
    }
}

pub fn users() -> HashMap<u32, String> {
    read("/etc/passwd").lines().filter_map(|l| { let f: Vec<&str> = l.split(':').collect(); Some((f.get(2)?.parse().ok()?, f[0].to_string())) }).collect()
}

pub fn bytes(b: f64) -> String {
    let (mut v, mut u) = (b, 0);
    while v >= 1000. && u < 4 { v /= 1024.; u += 1 }
    format!("{v:.*} {}", (u > 0 && v < 100.) as usize, ["B", "kB", "MB", "GB", "TB"][u]).replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn stat_with_odd_name() {
        let (p, t) = parse_stat("42 (a) b (c) S 7 42 42 0 -1 4194304 1 0 0 0 30 12 0 0 20 5 3 0 9000 1 2 3").unwrap();
        assert_eq!((p.pid, p.name.as_str(), p.ppid, p.nice, p.threads, p.start, t), (42, "a) b (c", 7, 5, 3, 9000, 42));
        assert!(parse_stat("").is_none() && parse_stat("1 (x").is_none() && parse_stat("1 (x) S").is_none());
    }
    #[test] fn fdinfo() { assert_eq!(parse_fdinfo("drm-driver:\ti915\ndrm-client-id:\t9\ndrm-engine-render:\t100 ns\ndrm-engine-copy:\t5 ns\ndrm-engine-capacity-video:\t2\n"), ("9".into(), 105)) }
    #[test] fn sizes() { assert_eq!((bytes(0.), bytes(1536.), bytes(5e8)), ("0 B".into(), "1,5 kB".into(), "477 MB".into())) }
    #[test] fn busy_process_shows_up() {
        let mut c = std::process::Command::new("sh").args(["-c", "while :; do :; done"]).spawn().unwrap();
        let mut s = Sampler::default();
        s.sample();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let (m, l) = s.sample();
        c.kill().unwrap(); c.wait().unwrap();
        let p = l.iter().find(|p| p.pid == c.id() as i32).unwrap();
        // one busy loop is about one core
        let core = 100. / m.cores.len() as f64;
        assert!(p.cpu > core * 0.4 && p.cpu < core * 1.3, "{} of {core}", p.cpu);
        assert!(m.cpu > 0. && m.mem_used > 0 && m.mem_used < m.mem_total);
    }
}
