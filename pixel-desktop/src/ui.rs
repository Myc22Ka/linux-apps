//! Look shared by the settings and folder windows.
use gtk::{gdk, glib, prelude::*};

const CSS: &str = "
.pixel { background: #17122f; color: #f4ebde; font-family: 'Terminus','Hack Nerd Font',monospace; font-size: 16px; }
.pixel .title { font-size: 24px; font-weight: bold; color: #ffbe5c; }
.pixel .section { color: #bd94d1; font-weight: bold; }
.pixel .card { background: #241c47; border: 4px solid #4a3068; border-radius: 0; padding: 12px; }
.pixel .hint { color: #bdb4d6; font-size: 14px; }
.pixel button { background: #4a3068; color: #f4ebde; border: 2px solid #6d4286; border-radius: 0; box-shadow: none; text-shadow: none; padding: 6px 12px; }
.pixel button:hover, .pixel button:focus { background: #6d4286; border-color: #ffbe5c; }
.pixel button:checked { background: #ffbe5c; color: #17122f; }
.pixel button.close:hover { background: #f0967c; color: #17122f; }
.pixel switch { border-radius: 0; background: #0a0a20; border: 2px solid #6d4286; }
.pixel switch:checked { background: #ffbe5c; }
.pixel switch:focus { border-color: #ffe6a0; }
.pixel switch slider { border-radius: 0; background: #f4ebde; border: none; min-width: 24px; min-height: 20px; }
.pixel headerbar { background: #4a3068; border: none; border-radius: 0; box-shadow: none; padding: 4px 8px; min-height: 40px; }
.pixel headerbar .title { font-size: 18px; color: #ffbe5c; }
.pixel decoration { border: 4px solid #bd94d1; border-radius: 0; box-shadow: none; margin: 4px; }
.pixel entry { background: #0a0a20; color: #f4ebde; border: 2px solid #6d4286; border-radius: 0; box-shadow: none; caret-color: #ffbe5c; }
.pixel entry:focus { border-color: #ffbe5c; }
.pixel iconview, .pixel treeview { background: #17122f; color: #f4ebde; }
.pixel iconview:selected, .pixel treeview:selected { background: #4a3068; color: #ffbe5c; border-radius: 0; }
.pixel treeview header button { background: #241c47; color: #bd94d1; border-width: 0 0 2px 0; }
.pixel scrollbar { background: #17122f; border: none; }
.pixel scrollbar slider { background: #6d4286; border-radius: 0; min-width: 10px; min-height: 32px; }
.pixel scrollbar slider:hover { background: #ffbe5c; }";

pub fn style(w: &impl IsA<gtk::Widget>) {
    thread_local!(static ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !ONCE.replace(true) {
        let css = gtk::CssProvider::new();
        if let Err(e) = css.load_from_data(CSS.as_bytes()) { eprintln!("css: {e}") }
        if let Some(s) = gdk::Screen::default() { gtk::StyleContext::add_provider_for_screen(&s, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION) }
    }
    w.style_context().add_class("pixel");
}

/// Joined buttons of which one is active; `f` gets the index of the new choice.
pub fn choice(names: &[&str], now: usize, f: impl Fn(usize) + Clone + 'static) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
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

/// Draws a widget off-screen into a PNG, for documentation.
pub fn snapshot(w: &impl IsA<gtk::Widget>, width: i32, height: i32, out: &str) {
    let off = gtk::OffscreenWindow::new();
    style(&off);
    w.set_size_request(width, height);
    off.add(w);
    off.show_all();
    let main = glib::MainLoop::new(None, false);
    let m = main.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || m.quit());
    main.run();
    if let Some(Err(e)) = off.pixbuf().map(|p| p.savev(out, "png", &[])) { eprintln!("{e}") }
}
