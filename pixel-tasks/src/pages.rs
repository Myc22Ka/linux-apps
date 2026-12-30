//! Performance, history, connections and file pages.
use crate::{act, history::{self, Point}, procs, sample::{bytes, users, Id, Machine}, ui::{self, Graph}};
use gtk::{cairo, gdk, gio, glib, prelude::*};
use std::{cell::{Cell, RefCell}, path::PathBuf, rc::Rc};

fn num(v: f64) -> String { format!("{v:.1}").replace('.', ",") }

struct Card { root: gtk::Box, value: gtk::Label, info: gtk::Label, graph: Graph }
fn card(title: &str, max: Option<f64>) -> Card {
    let c = Card { root: ui::column(8), value: ui::label("", "value"), info: ui::label("", "hint"), graph: Graph::new(90, max, 6.) };
    c.root.style_context().add_class("card");
    let top = ui::row(8);
    top.add(&ui::label(title, "section"));
    top.pack_end(&c.value, false, false, 0);
    c.info.set_line_wrap(true);
    c.root.add(&top); c.root.add(&c.graph.area); c.root.add(&c.info);
    c
}

/// Small live tiles above the process list; clicking one opens the performance page.
pub struct Strip { pub root: gtk::Box, tiles: Vec<(gtk::Label, Graph)> }
impl Strip {
    pub fn new(open: impl Fn() + Clone + 'static) -> Strip {
        let root = ui::row(8);
        root.set_homogeneous(true);
        root.set_margin_start(12); root.set_margin_end(12); root.set_margin_top(12);
        let tiles = [("Procesor", Some(100.)), ("Pamięć", Some(100.)), ("Dysk", None), ("Sieć", None), ("Grafika", Some(100.))].map(|(t, max)| {
            let (e, b, top, v, g) = (gtk::Button::new(), ui::column(6), ui::row(4), ui::label("", "value"), Graph::new(35, max, 5.));
            e.style_context().add_class("tile");
            g.area.set_vexpand(false);
            top.add(&ui::label(t, "hint")); top.pack_end(&v, false, false, 0);
            b.add(&top); b.add(&g.area); e.add(&b);
            let open = open.clone();
            e.connect_clicked(move |_| open());
            root.add(&e);
            (v, g)
        });
        Strip { root, tiles: tiles.into() }
    }
    pub fn update(&self, m: &Machine) {
        let p = |v: f64| format!("{v:.0} %");
        let r = |v: f64| if v < 1. { "–".into() } else { bytes(v) + "/s" };
        for ((l, g), (t, a, b)) in self.tiles.iter().zip([(p(m.cpu), m.cpu, 0.), (p(m.mem()), m.mem(), 0.), (r(m.read + m.write), m.read, m.write), (r(m.down + m.up), m.down, m.up), (p(m.gpu), m.gpu, 0.)]) { l.set_text(&t); g.push(a, b) }
    }
}

