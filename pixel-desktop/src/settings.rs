//! Settings window. Every change is saved at once; the running desktop picks it up.
use crate::{art, config::{self, Config}, items, scene, ui};
use gtk::{cairo, gio, glib, prelude::*};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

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

pub fn build(app: &gtk::Application) -> gtk::ApplicationWindow {
    let cfg: Cfg = Rc::new(RefCell::new(config::load()));
    let set = |change: fn(&mut Config, bool)| { let c = cfg.clone(); move |v| { let mut c = c.borrow_mut(); change(&mut c, v); config::save(&c) } };
    let now = cfg.borrow().clone();

    let win = gtk::ApplicationWindow::new(app);
    ui::style(&win);
    win.set_title("Pixel Desktop");
    win.set_icon_name(Some("pixel-desktop"));
    win.set_default_size(560, 560);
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
    let label = |v: &str| if v.is_empty() { "Nocne jezioro".to_string() } else { PathBuf::from(v).file_stem().unwrap_or_default().to_string_lossy().into_owned() };
    let name = gtk::Label::new(Some(&label(&now.video)));
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    name.set_max_width_chars(18);
    let pick = gtk::Button::with_label("Wgraj GIF lub wideo");
    let default = gtk::Button::with_label("Domyślna");
    files.pack_start(&name, true, true, 8);
    files.add(&pick);
    files.add(&default);
    row(&c, "Scena", &files);
    let use_video = { let (cfg, name) = (cfg.clone(), name.clone()); move |v: &str| {
        let mut c = cfg.borrow_mut();
        c.video = v.into();
        config::save(&c);
        name.set_text(&label(v));
    } };
    let u = use_video.clone();
    pick.connect_clicked(glib::clone!(@weak win, @weak name, @strong cfg => move |b| {
        let d = gtk::FileChooserNative::new(Some("Wybierz GIF lub wideo na tapetę"), Some(&win), gtk::FileChooserAction::Open, Some("Wybierz"), Some("Anuluj"));
        let f = gtk::FileFilter::new();
        f.set_name(Some("GIF i wideo"));
        f.add_mime_type("image/gif");
        f.add_mime_type("video/*");
        d.add_filter(f);
        if d.run() != gtk::ResponseType::Accept { return }
        let Some(p) = d.filename() else { return };
        if !scene::is_gif(&p) { return u(&p.to_string_lossy()) }
        name.set_text("Przetwarzam...");
        b.set_sensitive(false);
        let (u, b, cfg) = (u.clone(), b.clone(), cfg.clone());
        scene::import(p, move |r| {
            b.set_sensitive(true);
            match r {
                Ok(v) => u(&v.to_string_lossy()),
                Err(e) => { name.set_text(&label(&cfg.borrow().video)); items::notify("Nie udało się wgrać GIF-a", &e) }
            }
        });
    }));
    default.connect_clicked(move |_| use_video(""));

    let c = section(&page, "PROGRAM");
    let k = cfg.clone();
    let size = ui::choice(&["Małe", "Średnie", "Duże"], (now.scale - 3).clamp(0, 2) as usize, move |i| {
        let mut c = k.borrow_mut();
        c.scale = i as i32 + 3;
        config::save(&c);
    });
    row(&c, "Rozmiar ikon", &size);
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

pub fn render(out: String) {
    let app = gtk::Application::new(Some("local.pixeldesktop.preview"), gio::ApplicationFlags::NON_UNIQUE);
    app.connect_activate(move |app| {
        let w = build(app);
        let page = w.child().and_then(|c| c.downcast::<gtk::ScrolledWindow>().ok()).and_then(|s| s.child())
            .and_then(|c| c.downcast::<gtk::Viewport>().ok()).and_then(|v| { let p = v.child()?; v.remove(&p); Some(p) });
        if let Some(p) = page { ui::snapshot(&p, 560, -1, &out) }
        app.quit();
    });
    app.run_with_args::<&str>(&[]);
}
