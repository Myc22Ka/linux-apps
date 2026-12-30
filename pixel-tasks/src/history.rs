//! Usage over the last 30 days: one text file per day, one line per sample.
use crate::sample::{read, Machine, Proc};
use std::{collections::HashMap, fs, io::Write, os::{fd::AsRawFd, unix::fs::{DirBuilderExt, OpenOptionsExt}}, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

pub const EVERY: u64 = 15;
const DAYS: u64 = 30;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point { pub time: u64, pub cpu: f64, pub mem: f64, pub gpu: f64, pub top: Vec<(String, f64)> }

pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
pub fn dir() -> PathBuf { gtk::glib::user_data_dir().join("pixel-tasks") }

pub fn point(m: &Machine, procs: &[Proc]) -> Point {
    let mut by: HashMap<&str, f64> = HashMap::new();
    for p in procs { *by.entry(&p.name).or_default() += p.cpu }
    let mut top: Vec<(String, f64)> = by.into_iter().filter(|t| t.1 >= 0.1).map(|(n, c)| (n.replace(['\t', '\n'], " "), c)).collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top.truncate(5);
    Point { time: now(), cpu: m.cpu, mem: m.mem(), gpu: m.gpu, top }
}
fn line(p: &Point) -> String {
    let mut s = format!("{}\t{:.1}\t{:.1}\t{:.1}", p.time, p.cpu, p.mem, p.gpu);
    for (n, c) in &p.top { s += &format!("\t{n}\t{c:.1}") }
    s + "\n"
}
fn parse(l: &str) -> Option<Point> {
    let f: Vec<&str> = l.split('\t').collect();
    let n = |i: usize| f.get(i)?.parse::<f64>().ok();
    Some(Point { time: f[0].parse().ok()?, cpu: n(1)?, mem: n(2)?, gpu: n(3)?, top: f[4..].chunks_exact(2).filter_map(|c| Some((c[0].into(), c[1].parse().ok()?))).collect() })
}

/// Held by whichever process records, so the window and the background recorder never write twice.
pub struct Lock(#[allow(dead_code)] fs::File);
pub fn lock(dir: &Path) -> Option<Lock> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).ok()?;
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(dir.join("lock")).ok()?;
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(Lock(f))
}
fn day_files(dir: &Path) -> Vec<(u64, PathBuf)> {
    let mut v: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("day-")?.strip_suffix(".tsv")?.parse().ok()?, e.path()))).collect();
    v.sort();
    v
}
pub fn save(dir: &Path, p: &Point, _held: &Lock) -> std::io::Result<()> {
    let day = p.time / 86400;
    let path = dir.join(format!("day-{day}.tsv"));
    if !path.exists() { for (d, f) in day_files(dir) { if d + DAYS < day { let _ = fs::remove_file(f); } } }
    fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path)?.write_all(line(p).as_bytes())
}
pub fn load(dir: &Path, from: u64) -> Vec<Point> {
    day_files(dir).into_iter().filter(|(d, _)| *d >= from / 86400).flat_map(|(_, f)| read(f).lines().filter_map(parse).collect::<Vec<_>>()).filter(|p| p.time >= from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn saves_loads_and_forgets() {
        let d = std::env::temp_dir().join(format!("pixel-tasks-history-{}", std::process::id()));
        let l = lock(&d).unwrap();
        assert!(lock(&d).is_none(), "second recorder must not start");
        let p = |time| Point { time, cpu: 12.5, mem: 40., gpu: 0., top: vec![("Web Content".into(), 8.)] };
        let t = 100 * 86400;
        for x in [t, t + 15, t + 40 * 86400] { save(&d, &p(x), &l).unwrap() }
        fs::OpenOptions::new().append(true).open(d.join("day-140.tsv")).unwrap().write_all(b"broken\n\n12").unwrap();
        let all = load(&d, 0);
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(all, vec![p(t + 40 * 86400)]);
    }
}