pub struct Performance { pub root: gtk::ScrolledWindow, cpu: Card, mem: Card, disk: Card, net: Card, gpu: Card, chips: gtk::FlowBox, chip: RefCell<Vec<gtk::Label>>, cores: gtk::FlowBox, bars: RefCell<Vec<(gtk::Label, Graph)>> }
impl Performance {
    pub fn new() -> Performance {
        let g = gtk::Grid::builder().column_homogeneous(true).row_spacing(12).column_spacing(12).border_width(12).build();
        let [cpu, mem, disk, net, gpu] = [("Procesor", Some(100.)), ("Pamięć", Some(100.)), ("Dysk", None), ("Sieć", None), ("Karta graficzna", Some(100.))].map(|(t, m)| card(t, m));
        let cores = gtk::FlowBox::builder().homogeneous(true).selection_mode(gtk::SelectionMode::None).column_spacing(10).row_spacing(6).build();
        cpu.root.add(&cores);
        let chips = gtk::FlowBox::builder().max_children_per_line(12).selection_mode(gtk::SelectionMode::None).column_spacing(8).row_spacing(8).build();
        let sensors = ui::column(8);
        sensors.style_context().add_class("card");
        sensors.add(&ui::label("Czujniki i bateria", "section"));
        sensors.add(&chips);
        for (c, x, y, w) in [(&cpu.root, 0, 0, 4), (&mem.root, 4, 0, 2), (&disk.root, 0, 1, 2), (&net.root, 2, 1, 2), (&gpu.root, 4, 1, 2), (&sensors, 0, 2, 6)] { g.attach(c, x, y, w, 1) }
        Performance { root: ui::scroll(&g), cpu, mem, disk, net, gpu, chips, chip: Default::default(), cores, bars: Default::default() }
    }
    pub fn update(&self, m: &Machine) {
        let set = |c: &Card, v: String, i: String, a, b| { c.value.set_text(&v); c.info.set_markup(&i); c.graph.push(a, b) };
        let up = m.uptime / 60;
        let up = if up >= 1440 { format!("{} d {} h", up / 1440, up / 60 % 24) } else { format!("{} h {} min", up / 60, up % 60) };
        let ghz = if m.mhz > 0. { format!("{:.2} GHz · ", m.mhz / 1000.).replace('.', ",") } else { String::new() };
        set(&self.cpu, format!("{:.0} %", m.cpu), format!("{ghz}średnie obciążenie {} · włączony od {up}", m.load), m.cpu, 0.);
        let gb = |b: u64| bytes(b as f64);
        let swap = if m.swap_total > 0 { format!("\nPlik wymiany: {} z {}", gb(m.swap_used), gb(m.swap_total)) } else { String::new() };
        set(&self.mem, format!("{:.0} %", m.mem()), format!("Zajęte: {} z {}\nBufor plików: {}{swap}", gb(m.mem_used), gb(m.mem_total), gb(m.cached)), m.mem(), 0.);
        let speed = |v: f64| bytes(v) + "/s";
        set(&self.disk, speed(m.read + m.write), ui::legend(&format!("odczyt {}", speed(m.read)), &format!("zapis {}", speed(m.write))).replace("   ", "\n"), m.read, m.write);
        set(&self.net, speed(m.down + m.up), ui::legend(&format!("odbiór {}", speed(m.down)), &format!("wysyłka {}", speed(m.up))).replace("   ", "\n"), m.down, m.up);
        set(&self.gpu, format!("{:.0} %", m.gpu), format!("Twoje programy{}", m.gpu_mhz.map(|f| format!(" · {f} MHz")).unwrap_or_default()), m.gpu, 0.);
        let mut s: Vec<String> = m.temps.iter().map(|(n, t)| format!("{n}  <span foreground='{}'><b>{t:.0} °C</b></span>", if *t >= 80. { "#f0967c" } else { "#ffbe5c" })).collect();
        if let Some(f) = m.fan { s.push(format!("Wentylator  <span foreground='#ffbe5c'><b>{f}</b></span> obr./min")) }
        let many = m.batteries.len() > 1;
        s.extend(m.batteries.iter().enumerate().map(|(i, (_, c, st, w))| format!("Bateria{}  <span foreground='#ffbe5c'><b>{c} %</b></span>  {st}{}", if many { format!(" {}", i + 1) } else { String::new() }, if *w > 0.05 { format!(", {} W", num(*w)) } else { String::new() })));
        if s.is_empty() { s.push("Brak czujników".into()) }
        let mut chip = self.chip.borrow_mut();
        if chip.len() != s.len() {
            self.chips.foreach(|w| self.chips.remove(w));
            *chip = s.iter().map(|_| { let l = ui::label("", "chip"); self.chips.add(&l); l }).collect();
            self.chips.show_all();
        }
        for (l, t) in chip.iter().zip(&s) { l.set_markup(t) }
        let mut bars = self.bars.borrow_mut();
        if bars.len() != m.cores.len() {
            self.cores.foreach(|w| self.cores.remove(w));
            *bars = (0..m.cores.len()).map(|_| { let (b, l, g) = (ui::column(3), ui::label("", "hint"), Graph::new(35, Some(100.), 5.)); g.area.set_vexpand(false); b.add(&l); b.add(&g.area); self.cores.add(&b); (l, g) }).collect();
            self.cores.set_min_children_per_line(m.cores.len().min(4) as u32);
            self.cores.set_max_children_per_line(m.cores.len().clamp(1, 8) as u32);
            self.cores.show_all();
        }
        for (i, ((l, g), v)) in bars.iter().zip(&m.cores).enumerate() { l.set_text(&format!("Rdzeń {}  {v:.0} %", i + 1)); g.push(*v, 0.) }
    }
}

