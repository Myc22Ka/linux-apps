//! What is shown on the desktop and in the System folder.
use crate::{art, config::Config};
use gtk::{cairo, gdk, gio, glib, pango, prelude::*};
use std::{collections::HashMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

#[derive(Clone)]
pub enum Kind { Uri(String), File(PathBuf), App(gio::DesktopAppInfo), System }

pub struct Item {
    pub key: String,
    pub name: String,
    pub surf: cairo::ImageSurface,
    pub kind: Kind,
    pub cell: (i32, i32),
    pub x: i32,
    pub y: i32,
    pub label: Option<pango::Layout>,
}
impl Item {
    pub fn new(key: &str, name: &str, surf: cairo::ImageSurface, kind: Kind) -> Self {
        Item { key: key.into(), name: name.into(), surf, kind, cell: (0, 0), x: 0, y: 0, label: None }
    }
}

pub fn desktop_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Desktop).unwrap_or_else(|| glib::home_dir().join("Desktop"))
}
pub fn notify(title: &str, text: &str) {
    if let Ok(mut c) = std::process::Command::new("notify-send").args([title, text]).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

pub fn launch(kind: &Kind, name: &str) {
    let ctx = gdk::Display::default().and_then(|d| d.app_launch_context());
    let app = |a: &gio::DesktopAppInfo| a.launch(&[], ctx.as_ref());
    let res = match kind {
        Kind::App(a) => app(a),
        Kind::File(p) if p.extension().is_some_and(|e| e == "desktop") => {
            // A launcher runs only if its id is installed or the user marked the file executable.
            let known = p.file_name().and_then(|f| gio::DesktopAppInfo::new(f.to_str()?));
            let trusted = || fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
            match known.or_else(|| trusted().then(|| gio::DesktopAppInfo::from_filename(p)).flatten()) {
                Some(a) => app(&a),
                None => return notify("Nieznany skrót", &format!("{name}: nadaj plikowi prawo wykonywania, jeśli mu ufasz.")),
            }
        }
        Kind::File(p) => gio::AppInfo::launch_default_for_uri(&gio::File::for_path(p).uri(), ctx.as_ref()),
        Kind::Uri(u) => gio::AppInfo::launch_default_for_uri(u, ctx.as_ref()),
        Kind::System => Ok(()),
    };
    if let Err(e) = res { notify(name, e.message()) }
}

#[derive(Default)]
pub struct IconCache(HashMap<String, cairo::ImageSurface>);
impl IconCache {
    fn get(&mut self, icon: Option<gio::Icon>) -> cairo::ImageSurface {
        let key = icon.as_ref().and_then(|i| IconExt::to_string(i)).map(|s| s.to_string()).unwrap_or_default();
        self.0.entry(key).or_insert_with(|| art::pixelate(icon.as_ref()).unwrap_or_else(|| art::draw(&art::DISK))).clone()
    }
}

pub fn desktop(cfg: &Config, cache: &mut IconCache) -> Vec<Item> {
    let mut out = vec![];
    if cfg.home { out.push(Item::new("@home", "Home", art::draw(&art::HOME), Kind::File(glib::home_dir()))) }
    if cfg.trash { out.push(Item::new("@trash", "Trash", art::draw(&art::TRASH), Kind::Uri("trash:///".into()))) }
    if cfg.disk { out.push(Item::new("@disk", "File System", art::draw(&art::DISK), Kind::Uri("file:///".into()))) }
    if cfg.system { out.push(Item::new("@system", "System", art::draw(&art::SYSTEM), Kind::System)) }
    let mut files: Vec<_> = fs::read_dir(desktop_dir()).into_iter().flatten().flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(n, _)| !n.starts_with('.') && !n.ends_with('~')).collect();
    files.sort_by_key(|(n, _)| n.to_lowercase());
    for (file, path) in files {
        let app = path.extension().is_some_and(|e| e == "desktop").then(|| gio::DesktopAppInfo::from_filename(&path)).flatten();
        let (name, icon) = match &app {
            Some(a) => (a.display_name().to_string(), a.icon()),
            None => (file.clone(), gio::File::for_path(&path)
                .query_info("standard::icon", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok().and_then(|i| i.icon())),
        };
        out.push(Item::new(&file, &name, cache.get(icon), Kind::File(path)));
    }
    out
}

pub fn is_system(categories: &str) -> bool { categories.split(';').any(|c| c == "System" || c == "Settings") }

pub fn system_apps(cache: &mut IconCache) -> Vec<Item> {
    let mut apps: Vec<_> = gio::AppInfo::all().into_iter().filter(|a| a.should_show())
        .filter_map(|a| a.downcast::<gio::DesktopAppInfo>().ok())
        .filter(|a| is_system(&a.categories().unwrap_or_default())).collect();
    let own = |a: &gio::DesktopAppInfo| a.id().is_some_and(|i| i == "pixel-desktop.desktop");
    apps.sort_by_key(|a| (!own(a), a.display_name().to_lowercase()));
    apps.into_iter().map(|a| {
        let surf = if own(&a) { art::draw(&art::HOME) } else { cache.get(a.icon()) };
        Item::new(&a.id().unwrap_or_default(), &a.display_name(), surf, Kind::App(a))
    }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn categories_match_whole_words() {
        assert!(super::is_system("GTK;Settings;X-XFCE;"));
        assert!(super::is_system("System;Monitor;"));
        assert!(!super::is_system("Utility;X-SystemThing;"));
    }
}
