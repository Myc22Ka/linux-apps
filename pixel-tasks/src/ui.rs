//! Pixel look, blocky graphs and small dialogs.
use gtk::{cairo, gdk, gio, glib, prelude::*};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

const CSS: &str = "
.pixel { background: #17122f; color: #f4ebde; font-family: 'Terminus','Terminess Nerd Font',monospace; font-size: 16px; border-radius: 0; }
.pixel .bar { padding: 10px 12px; }
.pixel .side { background: #110d25; border-right: 2px solid #2a2050; padding: 10px 0; }
.pixel .side button { background: transparent; border: none; border-left: 4px solid transparent; color: #a79fc4; padding: 9px 22px 9px 12px; }
.pixel .side button:hover, .pixel .side button:focus { background: #1f183d; color: #f4ebde; border-color: transparent; }
.pixel .side button:checked { background: #2a2050; color: #ffbe5c; border-color: #ffbe5c; }
.pixel .tile { background: #1f183d; border: 2px solid #2a2050; padding: 8px 10px; }
.pixel .tile:hover { border-color: #bd94d1; }
.pixel .tile .value { font-size: 16px; }
.pixel .chip { background: #17122f; border: 2px solid #33265a; padding: 6px 12px; }
.pixel .card { background: #1f183d; border: 2px solid #33265a; padding: 12px; }
.pixel .section { color: #bd94d1; font-weight: bold; }
.pixel .value { color: #ffbe5c; font-weight: bold; font-size: 24px; }
.pixel .hint { color: #bdb4d6; font-size: 14px; }
.pixel button { background: #4a3068; color: #f4ebde; border: 2px solid #6d4286; border-radius: 0; box-shadow: none; text-shadow: none; padding: 4px 12px; }
.pixel button:hover, .pixel button:focus { background: #6d4286; border-color: #ffbe5c; }
.pixel button:checked { background: #ffbe5c; color: #17122f; }
.pixel button:disabled { background: #241c47; color: #6d5a99; border-color: #33265a; }
.pixel button.danger:hover { background: #f0967c; color: #17122f; }
.pixel entry { background: #0a0a20; color: #f4ebde; border: 2px solid #6d4286; border-radius: 0; box-shadow: none; caret-color: #ffbe5c; }
.pixel entry:focus { border-color: #ffbe5c; }
.pixel treeview { background: #17122f; color: #f4ebde; -GtkTreeView-horizontal-separator: 12; }
.pixel treeview:hover { background: #1f183d; }
.pixel treeview:selected { background: #4a3068; color: #ffbe5c; }
.pixel treeview header button { background: #17122f; color: #8f86ad; border-color: #33265a; border-width: 0 0 2px 0; padding: 6px 8px; }
.pixel treeview header button:hover { color: #ffbe5c; }
.pixel scrollbar { background: #17122f; border: none; }
.pixel scrollbar slider { background: #6d4286; border: none; border-radius: 0; min-width: 10px; min-height: 10px; }
.pixel scrollbar slider:hover { background: #ffbe5c; }
.pixel check { background: #0a0a20; border: 2px solid #6d4286; border-radius: 0; min-width: 14px; min-height: 14px; }
.pixel check:hover { border-color: #ffbe5c; }
.pixel check:checked { background: #ffbe5c; color: #17122f; }
.pixel .drop { border: 2px dashed #6d4286; padding: 18px; }
menu.pixel { background: #241c47; border: 2px solid #bd94d1; padding: 2px; }
menu.pixel menuitem { padding: 4px 10px; color: #f4ebde; }
menu.pixel menuitem:hover { background: #4a3068; color: #ffbe5c; }
menu.pixel menuitem:disabled { color: #6d5a99; }";

pub const AMBER: u32 = 0xffbe5c;
pub const VIOLET: u32 = 0xbd94d1;
pub const CORAL: u32 = 0xf0967c;

pub fn style(w: &impl IsA<gtk::Widget>) {
    thread_local!(static ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !ONCE.replace(true) {
        let css = gtk::CssProvider::new();
        if let Err(e) = css.load_from_data(CSS.as_bytes()) { eprintln!("css: {e}") }
        if let Some(s) = gdk::Screen::default() { gtk::StyleContext::add_provider_for_screen(&s, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION) }
    }
    w.style_context().add_class("pixel");
}
pub fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.).build();
    if !class.is_empty() { l.style_context().add_class(class) }
    l
}
pub fn row(spacing: i32) -> gtk::Box { gtk::Box::new(gtk::Orientation::Horizontal, spacing) }
pub fn column(spacing: i32) -> gtk::Box { gtk::Box::new(gtk::Orientation::Vertical, spacing) }
pub fn scroll(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let s = gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).overlay_scrolling(false).build();
    s.add(w);
    s
}
/// Joined buttons of which one is active; `f` gets the index of the new choice.
pub fn choice(names: &[&str], now: usize, f: impl Fn(usize) + Clone + 'static) -> gtk::Box {
    let b = row(4);
    let mut first: Option<gtk::RadioButton> = None;
    for (i, name) in names.iter().enumerate() {
        let r = gtk::RadioButton::with_label(name);
        if let Some(g) = &first { r.join_group(Some(g)) } else { first = Some(r.clone()) }
        r.set_mode(false);
        r.set_active(i == now);
        let f = f.clone();
        r.connect_toggled(move |r| if r.is_active() { f(i) });
        b.add(&r);
    }
    b
}
pub fn colour(c: &cairo::Context, rgb: u32, a: f64) {
    let v = |s: u32| (rgb >> s & 255) as f64 / 255.;
    c.set_source_rgba(v(16), v(8), v(0), a);
}

fn window_of(w: &impl IsA<gtk::Widget>) -> Option<gtk::Window> { w.toplevel()?.downcast().ok() }
/// Asks before something that cannot be undone. Cancel is the default answer.
pub fn confirm(on: &impl IsA<gtk::Widget>, text: &str, more: &str, yes: &str, f: impl Fn() + 'static) {
    let d = gtk::MessageDialog::new(window_of(on).as_ref(), gtk::DialogFlags::MODAL, gtk::MessageType::Warning, gtk::ButtonsType::None, text);
    style(&d);
    d.set_secondary_text(Some(more));
    d.add_button("Anuluj", gtk::ResponseType::Cancel);
    d.add_button(yes, gtk::ResponseType::Accept).style_context().add_class("danger");
    d.set_default_response(gtk::ResponseType::Cancel);
    d.connect_response(move |d, r| { d.close(); if r == gtk::ResponseType::Accept { f() } });
    d.show_all();
}
pub fn tell(on: &impl IsA<gtk::Widget>, text: &str) {
    let d = gtk::MessageDialog::new(window_of(on).as_ref(), gtk::DialogFlags::MODAL, gtk::MessageType::Info, gtk::ButtonsType::Close, text);
    style(&d);
    d.connect_response(|d, _| d.close());
    d.show_all();
}
/// Runs a command with administrator rights; the system asks for the password.
pub fn as_admin(on: &impl IsA<gtk::Widget>, args: Vec<String>) {
    let on = on.clone().upcast::<gtk::Widget>();
    let a: Vec<&std::ffi::OsStr> = std::iter::once("pkexec").chain(args.iter().map(|s| s.as_str())).map(|s| s.as_ref()).collect();
    match gio::Subprocess::newv(&a, gio::SubprocessFlags::STDERR_SILENCE) {
        // 126 and 127 mean the password window was dismissed
        Ok(p) => { let q = p.clone(); p.wait_async(gio::Cancellable::NONE, move |_| if !q.is_successful() && !matches!(q.exit_status(), 126 | 127) { tell(&on, "System odmówił wykonania tej operacji.") }) }
        Err(e) => tell(&on, &format!("Nie udało się uruchomić pkexec: {e}")),
    }
}

/// Dark squares behind a graph, like the unlit lamps of a display.
pub fn unlit(c: &cairo::Context, cols: usize, rows: usize, block: f64, w: f64, h: f64) {
    colour(c, 0x16122e, 1.);
    for x in 0..cols { for y in 0..rows { c.rectangle(w - (x + 1) as f64 * block, h - (y + 1) as f64 * block, block - 1., block - 1.) } }
    let _ = c.fill();
}
/// Pixel picture in the text colour of the widget it is in.
pub fn glyph(art: &'static [&'static str]) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder().width_request(24).height_request(24).valign(gtk::Align::Center).build();
    a.connect_draw(move |a, c| {
        let k = a.style_context().color(a.state_flags());
        c.set_antialias(cairo::Antialias::None);
        c.set_source_rgba(k.red(), k.green(), k.blue(), k.alpha());
        for (y, l) in art.iter().enumerate() { for (x, _) in l.char_indices().filter(|p| p.1 == '#') { c.rectangle(2. * x as f64, 2. * y as f64, 2., 2.) } }
        let _ = c.fill();
        glib::Propagation::Stop
    });
    a
}
/// The same kind of picture as an image, for table cells.
pub fn picture(art: &[&str], rgb: u32) -> Option<gdk::gdk_pixbuf::Pixbuf> {
    let (w, h) = (art[0].len() as i32 * 2, art.len() as i32 * 2);
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let c = cairo::Context::new(&s).ok()?;
    c.set_antialias(cairo::Antialias::None);
    colour(&c, rgb, 1.);
    for (y, l) in art.iter().enumerate() { for (x, _) in l.char_indices().filter(|p| p.1 == '#') { c.rectangle(2. * x as f64, 2. * y as f64, 2., 2.) } }
    c.fill().ok()?;
    gdk::pixbuf_get_from_surface(&s, 0, 0, w, h)
}
/// "■ text" pairs in the two graph colours.
pub fn legend(a: &str, b: &str) -> String {
    format!("<span foreground='#ffbe5c'>■</span> {}   <span foreground='#bd94d1'>■</span> {}", glib::markup_escape_text(a), glib::markup_escape_text(b))
}

/// Bars built from square blocks. Values are kept as given and scaled to `max`, or to the largest one shown.
#[derive(Clone)]
pub struct Graph { pub area: gtk::DrawingArea, data: Rc<RefCell<[VecDeque<f64>; 2]>> }
impl Graph {
    pub fn new(height: i32, max: Option<f64>, block: f64) -> Graph {
        let area = gtk::DrawingArea::builder().hexpand(true).vexpand(true).height_request(height).build();
        let data: Rc<RefCell<[VecDeque<f64>; 2]>> = Default::default();
        let d = data.clone();
        area.connect_draw(move |a, c| {
            let (w, h) = (a.allocated_width() as f64, a.allocated_height() as f64);
            c.set_antialias(cairo::Antialias::None);
            colour(c, 0x0a0a20, 1.); let _ = c.paint();
            let (cols, rows) = ((w / block) as usize, (h / block) as usize);
            unlit(c, cols, rows, block, w, h);
            let d = d.borrow();
            let shown = |i: usize| d[i].iter().rev().take(cols);
            let top = max.unwrap_or_else(|| shown(0).chain(shown(1)).fold(1024., |a: f64, b| a.max(*b)));
            for (i, rgb) in [(0, AMBER), (1, VIOLET)] {
                colour(c, rgb, if i == 0 { 1. } else { 0.75 });
                for (x, v) in shown(i).enumerate() {
                    let n = (v / top * rows as f64).round().max(if *v > 0. { 1. } else { 0. }) as usize;
                    for y in 0..n.min(rows) { c.rectangle(w - (x + 1) as f64 * block, h - (y + 1) as f64 * block, block - 1., block - 1.) }
                }
                let _ = c.fill();
            }
            glib::Propagation::Stop
        });
        Graph { area, data }
    }
    pub fn push(&self, a: f64, b: f64) {
        for (q, v) in self.data.borrow_mut().iter_mut().zip([a, b]) { q.push_back(v); if q.len() > 600 { q.pop_front(); } }
        self.area.queue_draw();
    }
}

/// Draws a widget off-screen into a PNG, for documentation and checks.
pub fn snapshot(w: &impl IsA<gtk::Widget>, width: i32, height: i32, out: &str) {
    let off = gtk::OffscreenWindow::new();
    style(&off);
    w.set_size_request(width, height);
    off.add(w);
    off.show_all();
    let main = glib::MainLoop::new(None, false);
    let m = main.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || m.quit());
    main.run();
    if let Some(Err(e)) = off.pixbuf().map(|p| p.savev(out, "png", &[])) { eprintln!("{e}") }
}
