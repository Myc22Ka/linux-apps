//! The process page: apps with their processes, the parent tree, or a flat list.
use crate::{act, sample::{bytes, read, users, Id, Proc}, ui};
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::{Cell, RefCell}, cmp::Ordering, collections::{HashMap, HashSet}, rc::Rc};

/// Programs that start others; what they start is an app of its own.
const LAUNCHERS: &[&str] = &["systemd", "init", "lightdm", "sddm", "gdm", "xfce4-session", "xfce4-panel", "xfdesktop", "xfsettingsd", "xfwm4", "gnome-shell", "gnome-session-binary", "plasmashell", "kwin_x11", "kwin_wayland", "ksmserver", "cinnamon", "mate-panel", "dbus-daemon", "dbus-broker", "pixel-desktop", "containerd-shim", "containerd-shim-runc-v2"];
/// Ending these ends the session or the system.
const VITAL: &[&str] = &["systemd", "init", "Xorg", "Xwayland", "lightdm", "sddm", "gdm", "dbus-daemon", "dbus-broker", "xfce4-session", "xfwm4", "gnome-shell", "gnome-session-binary", "kwin_x11", "kwin_wayland", "ksmserver", "NetworkManager", "systemd-logind", "systemd-udevd"];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "nu"];
const CROSS: [&str; 7] = ["##...##", "###.###", ".#####.", "..###..", ".#####.", "###.###", "##...##"];
const SECTIONS: [&str; 3] = ["Aplikacje", "W tle", "System"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row { pub key: i64, pub parent: i64, pub icon: String, pub name: String, pub pid: i32, pub user: String, pub cpu: f64, pub mem: u64, pub disk: f64, pub gpu: f64, pub state: String, pub ids: Vec<Id> }

pub struct Context { pub users: HashMap<u32, String>, pub me: u32,
    /// Program, window class or menu entry id, in lower case -> (name, icon).
    pub apps: HashMap<String, (String, String)>,
    /// Process -> class of its window; None when there is no X server to ask.
    pub windows: Option<HashMap<i32, String>> }
impl Context {
    pub fn new() -> Context {
        let mut apps = HashMap::new();
        let mut all: Vec<_> = gio::AppInfo::all().into_iter().filter(|a| a.should_show()).collect();
        all.sort_by_key(|a| a.id().map_or(0, |i| i.len())); // thunar before thunar-bulk-rename
        for a in all {
            let Some(icon) = a.icon().and_then(|i| IconExt::to_string(&i)) else { continue };
            let exe = a.executable().file_name().and_then(|e| e.to_str()).unwrap_or_default().to_string();
            let shared = matches!(exe.as_str(), "sh" | "bash" | "env" | "flatpak" | "python" | "python3" | "java" | "pkexec");
            let class = a.downcast_ref::<gio::DesktopAppInfo>().and_then(|d| d.startup_wm_class()).unwrap_or_default();
            let id = a.id().unwrap_or_default().trim_end_matches(".desktop").to_string();
            for k in [if shared { String::new() } else { exe }, class.to_string(), id] {
                if !k.is_empty() { apps.entry(k.to_lowercase()).or_insert_with(|| (a.name().to_string(), icon.to_string())); }
            }
        }
        Context { users: users(), me: unsafe { libc::getuid() }, apps, windows: windows() }
    }
    fn app(&self, p: &Proc) -> Option<&(String, String)> {
        self.windows.as_ref().and_then(|w| self.apps.get(&w.get(&p.pid)?.to_lowercase())).or_else(|| self.apps.get(&p.name.to_lowercase()))
    }
}
pub fn windows() -> Option<HashMap<i32, String>> {
    use x11rb::{connection::Connection, protocol::xproto::{AtomEnum, ConnectionExt}};
    let (c, s) = x11rb::connect(None).ok()?;
    let atom = |n: &str| Some(c.intern_atom(false, n.as_bytes()).ok()?.reply().ok()?.atom);
    let (list, pid) = (atom("_NET_CLIENT_LIST")?, atom("_NET_WM_PID")?);
    let get = |w, a, t: AtomEnum| c.get_property(false, w, a, t, 0, 4096).ok()?.reply().ok();
    Some(get(c.setup().roots[s].root, list, AtomEnum::WINDOW)?.value32()?.filter_map(|w| {
        let class = get(w, AtomEnum::WM_CLASS.into(), AtomEnum::STRING).map(|r| String::from_utf8_lossy(&r.value).split('\0').nth(1).unwrap_or_default().to_string()).unwrap_or_default();
        Some((get(w, pid, AtomEnum::CARDINAL)?.value32()?.next()? as i32, class))
    }).collect())
}

fn state(p: &Proc) -> &'static str { match p.state { 'R' => "działa", 'T' | 't' => "wstrzymany", 'Z' => "zakończony", 'D' => "czeka na dysk", _ => "" } }
fn key_of(s: &str) -> i64 { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); s.hash(&mut h); -((h.finish() >> 2) as i64) - 10 }

fn single(p: &Proc, parent: i64, c: &Context) -> Row {
    Row { key: p.pid as i64, parent, icon: c.app(p).map(|i| i.1.clone()).unwrap_or_else(|| "application-x-executable".into()), name: p.name.clone(), pid: p.pid,
        user: c.users.get(&p.uid).cloned().unwrap_or_else(|| p.uid.to_string()), cpu: p.cpu, mem: p.mem, disk: p.disk, gpu: p.gpu, state: state(p).into(), ids: vec![p.id()] }
}
fn add(r: &mut Row, p: &Proc) { r.cpu += p.cpu; r.mem += p.mem; r.disk += p.disk; r.gpu += p.gpu }

