//! Things done to processes, and who uses a file or a port.
use crate::sample::{parse_stat, pids, read, start_of, Id};
use std::{collections::HashMap, fs, io, net::{Ipv4Addr, Ipv6Addr}, path::Path};

/// Runs `f` for each process that is still the same one; returns those that need administrator rights.
fn each(ids: &[Id], mut f: impl FnMut(i32) -> io::Result<()>) -> Vec<i32> {
    ids.iter().filter(|(p, s)| start_of(*p) == Some(*s)).filter(|(p, _)| matches!(f(*p), Err(e) if e.kind() == io::ErrorKind::PermissionDenied)).map(|i| i.0).collect()
}
fn check(r: i32) -> io::Result<()> { if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) } }
fn tasks(pid: i32) -> Vec<i32> { fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect() }

pub fn signal(ids: &[Id], sig: i32) -> Vec<i32> { each(ids, |p| check(unsafe { libc::kill(p, sig) })) }
pub fn renice(ids: &[Id], nice: i32) -> Vec<i32> { each(ids, |p| tasks(p).into_iter().try_for_each(|t| check(unsafe { libc::setpriority(libc::PRIO_PROCESS, t as _, nice) }))) }
pub fn set_cores(ids: &[Id], cores: &[usize]) -> Vec<i32> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for c in cores { unsafe { libc::CPU_SET(*c, &mut set) } }
    each(ids, |p| tasks(p).into_iter().try_for_each(|t| check(unsafe { libc::sched_setaffinity(t, std::mem::size_of_val(&set), &set) })))
}
pub fn cores(pid: i32) -> Vec<usize> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    unsafe { libc::sched_getaffinity(pid, std::mem::size_of_val(&set), &mut set) };
    (0..libc::CPU_SETSIZE as usize).filter(|c| unsafe { libc::CPU_ISSET(*c, &set) }).collect()
}

/// Those still running; a process that ended but was not collected by its parent does not count.
pub fn alive(ids: &[Id]) -> Vec<Id> {
    ids.iter().filter(|i| parse_stat(&read(format!("/proc/{}/stat", i.0))).is_some_and(|p| p.0.start == i.1 && p.0.state != 'Z')).copied().collect()
}

/// The processes and everything they started, children first.
pub fn with_children(ids: &[Id]) -> Vec<Id> {
    let all: Vec<_> = pids().filter_map(|p| parse_stat(&read(format!("/proc/{p}/stat"))).map(|p| p.0)).collect();
    let mut out = ids.to_vec();
    let mut i = 0;
    while i < out.len() {
        let up = out[i].0;
        for p in all.iter().filter(|p| p.ppid == up) { if !out.contains(&p.id()) { out.push(p.id()) } }
        i += 1;
    }
    out.reverse();
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conn { pub proto: &'static str, pub local: String, pub remote: String, pub state: &'static str, pub pid: i32, pub start: u64, pub name: String, pub uid: u32, pub key: u64 }

/// "0100007F:1F90" -> "127.0.0.1:8080"; IPv6 is four words, each in host byte order.
fn address(s: &str) -> Option<String> {
    let (ip, port) = s.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let words: Vec<[u8; 4]> = (0..ip.len() / 8).filter_map(|i| Some(u32::from_str_radix(ip.get(i * 8..i * 8 + 8)?, 16).ok()?.to_ne_bytes())).collect();
    let p = if port == 0 { "*".into() } else { port.to_string() };
    match words[..] {
        [w] => { let a = Ipv4Addr::from(w); Some(if a.is_unspecified() { format!("*:{p}") } else { format!("{a}:{p}") }) }
        [a, b, c, d] => {
            let v6 = Ipv6Addr::from(<[u8; 16]>::try_from([a, b, c, d].concat()).ok()?);
            Some(if v6.is_unspecified() { format!("*:{p}") } else if let Some(v4) = v6.to_ipv4_mapped() { format!("{v4}:{p}") } else { format!("[{v6}]:{p}") })
        }
        _ => None,
    }
}

pub fn connections() -> Vec<Conn> {
    let mut owner = HashMap::new();
    for pid in pids() {
        for e in fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten() {
            if let Some(i) = fs::read_link(e.path()).ok().and_then(|l| l.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u64>().ok()) { owner.entry(i).or_insert(pid); }
        }
    }
    let mut out = vec![];
    for (file, proto) in [("tcp", "TCP"), ("tcp6", "TCP6"), ("udp", "UDP"), ("udp6", "UDP6")] {
        for l in read(format!("/proc/net/{file}")).lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 10 { continue }
            let (Some(local), Some(remote)) = (address(f[1]), address(f[2])) else { continue };
            let state = match (proto.starts_with("UDP"), f[3]) { (true, "01") => "połączony", (true, _) => "otwarty", (_, "01") => "połączony", (_, "0A") => "nasłuchuje", (_, "02" | "03") => "łączy się", _ => "zamyka się" };
            let inode = f[9].parse().unwrap_or(0);
            let pid = owner.get(&inode).copied().unwrap_or(0);
            let p = parse_stat(&read(format!("/proc/{pid}/stat"))).map(|p| p.0);
            let key = { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); (proto, f[1], f[2], inode).hash(&mut h); h.finish() };
            out.push(Conn { proto, local, remote, state, pid, start: p.as_ref().map_or(0, |p| p.start), name: p.map(|p| p.name).unwrap_or_default(), uid: f[7].parse().unwrap_or(0), key });
        }
    }
    out
}