const RANGES: [(&str, u64); 4] = [("Godzina", 3600), ("Dzień", 86400), ("Tydzień", 7 * 86400), ("30 dni", 30 * 86400)];
pub struct History { pub root: gtk::Box, points: RefCell<Vec<Point>>, range: Cell<usize>, at: Cell<Option<u64>>, area: gtk::DrawingArea, info: gtk::Label, loaded: Cell<u64> }
/// Highest value per column, so short peaks stay visible on long ranges.
fn columns(points: &[Point], from: u64, span: u64, n: usize, hold: u64) -> Vec<Option<(f64, f64)>> {
    let mut v = vec![None; n];
    for p in points.iter().filter(|p| p.time >= from) {
        let at = |t: u64| ((t - from) as f64 / span as f64 * n as f64) as usize;
        // a sample stands for the time until the next one
        for i in at(p.time)..=at(p.time + hold) { let Some(c) = v.get_mut(i) else { break }; let (a, b) = c.unwrap_or((0f64, 0f64)); *c = Some((a.max(p.cpu), b.max(p.mem))) }
    }
    v
}
fn when(t: u64) -> String { glib::DateTime::from_unix_local(t as i64).and_then(|d| d.format("%d.%m %H:%M")).map(|s| s.to_string()).unwrap_or_default() }
impl History {
    pub fn new(record: gtk::Widget) -> Rc<History> {
        let root = ui::column(10);
        let area = gtk::DrawingArea::builder().hexpand(true).vexpand(true).height_request(200).margin_start(12).margin_end(12).build();
        area.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        let info = ui::label("", "");
        let h = Rc::new(History { root: root.clone(), points: Default::default(), range: Cell::new(0), at: Cell::new(None), area: area.clone(), info: info.clone(), loaded: Cell::new(0) });
        let bar = ui::row(8);
        bar.style_context().add_class("bar");
        let w = Rc::downgrade(&h);
        bar.add(&ui::choice(&RANGES.map(|r| r.0), 0, move |i| if let Some(h) = w.upgrade() { h.range.set(i); h.at.set(None); h.reload() }));
        bar.pack_end(&record, false, false, 0);
        let key = ui::label("", "hint");
        key.set_markup(&(ui::legend("procesor", "pamięć") + "   Kliknij wykres, żeby zobaczyć, co wtedy działało."));
        key.set_margin_start(12);
        let b = ui::column(0);
        b.style_context().add_class("card");
        b.set_margin_start(12); b.set_margin_end(12); b.set_margin_bottom(12);
        info.set_height_request(130); info.set_yalign(0.);
        b.add(&info);
        for x in [bar.upcast_ref::<gtk::Widget>(), key.upcast_ref(), area.upcast_ref(), b.upcast_ref()] { root.add(x) }
        let w = Rc::downgrade(&h);
        area.connect_draw(move |a, c| { if let Some(h) = w.upgrade() { h.draw(a, c) } glib::Propagation::Stop });
        let w = Rc::downgrade(&h);
        area.connect_button_press_event(move |a, e| {
            if let Some(h) = w.upgrade() {
                let span = RANGES[h.range.get()].1;
                h.at.set(Some(h.loaded.get() - span + (e.position().0.max(0.) / a.allocated_width() as f64 * span as f64) as u64));
                h.show();
            }
            glib::Propagation::Stop
        });
        h
    }
    pub fn reload(&self) {
        self.loaded.set(history::now());
        self.points.replace(history::load(&history::dir(), history::now() - RANGES[self.range.get()].1));
        self.show();
    }
    fn show(&self) {
        let pts = self.points.borrow();
        let near = self.at.get().and_then(|t| pts.iter().min_by_key(|p| p.time.abs_diff(t)).filter(|p| p.time.abs_diff(t) < RANGES[self.range.get()].1 / 50)).or(if self.at.get().is_none() { pts.last() } else { None });
        self.info.set_text(&match near {
            Some(p) => format!("{} · procesor {} % · pamięć {} %\n\n{}", when(p.time), num(p.cpu), num(p.mem), p.top.iter().map(|(n, c)| format!("{:>6} %  {n}", num(*c))).collect::<Vec<_>>().join("\n")),
            None if pts.is_empty() => "Nic jeszcze nie zapisano. Historia zbiera się, gdy to okno jest otwarte albo gdy włączysz zapis w tle.".into(),
            None => "Z tej chwili nie ma zapisu.".into(),
        });
        self.area.queue_draw();
    }
    fn draw(&self, a: &gtk::DrawingArea, c: &cairo::Context) {
        const B: f64 = 6.;
        let (w, h) = (a.allocated_width() as f64, a.allocated_height() as f64);
        let span = RANGES[self.range.get()].1;
        let from = self.loaded.get().saturating_sub(span);
        c.set_antialias(cairo::Antialias::None);
        ui::colour(c, 0x0a0a20, 1.); let _ = c.paint();
        let rows = (h / B).floor();
        ui::unlit(c, (w / B) as usize, rows as usize, B, (w / B).floor() * B, h);
        let cols = columns(&self.points.borrow(), from, span, (w / B) as usize, history::EVERY);
        for (rgb, mem) in [(ui::AMBER, false), (ui::VIOLET, true)] {
            ui::colour(c, rgb, 1.);
            for (x, v) in cols.iter().enumerate() {
                let Some(v) = v.map(|v| if mem { v.1 } else { v.0 }) else { continue };
                let n = (v / 100. * rows).round().max(1.) as usize;
                // memory is a line over the processor bars
                for y in if mem { n - 1..n } else { 0..n } { c.rectangle(x as f64 * B, h - (y + 1) as f64 * B, B - 1., B - 1.) }
            }
            let _ = c.fill();
        }
        if let Some(t) = self.at.get() { ui::colour(c, ui::CORAL, 1.); c.rectangle(((t.saturating_sub(from)) as f64 / span as f64 * w / B).floor() * B, 0., 2., h); let _ = c.fill(); }
        let l = a.create_pango_layout(None);
        ui::colour(c, 0xbdb4d6, 1.);
        for i in 0..4 {
            l.set_text(&when(from + span * i / 4));
            c.move_to(w * i as f64 / 4. + 4., 4.);
            pangocairo::functions::show_layout(c, &l);
        }
    }
}