/// Rows to show, parents before children. `mode`: 0 apps, 1 tree, 2 list.
pub fn rows(procs: &[Proc], mode: usize, find: &str, c: &Context) -> Vec<Row> {
    let find = find.trim().to_lowercase();
    let by: HashMap<i32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    if !find.is_empty() {
        return procs.iter().filter(|p| p.name.to_lowercase().contains(&find) || p.pid.to_string() == find || c.app(p).is_some_and(|i| i.0.to_lowercase().contains(&find))
            || c.users.get(&p.uid).is_some_and(|u| *u == find)).map(|p| single(p, 0, c)).collect();
    }
    if mode == 2 { return procs.iter().map(|p| single(p, 0, c)).collect() }
    if mode == 1 {
        let (mut out, mut done) = (vec![], HashSet::new());
        let mut kids: HashMap<i32, Vec<&Proc>> = HashMap::new();
        for p in procs { kids.entry(if by.contains_key(&p.ppid) { p.ppid } else { 0 }).or_default().push(p) }
        let mut todo = vec![0];
        while let Some(at) = todo.pop() { for p in kids.get(&at).into_iter().flatten() { if done.insert(p.pid) { out.push(single(p, at as i64, c)); todo.push(p.pid) } } }
        return out;
    }
    let root = |p: &Proc| {
        let mut r = by[&p.pid];
        for _ in 0..64 { match by.get(&r.ppid) {
            // an app started from another one (a browser from the file manager) stands on its own
            Some(up) if up.name != r.name && c.windows.as_ref().is_some_and(|w| w.contains_key(&r.pid)) => break,
            Some(up) if up.pid > 2 && up.uid == r.uid && !LAUNCHERS.contains(&up.name.as_str()) => r = up,
            _ => break,
        } }
        r
    };
    let mut groups: HashMap<(usize, String), (Row, Vec<&Proc>)> = HashMap::new();
    let has_window: HashSet<&str> = procs.iter().filter(|p| !LAUNCHERS.contains(&p.name.as_str()) && match &c.windows { Some(w) => w.contains_key(&p.pid), None => c.app(root(p)).is_some() }).map(|p| root(p).name.as_str()).collect();
    for p in procs {
        let kernel = p.pid == 2 || p.ppid == 2;
        let name = if kernel { "Jądro systemu" } else { &root(p).name };
        let section = if p.uid != c.me { 2 } else if has_window.contains(name) { 0 } else { 1 };
        let g = groups.entry((section, name.to_string())).or_insert_with(|| {
            let (title, icon) = c.app(root(p)).cloned().unwrap_or_else(|| (name.into(), "application-x-executable".into()));
            (Row { key: key_of(&format!("{section}{name}")), parent: -1 - section as i64, icon, name: title, user: c.users.get(&p.uid).cloned().unwrap_or_default(), ..Default::default() }, vec![])
        });
        add(&mut g.0, p);
        g.0.ids.push(p.id());
        g.1.push(p);
    }
    let mut out: Vec<Row> = (0..3).map(|i| Row { key: -1 - i as i64, ..Default::default() }).collect();
    let mut count = [0; 3];
    for ((s, _), (mut g, members)) in groups {
        count[s] += 1;
        for p in &members { add(&mut out[s], p) }
        if let [p] = members[..] { g.pid = p.pid; g.state = state(p).into(); out.push(g) } else {
            g.name = format!("{} ({})", g.name, members.len());
            let k = g.key;
            out.push(g);
            out.extend(members.iter().map(|p| single(p, k, c)));
        }
    }
    for i in 0..3 { out[i].name = format!("{} ({})", SECTIONS[i], count[i]) }
    let mut i = 0;
    out.retain(|_| { i += 1; i > 3 || count[i - 1] > 0 });
    out
}

const TYPES: [glib::Type; 10] = [glib::Type::I64, glib::Type::STRING, glib::Type::STRING, glib::Type::I32, glib::Type::STRING, glib::Type::F64, glib::Type::U64, glib::Type::F64, glib::Type::F64, glib::Type::STRING];
type Shown = HashMap<i64, (gtk::TreeIter, Row)>;

pub struct Page { pub root: gtk::Box, pub search: gtk::SearchEntry, view: gtk::TreeView, store: gtk::TreeStore, shown: RefCell<Shown>, procs: RefCell<Vec<Proc>>, ctx: RefCell<Context>, mode: Cell<usize>, note: gtk::Label, end: gtk::Button,
    /// Row under the pointer, and whether the pointer is on its cross; the list then stands still.
    over: Rc<Cell<i64>>, hold: Cell<bool> }

