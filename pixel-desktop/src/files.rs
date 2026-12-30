//! Copying, moving and trashing files. Never overwrites; runs off the UI thread.
use crate::items::notify;
use gtk::{gio, glib, prelude::*};
use gio::{Cancellable, FileCopyFlags, FileQueryInfoFlags, FileType, IOErrorEnum};
use std::{collections::HashSet, path::{Path, PathBuf}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op { Copy, Move, Auto }
pub struct Job { pub from: String, pub to: PathBuf, op: Op }

/// "a.txt", "a (2).txt", "a (3).txt"...
pub fn free_name(dir: &Path, name: &str, taken: &HashSet<PathBuf>) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') { Some((s, e)) if !s.is_empty() => (s, format!(".{e}")), _ => (name, String::new()) };
    std::iter::once(name.to_string()).chain((2..).map(|i| format!("{stem} ({i}){ext}"))).map(|n| dir.join(n))
        .find(|p| p.symlink_metadata().is_err() && !taken.contains(p)).unwrap()
}

/// Decides target names up front, so that icons can be placed where they were dropped.
pub fn plan(uris: &[String], dir: &Path, op: Op) -> (Vec<Job>, Vec<String>) {
    let (mut jobs, mut refused, mut taken) = (vec![], vec![], HashSet::new());
    for uri in uris {
        let f = gio::File::for_uri(uri);
        let Some(name) = f.basename().filter(|_| !uri.starts_with("http")) else { refused.push(uri.clone()); continue };
        if op != Op::Copy && f.path().is_some_and(|p| p.parent() == Some(dir)) { continue } // already there
        let to = free_name(dir, &name.to_string_lossy(), &taken);
        taken.insert(to.clone());
        jobs.push(Job { from: uri.clone(), to, op });
    }
    (jobs, refused)
}

fn fs_id(f: &gio::File) -> Option<glib::GString> {
    f.query_info("id::filesystem", FileQueryInfoFlags::NONE, Cancellable::NONE).ok()?.attribute_string("id::filesystem")
}
fn copy(from: &gio::File, to: &gio::File) -> Result<(), glib::Error> {
    let none = Cancellable::NONE;
    if from.query_file_type(FileQueryInfoFlags::NOFOLLOW_SYMLINKS, none) != FileType::Directory {
        return from.copy(to, FileCopyFlags::NOFOLLOW_SYMLINKS, none, None);
    }
    if to.has_prefix(from) { return Err(glib::Error::new(IOErrorEnum::WouldRecurse, "Nie można skopiować folderu do niego samego")) }
    to.make_directory(none)?;
    let list = from.enumerate_children("standard::name", FileQueryInfoFlags::NOFOLLOW_SYMLINKS, none)?;
    while let Some(i) = list.next_file(none)? { copy(&from.child(i.name()), &to.child(i.name()))? }
    Ok(())
}

pub fn run(job: &Job) -> Result<(), glib::Error> {
    let (from, to) = (gio::File::for_uri(&job.from), gio::File::for_path(&job.to));
    let same_fs = || { let a = fs_id(&from); a.is_some() && to.parent().and_then(|p| fs_id(&p)) == a };
    if job.op == Op::Copy || (job.op == Op::Auto && !same_fs()) { return copy(&from, &to) }
    match from.move_(&to, FileCopyFlags::NOFOLLOW_SYMLINKS, Cancellable::NONE, None) {
        // A folder on another disk: copy it, but leave deleting the original to the user.
        Err(e) if e.matches(IOErrorEnum::WouldRecurse) && !to.has_prefix(&from) => {
            copy(&from, &to)?;
            notify("Skopiowano folder", "Leży na innym dysku, więc oryginał został na swoim miejscu.");
            Ok(())
        }
        r => r,
    }
}

pub fn start(jobs: Vec<Job>) {
    std::thread::spawn(move || for j in jobs {
        if let Err(e) = run(&j) { notify(&format!("Nie udało się: {}", j.to.file_name().unwrap_or_default().to_string_lossy()), e.message()) }
    });
}
pub fn trash(uris: Vec<String>) {
    std::thread::spawn(move || for u in uris {
        if let Err(e) = gio::File::for_uri(&u).trash(Cancellable::NONE) { notify("Nie udało się przenieść do kosza", e.message()) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pixel-desktop-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("desk")).unwrap();
        d
    }
    fn uri(p: &Path) -> String { gio::File::for_path(p).uri().into() }
    fn go(uris: &[String], dir: &Path, op: Op) -> Vec<PathBuf> {
        plan(uris, dir, op).0.iter().map(|j| { run(j).unwrap(); j.to.clone() }).collect()
    }
    #[test]
    fn never_overwrites() {
        let d = temp("names");
        fs::write(d.join("a b.txt"), "new").unwrap();
        fs::write(d.join("desk/a b.txt"), "old").unwrap();
        let to = go(&[uri(&d.join("a b.txt"))], &d.join("desk"), Op::Copy);
        assert_eq!(to, [d.join("desk/a b (2).txt")]);
        assert_eq!(fs::read_to_string(d.join("desk/a b.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(&to[0]).unwrap(), "new");
        assert!(d.join("a b.txt").exists());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn copies_folders_and_moves_on_same_disk() {
        let d = temp("dirs");
        fs::create_dir_all(d.join("x/y")).unwrap();
        fs::write(d.join("x/y/f"), "1").unwrap();
        std::os::unix::fs::symlink("/nonexistent", d.join("x/link")).unwrap();
        go(&[uri(&d.join("x"))], &d.join("desk"), Op::Copy);
        assert!(d.join("desk/x/y/f").exists() && d.join("desk/x/link").symlink_metadata().is_ok() && d.join("x/y/f").exists());
        go(&[uri(&d.join("x"))], &d.join("desk"), Op::Auto);
        assert!(d.join("desk/x (2)/y/f").exists() && !d.join("x").exists());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn skips_files_already_there_links_and_recursion() {
        let d = temp("skip");
        fs::write(d.join("desk/a"), "").unwrap();
        let (jobs, refused) = plan(&[uri(&d.join("desk/a")), "https://example.org/x.png".into()], &d.join("desk"), Op::Auto);
        assert!(jobs.is_empty() && refused.len() == 1);
        for op in [Op::Copy, Op::Move] { assert!(run(&plan(&[uri(&d.join("desk"))], &d.join("desk"), op).0[0]).is_err()) }
        assert!(d.join("desk/a").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
