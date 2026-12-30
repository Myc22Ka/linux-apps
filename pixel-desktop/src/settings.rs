//! Settings window. Every change is saved at once; the running desktop picks it up.
use crate::{art, config::{self, Config}, items};
use gtk::{cairo, gdk, gio, glib, prelude::*};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

const CSS: &str = "
window { background: #17122f; color: #f4ebde; font-family: 'Terminus','Hack Nerd Font',monospace; font-size: 16px; }
.title { font-size: 24px; font-weight: bold; color: #ffbe5c; }
.section { color: #bd94d1; font-weight: bold; }
.card { background: #241c47; border: 4px solid #4a3068; border-radius: 0; padding: 12px; }
.hint { color: #bdb4d6; font-size: 14px; }
button { background: #4a3068; color: #f4ebde; border: 2px solid #6d4286; border-radius: 0; box-shadow: none; text-shadow: none; padding: 6px 12px; }
button:hover, button:focus { background: #6d4286; border-color: #ffbe5c; }
button:checked { background: #ffbe5c; color: #17122f; }
switch { border-radius: 0; background: #0a0a20; border: 2px solid #6d4286; }
switch:checked { background: #ffbe5c; }
switch:focus { border-color: #ffe6a0; }
switch slider { border-radius: 0; background: #f4ebde; border: none; min-width: 24px; min-height: 20px; }";

type Cfg = Rc<RefCell<Config>>;
fn autostart_file() -> PathBuf { glib::user_config_dir().join("autostart/pixel-desktop.desktop") }
fn exe() -> String { std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "pixel-desktop".into()) }

pub fn set_autostart(on: bool) {
    let f = autostart_file();
    let r = if on {
        let _ = fs::create_dir_all(f.parent().unwrap());
        // the delay lets xfwm4's compositor and xfdesktop start first
        fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=Pixel Desktop\nExec=sh -c \"sleep 3; exec '{}' run\"\nIcon=pixel-desktop\nOnlyShowIn=XFCE;\n", exe()))
    } else if f.exists() { fs::remove_file(&f) } else { Ok(()) };
    if let Err(e) = r { items::notify("Pixel Desktop", &e.to_string()) }
}

fn section(parent: &gtk::Box, name: &str) -> gtk::Box {
    let l = gtk::Label::new(Some(name));
    l.set_xalign(0.);
    l.style_context().add_class("section");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.style_context().add_class("card");
    parent.add(&l);
    parent.add(&card);
    card
}
fn row(card: &gtk::Box, text: &str, w: &impl IsA<gtk::Widget>) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.);
    l.set_mnemonic_widget(Some(w));
    b.pack_start(&l, true, true, 0);
    w.set_valign(gtk::Align::Center);
    b.pack_end(w, false, false, 0);
    card.add(&b);
}
fn toggle(card: &gtk::Box, text: &str, on: bool, f: impl Fn(bool) + 'static) {
    let s = gtk::Switch::new();
    s.set_active(on);
    s.connect_active_notify(move |s| f(s.is_active()));
    row(card, text, &s);
}
fn choice(card: &gtk::Box, text: &str, options: &[(&str, i32)], now: i32, f: impl Fn(i32) + Clone + 'static) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut first: Option<gtk::RadioButton> = None;
    for &(name, v) in options {
        let r = gtk::RadioButton::with_label(name);
        if let Some(g) = &first { r.join_group(Some(g)) } else { first = Some(r.clone()) }
        r.set_mode(false);
        r.set_active(v == now);
        let f = f.clone();
        r.connect_toggled(move |r| if r.is_active() { f(v) });
        b.add(&r);
    }
    row(card, text, &b);
}

pub fn build(app: &gtk::Application) -> gtk::ApplicationWindow {
    let css = gtk::CssProvider::new();
    if let Err(e) = css.load_from_data(CSS.as_bytes()) { eprintln!("css: {e}") }
    if let Some(s) = gdk::Screen::default() { gtk::StyleContext::add_provider_for_screen(&s, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION) }
    let cfg: Cfg = Rc::new(RefCell::new(config::load()));
    let set = |change: fn(&mut Config, bool)| { let c = cfg.clone(); move |v| { let mut c = c.borrow_mut(); change(&mut c, v); config::save(&c) } };
    let now = cfg.borrow().clone();

    let win = gtk::ApplicationWindow::new(app);
    win.set_title("Pixel Desktop");
    win.set_icon_name(Some("pixel-desktop"));
    win.set_default_size(560, 720);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
    page.set_border_width(20);

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let logo = gtk::DrawingArea::new();
    logo.set_size_request(64, 64);
    let surf = art::draw(&art::HOME);
    logo.connect_draw(move |_, c| {
        c.scale(4., 4.);
        if c.set_source_surface(&surf, 0., 0.).is_ok() { c.source().set_filter(cairo::Filter::Nearest); let _ = c.paint(); }
        glib::Propagation::Stop
    });
    let title = gtk::Label::new(Some("Pixel Desktop"));
    title.style_context().add_class("title");
    head.add(&logo);
    head.add(&title);
    page.add(&head);

    let c = section(&page, "TAPETA");
    toggle(&c, "Animowana tapeta", now.wallpaper, set(|c, v| c.wallpaper = v));
    toggle(&c, "Pauza na baterii", now.pause_on_battery, set(|c, v| c.pause_on_battery = v));
    toggle(&c, "Pauza pod zmaksymalizowanym oknem", now.pause_when_covered, set(|c, v| c.pause_when_covered = v));
    let files = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let label = |v: &str| if v.is_empty() { "Nocne jezioro".to_string() } else { PathBuf::from(v).file_name().unwrap_or_default().to_string_lossy().into_owned() };
    let pick = gtk::Button::with_label(&label(&now.video));
    if let Some(l) = pick.child().and_then(|c| c.downcast::<gtk::Label>().ok()) { l.set_ellipsize(gtk::pango::EllipsizeMode::Middle); l.set_max_width_chars(22) }
    pick.set_tooltip_text(Some("Wybierz plik wideo"));
    let default = gtk::Button::with_label("Domyślna");
    files.add(&pick);
    files.add(&default);
    row(&c, "Scena", &files);
    pick.connect_clicked(glib::clone!(@weak win, @strong cfg => move |b| {
        let d = gtk::FileChooserNative::new(Some("Wybierz wideo na tapetę"), Some(&win), gtk::FileChooserAction::Open, Some("Wybierz"), Some("Anuluj"));
        let f = gtk::FileFilter::new();
        f.set_name(Some("Wideo i GIF"));
        f.add_mime_type("video/*");
        f.add_mime_type("image/gif");
        d.add_filter(f);
        if d.run() == gtk::ResponseType::Accept {
            if let Some(p) = d.filename() { let mut c = cfg.borrow_mut(); c.video = p.to_string_lossy().into(); config::save(&c); b.set_label(&label(&c.video)) }
        }
    }));
    default.connect_clicked(glib::clone!(@strong cfg, @weak pick => move |_| { let mut c = cfg.borrow_mut(); c.video.clear(); config::save(&c); pick.set_label("Nocne jezioro") }));

    let c = section(&page, "IKONY");
    let k = cfg.clone();
    choice(&c, "Rozmiar ikon", &[("Małe", 3), ("Średnie", 4), ("Duże", 5)], now.scale, move |v| { let mut c = k.borrow_mut(); c.scale = v; config::save(&c) });
    let k = cfg.clone();
    choice(&c, "Rozmiar nazw", &[("Małe", 14), ("Średnie", 16), ("Duże", 18)], now.font_px, move |v| { let mut c = k.borrow_mut(); c.font_px = v; config::save(&c) });
    toggle(&c, "Home", now.home, set(|c, v| c.home = v));
    toggle(&c, "Trash", now.trash, set(|c, v| c.trash = v));
    toggle(&c, "File System", now.disk, set(|c, v| c.disk = v));
    toggle(&c, "Folder System", now.system, set(|c, v| c.system = v));
    let reset = gtk::Button::with_label("Ułóż od nowa");
    row(&c, "Pozycje ikon", &reset);
    reset.connect_clicked(|_| {
        config::save_positions(&Default::default());
        let _ = fs::write(config::dir().join("reset"), ""); // pokes the running desktop
    });

    let c = section(&page, "PROGRAM");
    toggle(&c, "Uruchamiaj po zalogowaniu", autostart_file().exists(), set_autostart);
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let (run, quit) = (gtk::Button::with_label("Włącz"), gtk::Button::with_label("Wyłącz"));
    b.add(&run);
    b.add(&quit);
    row(&c, "Pulpit pikselowy", &b);
    let hint = gtk::Label::new(Some("Po wyłączeniu wracają zwykłe ikony XFCE."));
    hint.set_xalign(0.);
    hint.style_context().add_class("hint");
    c.add(&hint);
    for (b, cmd) in [(run, "run"), (quit, "quit")] {
        b.connect_clicked(move |_| { let _ = glib::spawn_command_line_async(format!("{} {cmd}", glib::shell_quote(exe()).to_string_lossy())); });
    }

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.add(&page);
    win.add(&scroll);
    win
}

pub fn activate(app: &gtk::Application) {
    match app.windows().first() { Some(w) => w.present(), None => build(app).show_all() }
}

/// Draws the window's content off-screen, for documentation.
pub fn render(out: String) {
    let app = gtk::Application::new(Some("local.pixeldesktop.preview"), gio::ApplicationFlags::NON_UNIQUE);
    app.connect_activate(move |app| {
        let w = build(app);
        let Some(scroll) = w.child().and_then(|c| c.downcast::<gtk::ScrolledWindow>().ok()) else { return };
        let Some(port) = scroll.child().and_then(|c| c.downcast::<gtk::Viewport>().ok()) else { return };
        let Some(page) = port.child() else { return };
        port.remove(&page);
        w.remove(&scroll);
        let off = gtk::OffscreenWindow::new();
        off.set_default_size(560, -1);
        off.add(&page);
        off.show_all();
        let (a, out) = (app.clone(), out.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            if let Some(p) = off.pixbuf() { if let Err(e) = p.savev(&out, "png", &[]) { eprintln!("{e}") } }
            a.quit();
        });
        app.add_window(&w);
    });
    app.run_with_args::<&str>(&[]);
}