impl Page {
    pub fn new() -> Rc<Page> {
        let store = gtk::TreeStore::new(&TYPES);
        let view = gtk::TreeView::builder().model(&store).enable_search(false).build();
        view.selection().set_mode(gtk::SelectionMode::Multiple);
        for (i, head) in [(2, "Nazwa"), (5, "Procesor"), (6, "Pamięć"), (7, "Dysk"), (8, "Grafika"), (3, "PID"), (4, "Użytkownik"), (9, "Stan")] {
            let col = gtk::TreeViewColumn::builder().title(head).resizable(true).sort_column_id(i).build();
            let cell = gtk::CellRendererText::builder().ypad(5).xpad(6).build();
            if i == 2 {
                let pic = gtk::CellRendererPixbuf::builder().stock_size(3).build();
                gtk::prelude::CellLayoutExt::pack_start(&col, &pic, false);
                gtk::prelude::TreeViewColumnExt::set_cell_data_func(&col, &pic, Some(Box::new(|_, cell, m, it| cell.set_property("gicon", m.value(it, 1).get::<String>().ok().filter(|s| !s.is_empty()).and_then(|s| gio::Icon::for_string(&s).ok())))));
                cell.set_ellipsize(gtk::pango::EllipsizeMode::End);
                col.set_expand(true);
                col.set_min_width(220);
            }
            gtk::prelude::CellLayoutExt::pack_start(&col, &cell, true);
            if matches!(i, 3 | 5..=8) { cell.set_xalign(1.); col.set_alignment(1.); col.set_min_width(if i == 3 { 76 } else { 96 }) }
            gtk::prelude::TreeViewColumnExt::set_cell_data_func(&col, &cell, Some(Box::new(move |_, cell, m, it| {
                let num = |c: i32| m.value(it, c).get::<f64>().unwrap_or(0.);
                let top = m.value(it, 0).get::<i64>().is_ok_and(|k| (-3..0).contains(&k));
                let (text, heat) = match i {
                    3 => (match m.value(it, 3).get::<i32>() { Ok(p) if p > 0 => p.to_string(), _ => String::new() }, 0),
                    5 | 8 => { let v = num(i); (if v < 0.05 { "–".into() } else { format!("{v:.1} %").replace('.', ",") }, if v < 0.05 { -1 } else { (v >= 1.) as i32 + (v >= 8.) as i32 + (v >= 25.) as i32 }) }
                    6 => { let v = m.value(it, 6).get::<u64>().unwrap_or(0); (bytes(v as f64), if v < 1 << 20 { -1 } else { (v > 100 << 20) as i32 + (v > 500 << 20) as i32 + (v > 2 << 30) as i32 }) }
                    7 => { let v = num(7); (if v < 1. { "–".into() } else { bytes(v) + "/s" }, if v < 1. { -1 } else { (v > 1e5) as i32 + (v > 1e6) as i32 + (v > 2e7) as i32 }) }
                    _ => (m.value(it, i).get::<String>().unwrap_or_default(), if i == 4 { -1 } else { 0 }),
                };
                cell.set_property("text", text);
                cell.set_property("foreground", if top { "#bd94d1" } else { ["#6d5a99", "#f4ebde", "#f4ebde", "#ffe6a0", "#ffffff"][(heat + 1) as usize] });
                cell.set_property("cell-background", if top || heat < 1 { None } else { Some(["#2a2050", "#53316a", "#a0503f"][(heat - 1) as usize]) });
                cell.set_property("weight", if top { 700 } else { 400 });
            })));
            if i == 4 { col.set_visible(false) } // the app view groups by owner already
            view.append_column(&col);
        }
        let over = Rc::new(Cell::new(0));
        let cross = gtk::TreeViewColumn::builder().sizing(gtk::TreeViewColumnSizing::Fixed).fixed_width(44).build();
        let pic = gtk::CellRendererPixbuf::new();
        gtk::prelude::CellLayoutExt::pack_start(&cross, &pic, true);
        let (dim, hot, o) = (ui::picture(&CROSS, 0x6d5a99), ui::picture(&CROSS, ui::CORAL), over.clone());
        gtk::prelude::TreeViewColumnExt::set_cell_data_func(&cross, &pic, Some(Box::new(move |_, cell, m, it| {
            let k = m.value(it, 0).get::<i64>().unwrap_or(0);
            cell.set_property("pixbuf", if (-3..0).contains(&k) { None } else if k == o.get() { hot.clone() } else { dim.clone() });
        })));
        view.append_column(&cross);
        view.set_has_tooltip(true);
        view.add_events(gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK);
        view.set_expander_column(view.column(0).as_ref());
        for i in 2..10u32 {
            store.set_sort_func(gtk::SortColumn::Index(i), move |m, a, b| {
                let key = |it| m.value(it, 0).get::<i64>().unwrap_or(0);
                let (ka, kb) = (key(a), key(b));
                // sections keep their order whichever way the column is sorted
                if (-3..0).contains(&ka) && (-3..0).contains(&kb) {
                    let desc = m.downcast_ref::<gtk::TreeStore>().and_then(|s| s.sort_column_id()).is_some_and(|s| s.1 == gtk::SortType::Descending);
                    return if desc { ka.cmp(&kb) } else { kb.cmp(&ka) };
                }
                let f = |it| m.value(it, i as i32).get::<f64>().unwrap_or(0.);
                let s = |it, c| m.value(it, c).get::<String>().unwrap_or_default().to_lowercase();
                let o = match i { 3 => m.value(a, 3).get::<i32>().unwrap_or(0).cmp(&m.value(b, 3).get::<i32>().unwrap_or(0)), 5 | 7 | 8 => f(a).partial_cmp(&f(b)).unwrap_or(Ordering::Equal),
                    6 => m.value(a, 6).get::<u64>().unwrap_or(0).cmp(&m.value(b, 6).get::<u64>().unwrap_or(0)), _ => s(a, i as i32).cmp(&s(b, i as i32)) };
                o.then_with(|| s(b, 2).cmp(&s(a, 2))).then(ka.cmp(&kb))
            });
        }
        store.set_sort_column_id(gtk::SortColumn::Index(5), gtk::SortType::Descending);

        let root = ui::column(0);
        let bar = ui::row(8);
        bar.style_context().add_class("bar");
        let search = gtk::SearchEntry::builder().placeholder_text("Szukaj nazwy, PID…").width_chars(26).build();
        let end = gtk::Button::builder().label("Zakończ").sensitive(false).build();
        end.style_context().add_class("danger");
        let note = ui::label("", "hint");
        let page = Rc::new(Page { root: root.clone(), search: search.clone(), view: view.clone(), store, shown: Default::default(), procs: Default::default(), ctx: RefCell::new(Context::new()), mode: Cell::new(0), note: note.clone(), end: end.clone(), over: over.clone(), hold: Cell::new(false) });
        let p = Rc::downgrade(&page);
        bar.add(&ui::choice(&["Aplikacje", "Drzewo", "Lista"], 0, move |i| if let Some(p) = p.upgrade() { p.mode.set(i); if let Some(c) = p.view.column(6) { c.set_visible(i != 0) } p.clear(); p.fill() }));
        bar.add(&search);
        bar.pack_end(&end, false, false, 0);
        bar.pack_end(&note, false, false, 8);
        root.add(&bar);
        root.add(&ui::scroll(&view));

        let p = Rc::downgrade(&page);
        search.connect_search_changed(move |_| if let Some(p) = p.upgrade() { p.clear(); p.fill() });
        let p = Rc::downgrade(&page);
        end.connect_clicked(move |_| if let Some(p) = p.upgrade() { p.finish(libc::SIGTERM, false) });
        let p = Rc::downgrade(&page);
        view.selection().connect_changed(move |_| if let Some(p) = p.upgrade() { p.end.set_sensitive(!p.selected().is_empty()) });
        let p = Rc::downgrade(&page);
        view.connect_key_press_event(move |_, e| {
            if let (Some(p), gdk::keys::constants::Delete) = (p.upgrade(), e.keyval()) { p.finish(if e.state().contains(gdk::ModifierType::SHIFT_MASK) { libc::SIGKILL } else { libc::SIGTERM }, false); return glib::Propagation::Stop }
            glib::Propagation::Proceed
        });
        let (p, x) = (Rc::downgrade(&page), cross.clone());
        view.connect_motion_notify_event(move |v, e| {
            if let Some(p) = p.upgrade() {
                let at = p.row_at(e.position()).filter(|a| a.1 == x).map_or(0, |a| a.0);
                p.hold.set(at != 0);
                if p.over.replace(at) != at { v.queue_draw() }
            }
            glib::Propagation::Proceed
        });
        let p = Rc::downgrade(&page);
        view.connect_leave_notify_event(move |v, _| { if let Some(p) = p.upgrade() { p.hold.set(false); p.over.set(0); v.queue_draw() } glib::Propagation::Proceed });
        let p = Rc::downgrade(&page);
        view.connect_query_tooltip(move |_, _, _, _, t| {
            let Some(name) = p.upgrade().and_then(|p| p.shown.borrow().get(&p.over.get()).map(|s| s.1.name.clone())) else { return false };
            t.set_text(Some(&format!("Zakończ: {name}")));
            true
        });
        let (p, x) = (Rc::downgrade(&page), cross.clone());
        view.connect_button_press_event(move |_, e| {
            let Some((k, _)) = p.upgrade().filter(|_| e.button() == 1).and_then(|p| p.row_at(e.position())).filter(|a| a.1 == x) else { return glib::Propagation::Proceed };
            if let (Some(p), gdk::EventType::ButtonPress) = (p.upgrade(), e.event_type()) { p.end_row(k) }
            glib::Propagation::Stop
        });
        let p = Rc::downgrade(&page);
        view.connect_button_press_event(move |v, e| {
            let (Some(p), 3, (x, y)) = (p.upgrade(), e.button(), e.position()) else { return glib::Propagation::Proceed };
            if let Some((Some(path), ..)) = v.path_at_pos(x as i32, y as i32) {
                if !v.selection().path_is_selected(&path) { v.selection().unselect_all(); v.selection().select_path(&path) }
                p.menu(e);
            }
            glib::Propagation::Stop
        });
        let p = Rc::downgrade(&page);
        view.connect_popup_menu(move |_| { if let (Some(p), Some(e)) = (p.upgrade(), gtk::current_event()) { p.menu(&e) } true });
        page
    }