/// A sortable text table with a button that ends the selected rows' processes.
struct Table { view: gtk::TreeView, store: gtk::ListStore, ids: Rc<RefCell<Vec<(Id, String)>>> }
fn table(heads: &[&str], end: &gtk::Button) -> Table {
    let mut types = vec![glib::Type::STRING; heads.len()];
    types.push(glib::Type::U32); // index into ids
    let store = gtk::ListStore::new(&types);
    let view = gtk::TreeView::builder().model(&store).enable_search(false).build();
    for (i, h) in heads.iter().enumerate() {
        let c = gtk::TreeViewColumn::builder().title(*h).resizable(true).sort_column_id(i as i32).build();
        let t = gtk::CellRendererText::builder().ypad(5).xpad(6).build();
        gtk::prelude::CellLayoutExt::pack_start(&c, &t, true);
        gtk::prelude::CellLayoutExt::add_attribute(&c, &t, "text", i as i32);
        c.set_min_width(90);
        c.set_expand(heads.len() < 5 || i == 0);
        view.append_column(&c);
    }
    let ids: Rc<RefCell<Vec<(Id, String)>>> = Default::default();
    end.style_context().add_class("danger");
    end.set_sensitive(false);
    let chosen = { let (v, ids, n) = (view.clone(), ids.clone(), heads.len() as i32); move || { let (m, it) = v.selection().selected()?; ids.borrow().get(m.value(&it, n).get::<u32>().ok()? as usize).cloned().filter(|i| i.0 .0 > 0) } };
    let (e, c) = (end.clone(), chosen.clone());
    view.selection().connect_changed(move |_| e.set_sensitive(c().is_some()));
    let v = view.clone();
    end.connect_clicked(move |_| if let Some(i) = chosen() { procs::end(&v, vec![i], libc::SIGTERM) });
    Table { view, store, ids }
}
impl Table {
    fn fill(&self, rows: Vec<(Vec<String>, (Id, String))>) {
        self.store.clear();
        let n = rows.first().map_or(0, |r| r.0.len());
        for (i, (r, _)) in rows.iter().enumerate() {
            let it = self.store.append();
            for (c, t) in r.iter().enumerate() { self.store.set_value(&it, c as u32, &t.to_value()) }
            self.store.set_value(&it, n as u32, &(i as u32).to_value());
        }
        self.ids.replace(rows.into_iter().map(|r| r.1).collect());
    }
}

