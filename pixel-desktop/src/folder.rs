//! The System folder: an ordinary window with a grid or list of applications.
use crate::{art, config, items::{self, Item, Kind}, ui};
use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, glib::{self, Propagation}, prelude::*};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(default)]
pub struct View { list: bool, width: i32, height: i32 }
impl Default for View { fn default() -> Self { View { list: false, width: 900, height: 600 } } }

const NAME: &str = "pixel-folder-system";
const BIG: i32 = 0;
const SMALL: i32 = 1;
const TITLE: i32 = 2;
const ABOUT: i32 = 3;
const INDEX: i32 = 4;

/// Every word has to appear in the name or description.
pub fn matches(query: &str, name: &str, about: &str) -> bool {
    let text = format!("{name} {about}").to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

struct Parts { header: gtk::HeaderBar, body: gtk::Stack, search: gtk::SearchEntry, close: gtk::Button, view: Rc<RefCell<View>> }

fn build(apps: Vec<Item>, scale: i32, view: View) -> Parts {
    let store = gtk::ListStore::new(&[Pixbuf::static_type(), Pixbuf::static_type(), String::static_type(), String::static_type(), u32::static_type()]);
    for (i, a) in apps.iter().enumerate() {
        let about = match &a.kind { Kind::App(d) => d.description().map(|s| s.to_string()).unwrap_or_default(), _ => String::new() };
        store.insert_with_values(None, &[(BIG as u32, &art::pixbuf(&a.surf, scale)), (SMALL as u32, &art::pixbuf(&a.surf, 2)),
            (TITLE as u32, &a.name), (ABOUT as u32, &about), (INDEX as u32, &(i as u32))]);
    }
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Szukaj"));
    search.set_width_chars(16);
    let model = gtk::TreeModelFilter::new(&store, None);
    model.set_visible_func(glib::clone!(@weak search => @default-return true, move |m, i| {
        let text = |c| m.value(i, c).get::<String>().unwrap_or_default();
        matches(&search.text(), &text(TITLE), &text(ABOUT))
    }));
    search.connect_search_changed(glib::clone!(@weak model => move |_| model.refilter()));

    let apps = Rc::new(apps);
    let at = { let (m, apps) = (model.clone(), apps.clone()); move |p: &gtk::TreePath| -> Option<(Kind, String)> {
        let a = apps.get(m.value(&m.iter(p)?, INDEX).get::<u32>().ok()? as usize)?;
        Some((a.kind.clone(), a.name.clone()))
    } };
    let open = { let at = at.clone(); move |p: &gtk::TreePath| if let Some((k, n)) = at(p) { items::launch(&k, &n) } };

    let grid = gtk::IconView::with_model(&model);
    grid.set_pixbuf_column(BIG);
    grid.set_text_column(TITLE);
    grid.set_item_width((art::N * scale + 40).max(116));
    grid.set_row_spacing(8);
    IconViewExt::set_margin(&grid, 12);
    grid.connect_item_activated({ let o = open.clone(); move |_, p| o(p) });

    let list = gtk::TreeView::with_model(&model);
    let column = |title: &str, col: i32, icon: bool| {
        let c = gtk::TreeViewColumn::new();
        c.set_title(title);
        if icon {
            let r = gtk::CellRendererPixbuf::new();
            r.set_padding(8, 4);
            CellLayoutExt::pack_start(&c, &r, false);
            CellLayoutExt::add_attribute(&c, &r, "pixbuf", SMALL);
        }
        let r = gtk::CellRendererText::new();
        r.set_ellipsize(gtk::pango::EllipsizeMode::End);
        CellLayoutExt::pack_start(&c, &r, true);
        CellLayoutExt::add_attribute(&c, &r, "text", col);
        c.set_resizable(true);
        list.append_column(&c);
        c
    };
    column("Nazwa", TITLE, true).set_fixed_width(330);
    column("Opis", ABOUT, false).set_expand(true);
    list.set_enable_search(false); // we have our own
    list.connect_row_activated({ let o = open.clone(); move |_, p, _| o(p) });

    // dragging an application out gives a copy of its launcher, e.g. a shortcut on the desktop
    let uri = move |p: Option<gtk::TreePath>| match at(&p?)?.0 { Kind::App(a) => Some(gio::File::for_path(a.filename()?).uri()), _ => None };
    let target = gtk::ffi::GtkTargetEntry { target: c"text/uri-list".as_ptr() as *mut _, flags: 0, info: 0 };
    // SAFETY: both widgets are alive and GTK copies the target; the safe bindings lack these calls.
    unsafe {
        use glib::translate::ToGlibPtr;
        gtk::ffi::gtk_icon_view_enable_model_drag_source(grid.to_glib_none().0, gdk::ffi::GDK_BUTTON1_MASK, &target, 1, gdk::ffi::GDK_ACTION_COPY);
        gtk::ffi::gtk_tree_view_enable_model_drag_source(list.to_glib_none().0, gdk::ffi::GDK_BUTTON1_MASK, &target, 1, gdk::ffi::GDK_ACTION_COPY);
    }
    let u = uri.clone();
    grid.connect_drag_data_get(move |g, _, d, _, _| if let Some(u) = u(g.selected_items().into_iter().next()) { d.set_uris(&[&u]); });
    list.connect_drag_data_get(move |l, _, d, _, _| if let Some(u) = uri(l.cursor().0) { d.set_uris(&[&u]); });

    let first = gtk::TreePath::new_first();
    search.connect_activate(move |s| if !s.text().is_empty() { open(&first) });

    let body = gtk::Stack::new();
    for (w, name) in [(grid.upcast_ref::<gtk::Widget>(), "grid"), (list.upcast_ref(), "list")] {
        let s = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        s.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        s.set_overlay_scrolling(false);
        s.add(w);
        s.show_all();
        body.add_named(&s, name);
    }
    let page = |list: bool| if list { "list" } else { "grid" };
    body.set_visible_child_name(page(view.list));

    let header = gtk::HeaderBar::new();
    header.set_title(Some("System"));
    header.set_has_subtitle(false);
    let view_state = Rc::new(RefCell::new(view));
    header.pack_start(&ui::choice(&["Siatka", "Lista"], view.list as usize, glib::clone!(@weak body, @strong view_state => move |i| {
        view_state.borrow_mut().list = i == 1;
        body.set_visible_child_name(page(i == 1));
    })));
    let close = gtk::Button::with_label("X");
    close.set_tooltip_text(Some("Zamknij"));
    close.style_context().add_class("close");
    header.pack_end(&close);
    header.pack_end(&search);
    Parts { header, body, search, close, view: view_state }
}

pub fn open(app: &gtk::Application, apps: impl FnOnce() -> Vec<Item>, scale: i32) {
    if let Some(w) = app.windows().into_iter().find(|w| w.widget_name() == NAME) { return w.present() }
    let view: View = config::read_state("folder.json");
    let p = build(apps(), scale, view);
    let win = gtk::Window::new(gtk::WindowType::Toplevel);
    win.set_widget_name(NAME);
    win.set_title("System");
    win.set_icon_name(Some("pixel-desktop"));
    win.set_default_size(view.width.max(500), view.height.max(300));
    win.set_position(gtk::WindowPosition::Center);
    ui::style(&win);
    win.set_titlebar(Some(&p.header));
    win.add(&p.body);
    p.close.connect_clicked(glib::clone!(@weak win => move |_| win.close()));
    let state = p.view;
    win.connect_delete_event(move |w, _| {
        let mut v = state.borrow_mut();
        if !w.is_maximized() { (v.width, v.height) = w.size() }
        config::save_state("folder.json", &*v);
        Propagation::Proceed
    });
    let search = p.search;
    win.connect_key_press_event(move |w, e| {
        if e.keyval() == gdk::keys::constants::Escape {
            if search.text().is_empty() { w.close() } else { search.set_text("") }
            return Propagation::Stop;
        }
        // typing anywhere searches
        let plain = !e.state().intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::MOD1_MASK);
        if plain && !search.has_focus() && e.keyval().to_unicode().is_some_and(|c| c.is_alphanumeric()) { search.grab_focus_without_selecting() }
        Propagation::Proceed
    });
    app.add_window(&win);
    win.show_all();
    if let Some(c) = p.body.visible_child().and_then(|s| s.downcast::<gtk::ScrolledWindow>().ok()).and_then(|s| s.child()) { c.grab_focus() }
    win.present();
}

pub fn render(out: &str, list: bool) {
    let apps = items::system_apps(&mut Default::default());
    let p = build(apps, config::load().scale, View { list, ..View::default() });
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.add(&p.header);
    b.pack_start(&p.body, true, true, 0);
    ui::snapshot(&b, 900, 600, out);
}

#[cfg(test)]
mod tests {
    #[test]
    fn search_needs_every_word() {
        assert!(super::matches("", "Panel", ""));
        assert!(super::matches("ustaw MYSZ", "Myszka", "Ustawienia kursora"));
        assert!(!super::matches("mysz druk", "Myszka", "Ustawienia kursora"));
    }
}