    pub fn update(&self, procs: Vec<Proc>) {
        { let mut c = self.ctx.borrow_mut(); if c.windows.is_some() { c.windows = windows() } }
        self.procs.replace(procs);
        if !self.hold.get() || !self.view.is_mapped() { self.fill() }
    }
    fn row_at(&self, (x, y): (f64, f64)) -> Option<(i64, gtk::TreeViewColumn)> {
        let (path, col, ..) = self.view.path_at_pos(x as i32, y as i32)?;
        Some((self.store.value(&self.store.iter(&path?)?, 0).get().ok()?, col?))
    }
    /// The cross: ends one process, or an app with all of its processes.
    fn end_row(self: &Rc<Self>, key: i64) {
        let ids = self.shown.borrow().get(&key).map(|s| s.1.ids.clone()).unwrap_or_default();
        if ids.is_empty() { return }
        end(&self.view, ids.iter().map(|i| (*i, self.name(*i))).collect(), libc::SIGTERM);
        // show the result at once instead of at the next sample
        let p = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || if let Some(p) = p.upgrade() {
            let left = act::alive(&ids);
            p.procs.borrow_mut().retain(|x| !ids.contains(&x.id()) || left.contains(&x.id()));
            p.fill();
        });
    }
    fn clear(&self) { self.shown.borrow_mut().clear(); self.store.clear() }

    /// Changes only what differs, so selection, open rows and scrolling stay.
    fn fill(&self) {
        let procs = self.procs.borrow();
        let want = rows(&procs, self.mode.get(), &self.search.text(), &self.ctx.borrow());
        self.note.set_text(&count_text(procs.len()));
        let keys: HashMap<i64, i64> = want.iter().map(|r| (r.key, r.parent)).collect();
        // removing a row removes everything below it
        let mut gone: HashSet<i64> = self.shown.borrow().iter().filter(|(k, (_, r))| keys.get(k) != Some(&r.parent)).map(|(k, _)| *k).collect();
        loop {
            let more: Vec<i64> = self.shown.borrow().iter().filter(|(k, (_, r))| gone.contains(&r.parent) && !gone.contains(k)).map(|(k, _)| *k).collect();
            if more.is_empty() { break }
            gone.extend(more);
        }
        for k in &gone {
            let Some((it, r)) = self.shown.borrow_mut().remove(k) else { continue };
            if !gone.contains(&r.parent) { self.store.remove(&it); }
        }
        let mut open = vec![];
        for r in want {
            let old = self.shown.borrow().get(&r.key).cloned();
            match old {
                Some((_, o)) if o == r => {}
                Some((it, o)) => {
                    // touching the sorted column moves rows, so write only real changes
                    if o.icon != r.icon { self.store.set_value(&it, 1, &r.icon.to_value()) }
                    if o.name != r.name { self.store.set_value(&it, 2, &r.name.to_value()) }
                    if o.pid != r.pid { self.store.set_value(&it, 3, &r.pid.to_value()) }
                    if o.cpu != r.cpu { self.store.set_value(&it, 5, &r.cpu.to_value()) }
                    if o.mem != r.mem { self.store.set_value(&it, 6, &r.mem.to_value()) }
                    if o.disk != r.disk { self.store.set_value(&it, 7, &r.disk.to_value()) }
                    if o.gpu != r.gpu { self.store.set_value(&it, 8, &r.gpu.to_value()) }
                    if o.state != r.state { self.store.set_value(&it, 9, &r.state.to_value()) }
                    self.shown.borrow_mut().insert(r.key, (it, r));
                }
                None => {
                    let up = self.shown.borrow().get(&r.parent).map(|s| s.0.clone());
                    let it = self.store.insert_with_values(up.as_ref(), None, &[(0, &r.key), (1, &r.icon), (2, &r.name), (3, &r.pid), (4, &r.user), (5, &r.cpu), (6, &r.mem), (7, &r.disk), (8, &r.gpu), (9, &r.state)]);
                    if (-3..0).contains(&r.key) || (self.mode.get() == 1 && r.parent == 0) { open.push(it.clone()) }
                    self.shown.borrow_mut().insert(r.key, (it, r));
                }
            }
        }
        for it in open { if let Some(p) = self.store.path(&it) { self.view.expand_row(&p, false); } }
        self.end.set_sensitive(!self.selected().is_empty());
    }

    /// Selected processes; an app stands for all of its processes, a section for none.
    fn selected(&self) -> Vec<Id> {
        let shown = self.shown.borrow();
        let (paths, m) = self.view.selection().selected_rows();
        let mut out = vec![];
        for k in paths.iter().filter_map(|p| m.value(&m.iter(p)?, 0).get::<i64>().ok()) {
            for i in shown.get(&k).map(|s| &s.1.ids).into_iter().flatten() { if !out.contains(i) { out.push(*i) } }
        }
        out
    }
    fn name(&self, i: Id) -> String { self.procs.borrow().iter().find(|p| p.id() == i).map(|p| p.name.clone()).unwrap_or_default() }

    fn finish(&self, sig: i32, tree: bool) {
        let mut ids = self.selected();
        if ids.is_empty() { return }
        if tree { ids = act::with_children(&ids) }
        end(&self.view, ids.into_iter().map(|i| (i, self.name(i))).collect(), sig);
    }

    fn menu(&self, e: &gdk::Event) {
        let ids = self.selected();
        if ids.is_empty() { return }
        let menu = gtk::Menu::new();
        ui::style(&menu);
        menu.set_attach_widget(Some(&self.view));
        let v = self.view.clone();
        let item = |m: &gtk::Menu, text: &str, f: Box<dyn Fn()>| { let i = gtk::MenuItem::with_label(text); i.connect_activate(move |_| f()); m.append(&i) };
        let named: Vec<(Id, String)> = ids.iter().map(|i| (*i, self.name(*i))).collect();
        let ending = |sig, tree| { let (v, n, ids, procs) = (v.clone(), named.clone(), ids.clone(), self.procs.borrow().clone()); Box::new(move || {
            let list = if tree { act::with_children(&ids).into_iter().map(|i| (i, procs.iter().find(|p| p.id() == i).map(|p| p.name.clone()).unwrap_or_default())).collect() } else { n.clone() };
            end(&v, list, sig)
        }) as Box<dyn Fn()> };
        item(&menu, "Zakończ", ending(libc::SIGTERM, false));
        item(&menu, "Zakończ razem z podrzędnymi", ending(libc::SIGTERM, true));
        item(&menu, "Wymuś zakończenie", ending(libc::SIGKILL, false));
        menu.append(&gtk::SeparatorMenuItem::new());
        let send = |sig: i32| { let (v, ids) = (v.clone(), ids.clone()); Box::new(move || { let left = act::signal(&ids, sig); admin_kill(&v, &left, sig) }) as Box<dyn Fn()> };
        let stopped = self.procs.borrow().iter().any(|p| p.state == 'T' && ids.contains(&p.id()));
        if stopped { item(&menu, "Wznów", send(libc::SIGCONT)) } else {
            let (v, n) = (v.clone(), named.clone());
            item(&menu, "Wstrzymaj", Box::new(move || if let Some((_, x)) = n.iter().find(|x| VITAL.contains(&x.1.as_str())) { ui::tell(&v, &format!("Wstrzymanie „{x}” zablokowałoby cały pulpit.")) } else { let ids: Vec<Id> = n.iter().map(|x| x.0).collect(); admin_kill(&v, &act::signal(&ids, libc::SIGSTOP), libc::SIGSTOP) }));
        }
        let nice = gtk::Menu::new();
        ui::style(&nice);
        let now = self.procs.borrow().iter().find(|p| p.id() == ids[0]).map_or(0, |p| p.nice);
        for (t, n) in [("Wysoki", -5), ("Zwykły", 0), ("Niski", 10), ("Najniższy", 19)] {
            let (v, ids) = (v.clone(), ids.clone());
            item(&nice, &format!("{} {t}", if n == now { "•" } else { " " }), Box::new(move || {
                let left = act::renice(&ids, n);
                if !left.is_empty() { ui::as_admin(&v, ["renice".into(), "-n".into(), n.to_string(), "-p".into()].into_iter().chain(left.iter().map(|p| p.to_string())).collect()) }
            }));
        }
        let sub = gtk::MenuItem::with_label("Priorytet");
        sub.set_submenu(Some(&nice));
        menu.append(&sub);
        { let (v, ids) = (v.clone(), ids.clone()); item(&menu, "Rdzenie procesora…", Box::new(move || cores(&v, &ids))) }
        menu.append(&gtk::SeparatorMenuItem::new());
        let pid = self.view.selection().selected_rows().0.first().and_then(|p| self.store.iter(p)).and_then(|i| self.store.value(&i, 3).get::<i32>().ok()).filter(|p| *p > 0).unwrap_or(ids[0].0);
        if let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) {
            item(&menu, "Otwórz folder programu", Box::new(move || if let Some(d) = exe.parent() { let _ = gio::AppInfo::launch_default_for_uri(&gio::File::for_path(d).uri(), gio::AppLaunchContext::NONE); }));
        }
        let cmd = read(format!("/proc/{pid}/cmdline")).replace('\0', " ").trim().to_string();
        if !cmd.is_empty() { item(&menu, "Kopiuj polecenie", Box::new(move || gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&cmd))) }
        menu.show_all();
        menu.popup_at_pointer(Some(e));
    }
}