pub struct Connections { pub root: gtk::Box, t: Table, search: gtk::SearchEntry, listening: gtk::CheckButton, last: RefCell<Vec<act::Conn>>, users: std::collections::HashMap<u32, String> }
impl Connections {
    pub fn new() -> Rc<Connections> {
        let root = ui::column(0);
        let bar = ui::row(8);
        bar.style_context().add_class("bar");
        let search = gtk::SearchEntry::builder().placeholder_text("Szukaj: port, adres, program").width_chars(32).build();
        let listening = gtk::CheckButton::with_label("Tylko nasłuchujące");
        let end = gtk::Button::with_label("Zakończ proces");
        let t = table(&["Program", "PID", "Protokół", "Adres lokalny", "Adres zdalny", "Stan", "Użytkownik"], &end);
        bar.add(&search); bar.add(&listening); bar.pack_end(&end, false, false, 0);
        root.add(&bar);
        root.add(&ui::scroll(&t.view));
        let c = Rc::new(Connections { root, t, search: search.clone(), listening: listening.clone(), last: Default::default(), users: users() });
        let w = Rc::downgrade(&c);
        search.connect_search_changed(move |_| if let Some(c) = w.upgrade() { c.fill() });
        let w = Rc::downgrade(&c);
        listening.connect_toggled(move |_| if let Some(c) = w.upgrade() { c.fill() });
        c
    }
    pub fn update(&self) {
        let mut new = act::connections();
        new.sort_by(|a, b| (a.pid == 0, &a.name, &a.local, a.key).cmp(&(b.pid == 0, &b.name, &b.local, b.key)));
        if *self.last.borrow() != new { self.last.replace(new); self.fill() } // refilling drops the selection
    }
    fn fill(&self) {
        let f = self.search.text().trim().to_lowercase();
        let keep = |c: &&act::Conn| (!self.listening.is_active() || c.state == "nasłuchuje" || c.state == "otwarty") && [&c.name, &c.local, &c.remote].iter().any(|s| s.to_lowercase().contains(&f));
        let was = self.t.view.selection().selected().and_then(|(m, i)| m.value(&i, 7).get::<u32>().ok()).and_then(|i| self.t.ids.borrow().get(i as usize).cloned());
        let rows: Vec<_> = self.last.borrow().iter().filter(keep).map(|c| (vec![if c.pid == 0 { "(systemowy)".into() } else { c.name.clone() }, if c.pid == 0 { String::new() } else { c.pid.to_string() }, c.proto.into(), c.local.clone(), c.remote.clone(), c.state.into(), self.users.get(&c.uid).cloned().unwrap_or_default()], ((c.pid, c.start), c.name.clone()))).collect();
        let again = was.and_then(|w| rows.iter().position(|r| r.1 == w && w.0 .0 > 0));
        self.t.fill(rows);
        if let Some(it) = again.and_then(|i| self.t.store.iter_nth_child(None, i as i32)) { self.t.view.selection().select_iter(&it) }
    }
}