/// Processes that have the file (or anything inside the folder) open: (id, name, how).
pub fn file_users(path: &Path) -> Vec<(Id, String, String)> {
    let Ok(path) = path.canonicalize() else { return vec![] };
    let mut out = vec![];
    for pid in pids() {
        let link = |n: &str| fs::read_link(format!("/proc/{pid}/{n}")).is_ok_and(|l| l.starts_with(&path));
        let mut how = vec![];
        let open = fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten().filter(|e| fs::read_link(e.path()).is_ok_and(|l| l.starts_with(&path))).count();
        if open > 0 { how.push(if open == 1 { "otwarty".into() } else { format!("otwarte: {open}") }) }
        if link("cwd") { how.push("folder roboczy".into()) }
        if link("exe") { how.push("uruchomiony program".into()) }
        else if read(format!("/proc/{pid}/maps")).lines().any(|l| l.find('/').is_some_and(|i| Path::new(&l[i..]).starts_with(&path))) { how.push("wczytany do pamięci".into()) }
        if how.is_empty() { continue }
        if let Some((p, _)) = parse_stat(&read(format!("/proc/{pid}/stat"))) { out.push((p.id(), p.name, how.join(", "))) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::Command};
    fn id(c: &std::process::Child) -> Id { (c.id() as i32, start_of(c.id() as i32).unwrap()) }

    #[test] fn addresses() {
        assert_eq!(address("0100007F:1F90").unwrap(), "127.0.0.1:8080");
        assert_eq!(address("00000000:0000").unwrap(), "*:*");
        assert_eq!(address("00000000000000000000000001000000:0016").unwrap(), "[::1]:22");
        assert_eq!(address("0000000000000000FFFF00000100007F:0050").unwrap(), "127.0.0.1:80");
        assert!(address("zz").is_none());
    }
    #[test] fn kills_only_the_same_process() {
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let i = id(&c);
        signal(&[(i.0, i.1 + 1)], libc::SIGKILL); // same pid, other start time
        assert!(c.try_wait().unwrap().is_none());
        assert!(signal(&[i], libc::SIGTERM).is_empty());
        assert_eq!(c.wait().unwrap().signal(), Some(libc::SIGTERM));
    }
    #[test] fn stubborn_process_stays_alive() {
        let mut c = Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.05; done"]).spawn().unwrap();
        let i = id(&c);
        std::thread::sleep(std::time::Duration::from_millis(200));
        signal(&[i], libc::SIGTERM);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let polite = alive(&[i]);
        signal(&[i], libc::SIGKILL);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let forced = alive(&[i]); // a zombie by now
        c.wait().unwrap();
        assert_eq!((polite, forced), (vec![i], vec![]));
    }
    #[test] fn finds_children() {
        let mut c = Command::new("sh").args(["-c", "sleep 30 & wait"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let t = with_children(&[id(&c)]);
        signal(&t, libc::SIGKILL);
        c.wait().unwrap();
        assert_eq!((t.len(), t[1].0), (2, c.id() as i32));
    }
    #[test] fn priority_and_cores() {
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let i = id(&c);
        assert!(renice(&[i], 10).is_empty() && set_cores(&[i], &[0]).is_empty());
        let nice = parse_stat(&read(format!("/proc/{}/stat", i.0))).unwrap().0.nice;
        let cores = cores(i.0);
        c.kill().unwrap(); c.wait().unwrap();
        assert_eq!((nice, cores), (10, vec![0]));
    }
    #[test] fn finds_port_and_file() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let a = l.local_addr().unwrap().to_string();
        let me = std::process::id() as i32;
        assert!(connections().iter().any(|c| c.local == a && c.pid == me && c.state == "nasłuchuje"));
        let d = std::env::temp_dir().join(format!("pixel-tasks-test-{me}"));
        fs::create_dir_all(&d).unwrap();
        let f = fs::File::create(d.join("plik")).unwrap();
        let (file, dir) = (file_users(&d.join("plik")), file_users(&d));
        drop(f);
        fs::remove_dir_all(&d).unwrap();
        assert!(file.iter().chain(&dir).all(|u| u.0 .0 == me) && file.len() == 1 && dir.len() == 1);
    }
}