fn count_text(n: usize) -> String { format!("{n} {}", match (n, n % 10, n % 100) { (1, ..) => "proces", (_, 2..=4, x) if !(12..=14).contains(&x) => "procesy", _ => "procesów" }) }
fn admin_kill(on: &impl IsA<gtk::Widget>, left: &[i32], sig: i32) {
    if !left.is_empty() { ui::as_admin(on, ["kill".into(), format!("-{sig}"), "--".into()].into_iter().chain(left.iter().map(|p| p.to_string())).collect()) }
}
/// Why to ask before ending: one of the processes keeps the system up, or a terminal has something running in it.
fn risk(list: &[(Id, String)]) -> Option<(String, &'static str)> {
    if let Some((_, v)) = list.iter().find(|l| VITAL.contains(&l.1.as_str()) || l.0 .0 == 1) { return Some((format!("„{v}” utrzymuje działanie systemu"), "Zakończenie go może zamknąć wszystkie okna i wylogować Cię bez zapisania pracy.")) }
    (list.len() > 1 && list.iter().any(|l| SHELLS.contains(&l.1.as_str()))).then(|| (format!("Zakończyć razem procesy: {}?", list.len()), "To terminal albo skrypt. Wszystko, co w nim działa, też zostanie przerwane."))
}
/// Ends processes. Asks first when there is a risk or when forcing; offers force to those that ignore a polite request.
pub fn end(on: &impl IsA<gtk::Widget>, list: Vec<(Id, String)>, sig: i32) {
    let w = on.clone().upcast::<gtk::Widget>();
    let l = list.clone();
    let go = move || {
        let ids: Vec<Id> = l.iter().map(|l| l.0).collect();
        let denied = act::signal(&ids, sig);
        admin_kill(&w, &denied, sig);
        if sig != libc::SIGTERM { return }
        let (w, l) = (w.clone(), l.clone());
        glib::timeout_add_local_once(std::time::Duration::from_secs(4), move || {
            let left = act::alive(&ids.iter().filter(|i| !denied.contains(&i.0)).copied().collect::<Vec<_>>());
            let Some((_, name)) = l.iter().find(|x| left.contains(&x.0)) else { return };
            let v = w.clone();
            ui::confirm(&w, &format!("„{name}” nadal działa"), "Program nie zareagował na prośbę o zamknięcie. Wymuszenie zadziała od razu, ale niezapisane dane przepadną.", "Wymuś", move || admin_kill(&v, &act::signal(&left, libc::SIGKILL), libc::SIGKILL));
        });
    };
    if let Some((text, more)) = risk(&list) { return ui::confirm(on, &text, more, "Zakończ mimo to", go) }
    if sig != libc::SIGKILL { return go() }
    let mut names: Vec<&str> = list.iter().map(|l| l.1.as_str()).collect();
    names.sort(); names.dedup();
    let names = names.iter().take(6).copied().collect::<Vec<_>>().join(", ") + if names.len() > 6 { "…" } else { "" };
    ui::confirm(on, &format!("Wymusić zakończenie procesów: {}?", list.len()), &format!("{names}\n\nNiezapisane dane przepadną."), "Wymuś", go)
}