pub struct Files { pub root: gtk::Box, t: Table, note: gtk::Label, path: RefCell<Option<PathBuf>> }
impl Files {
    pub fn new() -> Rc<Files> {
        let root = ui::column(10);
        root.set_border_width(12);
        let drop = ui::row(10);
        drop.style_context().add_class("drop");
        let note = ui::label("Przeciągnij tu plik lub folder, żeby zobaczyć, który program go używa.", "");
        note.set_line_wrap(true);
        let end = gtk::Button::with_label("Zakończ proces");
        let t = table(&["Program", "PID", "Jak używa"], &end);
        let (file, folder, again) = (gtk::Button::with_label("Plik…"), gtk::Button::with_label("Folder…"), gtk::Button::with_label("Sprawdź ponownie"));
        drop.pack_start(&note, true, true, 0);
        for b in [&folder, &file] { drop.pack_end(b, false, false, 0) }
        root.add(&drop);
        root.add(&ui::scroll(&t.view));
        let bar = ui::row(8);
        bar.add(&ui::label("Programy systemu i innych użytkowników nie są widoczne.", "hint"));
        bar.pack_end(&end, false, false, 0); bar.pack_end(&again, false, false, 0);
        root.add(&bar);
        let f = Rc::new(Files { root: root.clone(), t, note, path: Default::default() });
        for (b, folder) in [(file, false), (folder, true)] {
            let w = Rc::downgrade(&f);
            b.connect_clicked(move |b| {
                let Some(f) = w.upgrade() else { return };
                let d = gtk::FileChooserNative::new(Some("Wybierz"), b.toplevel().and_then(|t| t.downcast::<gtk::Window>().ok()).as_ref(), if folder { gtk::FileChooserAction::SelectFolder } else { gtk::FileChooserAction::Open }, None, None);
                if d.run() == gtk::ResponseType::Accept { if let Some(p) = d.filename() { f.look(p) } }
                d.destroy();
            });
        }
        let w = Rc::downgrade(&f);
        again.connect_clicked(move |_| if let Some(f) = w.upgrade() { let p = f.path.borrow().clone(); if let Some(p) = p { f.look(p) } });
        root.drag_dest_set(gtk::DestDefaults::ALL, &[gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 0)], gdk::DragAction::COPY);
        let w = Rc::downgrade(&f);
        root.connect_drag_data_received(move |_, _, _, _, d, _, _| if let (Some(f), Some(p)) = (w.upgrade(), d.uris().first().and_then(|u| gio::File::for_uri(u).path())) { f.look(p) });
        f
    }
    pub fn look(&self, p: PathBuf) {
        let users = act::file_users(&p);
        self.note.set_text(&format!("{}\n{}", p.display(), match users.len() { 0 => "Żaden z Twoich programów go nie używa.".into(), n => format!("Używa go programów: {n}") }));
        self.t.fill(users.into_iter().map(|(i, n, how)| (vec![n.clone(), i.0.to_string(), how], (i, n))).collect());
        self.path.replace(Some(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn peaks_stay_and_gaps_are_empty() {
        let p = |time, cpu| Point { time, cpu, mem: 50., ..Default::default() };
        let c = columns(&[p(5, 99.), p(100, 10.), p(101, 90.), p(150, 20.), p(200, 1.)], 100, 100, 4, 0);
        assert_eq!(c, vec![Some((90., 50.)), None, Some((20., 50.)), None]);
    }
}
