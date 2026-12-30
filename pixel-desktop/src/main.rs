mod art;
mod config;
mod files;
mod folder;
mod items;
mod layer;
mod scene;
mod settings;
mod ui;
mod wallpaper;
use gtk::{gio::ApplicationFlags as Flags, prelude::*};

const HELP: &str = "pixel-desktop [settings]          okno ustawień
pixel-desktop run                 pulpit: ikony i tapeta
pixel-desktop system              otwórz folder System
pixel-desktop quit                wyłącz i przywróć ikony XFCE
pixel-desktop set-wallpaper PLIK    wgraj GIF lub wideo
pixel-desktop toggle-wallpaper    włącz lub wyłącz animację
pixel-desktop render desktop|selection|settings|system-grid|system-list PLIK.png
pixel-desktop icon PLIK.png | bench | --version";
const ID: &str = "io.github.pixeldesktop.Desktop";

fn app(id: &str, f: fn(&gtk::Application)) {
    let a = gtk::Application::new(Some(id), Flags::empty());
    a.connect_activate(f);
    a.run_with_args::<&str>(&[]);
}
fn check(r: Result<(), Box<dyn std::error::Error>>) { if let Err(e) = r { eprintln!("{e}"); std::process::exit(1) } }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // window type hints and embedding mpv need X11
    gtk::gdk::set_allowed_backends("x11");
    if matches!(args.first(), Some(&"render" | &"bench" | &"icon")) { gtk::init().expect("GTK needs a display") }
    match args[..] {
        [] | ["settings"] => app("io.github.pixeldesktop.Settings", settings::activate),
        ["run"] => app(ID, layer::activate),
        [cmd @ ("quit" | "system")] => {
            let a = gtk::gio::Application::new(Some(ID), Flags::IS_LAUNCHER);
            if a.register(gtk::gio::Cancellable::NONE).is_ok() {
                a.activate_action(cmd, None);
                if let Some(c) = a.dbus_connection() { let _ = c.flush_sync(gtk::gio::Cancellable::NONE); }
            } else { eprintln!("pixel-desktop nie działa") }
        }
        ["toggle-wallpaper"] => { let mut c = config::load(); c.wallpaper = !c.wallpaper; config::save(&c) }
        ["render", "desktop", f] => check(layer::render(f, false)),
        ["render", "system-grid", f] => folder::render(f, false),
        ["render", "system-list", f] => folder::render(f, true),
        ["render", "selection", f] => check(layer::render(f, true)),
        ["render", "settings", f] => settings::render(f.into()),
        ["icon", f] => check((|| {
            let s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 256, 256)?;
            let c = gtk::cairo::Context::new(&s)?;
            c.scale(16., 16.);
            c.set_source_surface(art::draw(&art::HOME), 0., 0.)?;
            c.source().set_filter(gtk::cairo::Filter::Nearest);
            c.paint()?;
            drop(c);
            s.write_to_png(&mut std::fs::File::create(f)?)?;
            Ok(())
        })()),
        ["set-wallpaper", f] => check((|| {
            let p = std::fs::canonicalize(f)?;
            let p = if scene::is_gif(&p) {
                gtk::init()?;
                let g = gtk::gdk::Display::default().and_then(|d| d.monitor(0)).ok_or("brak ekranu")?.geometry();
                scene::import_gif(&p, (g.width(), g.height()), &gtk::glib::user_data_dir().join("pixel-desktop/scenes"))?
            } else { p };
            config::save(&config::Config { video: p.to_string_lossy().into(), ..config::load() });
            Ok(())
        })()),
        ["bench"] => check(layer::bench()),
        ["--version"] => println!("pixel-desktop {}", env!("CARGO_PKG_VERSION")),
        _ => println!("{HELP}"),
    }
}