fn cores(on: &gtk::TreeView, ids: &[Id]) {
    let d = gtk::Dialog::with_buttons(Some("Rdzenie procesora"), on.toplevel().and_then(|t| t.downcast::<gtk::Window>().ok()).as_ref(), gtk::DialogFlags::MODAL, &[("Anuluj", gtk::ResponseType::Cancel), ("Ustaw", gtk::ResponseType::Accept)]);
    ui::style(&d);
    let b = d.content_area();
    b.set_spacing(8); b.set_border_width(12);
    b.add(&ui::label("Na których rdzeniach może działać:", ""));
    let now = act::cores(ids[0].0);
    let flow = gtk::FlowBox::builder().max_children_per_line(8).selection_mode(gtk::SelectionMode::None).build();
    let all = std::fs::read_dir("/sys/devices/system/cpu").into_iter().flatten().flatten().filter(|e| e.file_name().to_str().and_then(|n| n.strip_prefix("cpu")).is_some_and(|n| n.parse::<u32>().is_ok())).count();
    let checks: Vec<gtk::CheckButton> = (0..all).map(|i| { let c = gtk::CheckButton::with_label(&i.to_string()); c.set_active(now.contains(&i)); flow.add(&c); c }).collect();
    b.add(&flow);
    let (on, ids) = (on.clone(), ids.to_vec());
    d.connect_response(move |d, r| {
        let set: Vec<usize> = checks.iter().enumerate().filter(|c| c.1.is_active()).map(|c| c.0).collect();
        if r == gtk::ResponseType::Accept {
            if set.is_empty() { return ui::tell(d, "Zaznacz co najmniej jeden rdzeń.") }
            let left = act::set_cores(&ids, &set);
            let list = set.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
            // taskset takes one process at a time
            if let [p] = left[..] { ui::as_admin(&on, vec!["taskset".into(), "-acp".into(), list, p.to_string()]) } else if !left.is_empty() { ui::tell(&on, "Część procesów należy do systemu i nie została zmieniona.") }
        }
        d.close();
    });
    d.show_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(pid: i32, ppid: i32, name: &str, uid: u32, cpu: f64) -> Proc { Proc { pid, ppid, name: name.into(), uid, cpu, mem: 10, start: pid as u64, state: 'S', ..Default::default() } }
    fn ctx() -> Context { Context { users: [(0, "root".into()), (1000, "ola".into())].into(), me: 1000, apps: [("google-chrome".into(), ("Google Chrome".into(), "google-chrome".into()))].into(), windows: Some([(20, "Google-chrome".into()), (10, "Session".into())].into()) } }
    fn some() -> Vec<Proc> { vec![p(1, 0, "systemd", 0, 0.), p(2, 0, "kthreadd", 0, 0.), p(3, 2, "kworker/0:1 (x)", 0, 1.), p(10, 1, "xfce4-session", 1000, 0.), p(11, 10, "Files", 1000, 0.), p(20, 11, "chrome", 1000, 5.), p(21, 20, "chrome", 1000, 7.), p(22, 21, "helper", 1000, 1.), p(30, 1, "chrome", 1000, 2.), p(40, 10, "notes", 1000, 0.)] }

    #[test] fn apps() {
        let r = rows(&some(), 0, "", &ctx());
        let app = r.iter().find(|r| r.name.starts_with("Google Chrome")).unwrap();
        assert_eq!((app.name.as_str(), app.cpu, app.mem, app.ids.len(), app.parent), ("Google Chrome (4)", 15., 40, 4, -1));
        assert_eq!(r.iter().filter(|r| r.parent == app.key).count(), 4);
        assert_eq!(r.iter().find(|r| r.name == "notes").unwrap().parent, -2);
        assert_eq!(r.iter().find(|r| r.name == "Jądro systemu (2)").unwrap().parent, -3);
        assert!(r[0].ids.is_empty() && r[0].name == "Aplikacje (1)");
    }
    #[test] fn parents_come_first_and_keys_are_unique() {
        for (mode, find) in [(0, ""), (1, ""), (2, ""), (0, "chr")] {
            let r = rows(&some(), mode, find, &ctx());
            let mut seen = HashSet::from([0]);
            for x in &r { assert!(seen.contains(&x.parent), "{x:?}"); assert!(seen.insert(x.key), "{x:?}") }
        }
    }
    #[test] fn plurals() { assert_eq!([1, 3, 5, 12, 22, 112].map(count_text), ["1 proces", "3 procesy", "5 procesów", "12 procesów", "22 procesy", "112 procesów"]) }
    #[test] fn tree_survives_loops() { assert!(rows(&[p(5, 6, "a", 0, 0.), p(6, 5, "b", 0, 0.)], 1, "", &ctx()).is_empty()) }
    /// Random processes come, go, move and change; the shown tree must match and a selected row must stay selected.
    #[test] fn view() {
        if gtk::init().is_err() { return } // no display
        end_button_ends_the_selected_process();
        cross_ends_the_row();
        view_follows_changes();
    }
    fn end_button_ends_the_selected_process() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let page = Page::new();
        page.mode.set(2);
        page.update(crate::sample::Sampler::default().sample().1);
        assert!(!page.end.is_sensitive());
        let it = page.shown.borrow()[&(child.id() as i64)].0.clone();
        page.view.selection().select_iter(&it);
        assert!(page.end.is_sensitive());
        page.end.clicked();
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
    }
    fn cross_ends_the_row() {
        let mut c = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let page = Page::new();
        page.mode.set(2);
        page.update(crate::sample::Sampler::default().sample().1);
        let key = c.id() as i64;
        let off = gtk::OffscreenWindow::new();
        page.root.set_size_request(900, 500);
        off.add(&page.root);
        off.show_all();
        while gtk::events_pending() { gtk::main_iteration(); }
        // a left click in the middle of a cell, as the mouse would send it
        let click = |col: i32| {
            let path = page.store.path(&page.shown.borrow()[&key].0).unwrap();
            page.view.scroll_to_cell(Some(&path), None::<&gtk::TreeViewColumn>, false, 0., 0.);
            while gtk::events_pending() { gtk::main_iteration(); }
            let a = page.view.cell_area(Some(&path), page.view.column(col).as_ref());
            let mut e = gdk::Event::new(gdk::EventType::ButtonPress);
            unsafe {
                use glib::translate::ToGlibPtrMut;
                let raw: *mut gdk::ffi::GdkEvent = e.to_glib_none_mut().0;
                let b = &mut *(raw as *mut gdk::ffi::GdkEventButton);
                (b.x, b.y, b.button) = ((a.x() + a.width() / 2) as f64, (a.y() + a.height() / 2) as f64, 1);
            }
            page.view.emit_by_name::<bool>("button-press-event", &[&e])
        };
        assert!(page.row_at((5., 5.)).is_some());
        assert!(click(8), "the cross takes the click");
        let main = glib::MainLoop::new(None, false);
        let m = main.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || m.quit());
        main.run();
        assert!(!page.shown.borrow().contains_key(&key), "the row goes at once");
        assert!(c.wait().unwrap().code().is_none());
    }
    #[test] fn asks_only_when_risky() {
        let l = |n: &[&str]| n.iter().enumerate().map(|(i, n)| ((i as i32 + 50, 1), n.to_string())).collect::<Vec<_>>();
        assert!(risk(&l(&["chrome", "chrome", "cat"])).is_none() && risk(&l(&["zsh"])).is_none());
        assert!(risk(&l(&["kitty", "zsh", "cargo"])).is_some() && risk(&l(&["xfwm4"])).is_some());
    }
    fn view_follows_changes() {
        let page = Page::new();
        page.ctx.replace(ctx());
        let mut seed = 7u64;
        let mut rnd = |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
        for round in 0..300 {
            if round % 60 == 0 { page.mode.set(round / 60 % 3); page.clear() }
            let mut l = vec![p(1, 0, "systemd", 0, 0.), p(500, 1, "stays", 1000, 1.)];
            for i in 2..60 { if rnd(3) > 0 { let up = rnd(i) as i32; l.push(p(i as i32, up, ["a", "b", "chrome", "zsh"][rnd(4) as usize], if rnd(3) == 0 { 0 } else { 1000 }, rnd(900) as f64 / 10.)) } }
            page.procs.replace(l.clone());
            page.fill();
            let want = rows(&l, page.mode.get(), "", &page.ctx.borrow());
            let mut got = vec![];
            page.store.foreach(|m, _, it| {
                let up = m.iter_parent(it).map_or(0, |u| m.value(&u, 0).get::<i64>().unwrap());
                got.push((m.value(it, 0).get::<i64>().unwrap(), up, m.value(it, 2).get::<String>().unwrap(), (m.value(it, 5).get::<f64>().unwrap() * 100.).round()));
                false
            });
            let mut want: Vec<_> = want.into_iter().map(|r| (r.key, r.parent, r.name, (r.cpu * 100.).round())).collect();
            let by = |a: &(i64, i64, String, f64), b: &(i64, i64, String, f64)| a.0.cmp(&b.0);
            want.sort_by(by); got.sort_by(by);
            assert_eq!(got, want, "round {round}");
            if round % 60 == 0 { let it = page.shown.borrow().values().find(|s| s.1.name == "stays").unwrap().0.clone(); page.view.selection().select_iter(&it) }
            assert_eq!(page.selected(), vec![(500, 500)], "round {round}");
        }
    }
    #[test] fn search() {
        let n = |f| rows(&some(), 0, f, &ctx()).len();
        assert_eq!((n("CHROME"), n("40"), n("google"), n("root"), n("nic")), (3, 1, 1, 3, 0));
    }
}
