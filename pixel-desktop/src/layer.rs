//! Transparent window with the icons, stacked just above xfdesktop.
use crate::{art, config::{self, Config, Positions}, files::{self, Op}, items::{self, IconCache, Item, Kind}, wallpaper::{self, Wallpaper}};
use gtk::{cairo, gdk, gio, glib::{self, Propagation}, pango, prelude::*};
use std::{cell::RefCell, collections::{BTreeSet, HashSet}, path::PathBuf, rc::Rc, time::Duration};

const MX: i32 = 8;
const MY: i32 = 16;
type Rect = (i32, i32, i32, i32);
const DARK: [f64; 3] = [0.03, 0.04, 0.10];
const LIGHT: [f64; 3] = [0.96, 0.92, 0.87];
const AMBER: [f64; 3] = [1.0, 0.75, 0.36];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Grid { cw: i32, ch: i32, cols: i32, rows: i32, icon: i32 }
impl Grid {
    fn new(cfg: &Config, w: i32, h: i32) -> Self {
        let icon = art::N * cfg.scale;
        let (cw, ch) = ((cfg.font_px * 148 / 14).max(icon + 32), icon + 34 + cfg.font_px);
        Grid { cw, ch, cols: ((w - 2 * MX) / cw).max(1), rows: ((h - MY) / ch).max(1), icon }
    }
    fn pos(&self, c: (i32, i32)) -> (i32, i32) { (MX + c.0 * self.cw, MY + c.1 * self.ch) }
    fn nearest(&self, x: i32, y: i32) -> (i32, i32) {
        let r = |v: i32, s: i32, n: i32| (v as f64 / s as f64).round().clamp(0., (n - 1) as f64) as i32;
        (r(x - MX, self.cw, self.cols), r(y - MY, self.ch, self.rows))
    }
    fn arrange(&self, items: &mut [Item], saved: &Positions) {
        let mut used = HashSet::new();
        let mut rest = vec![];
        for (i, it) in items.iter_mut().enumerate() {
            match saved.get(&it.key) {
                Some(&c) if (0..self.cols).contains(&c.0) && (0..self.rows).contains(&c.1) && used.insert(c) => it.cell = c,
                _ => rest.push(i),
            }
        }
        let mut free = (0..self.cols).flat_map(|c| (0..self.rows).map(move |r| (c, r))).filter(|c| !used.contains(c));
        for i in rest { items[i].cell = free.next().unwrap_or((0, 0)) }
        for it in items { (it.x, it.y) = self.pos(it.cell) }
    }
}

struct Folder { items: Vec<Item>, sel: Option<usize>, page: usize, cols: i32, rows: i32, rect: Rect }
impl Folder {
    fn new(items: Vec<Item>, g: &Grid, w: i32, h: i32) -> Self {
        let n = items.len() as i32;
        let cols = ((w - 120) / g.cw).clamp(1, 8).min(n.max(1));
        let rows = ((h - 150) / g.ch).clamp(1, 5).min((n + cols - 1) / cols).max(1);
        let (pw, ph) = (cols * g.cw + 32, rows * g.ch + 88);
        let mut f = Folder { items, sel: None, page: 0, cols, rows, rect: ((w - pw) / 2 / 4 * 4, (h - ph) / 2 / 4 * 4, pw, ph) };
        for (i, it) in f.items.iter_mut().enumerate() {
            let k = i as i32 % (cols * rows);
            (it.x, it.y) = (f.rect.0 + 16 + k % cols * g.cw, f.rect.1 + 48 + k / cols * g.ch);
        }
        f
    }
    fn per_page(&self) -> usize { (self.cols * self.rows) as usize }
    fn pages(&self) -> usize { self.items.len().div_ceil(self.per_page()).max(1) }
    fn range(&self) -> std::ops::Range<usize> { let s = self.page * self.per_page(); s..(s + self.per_page()).min(self.items.len()) }
    fn turn(&mut self, d: i32) { self.page = (self.page as i32 + d).clamp(0, self.pages() as i32 - 1) as usize; self.sel = None }
}

struct Drag { i: usize, start: (i32, i32), moved: bool }
/// Rubber band; `keep` is what was selected before it started (with Ctrl).
struct Band { from: (i32, i32), to: (i32, i32), keep: BTreeSet<usize> }
impl Band {
    fn rect(&self) -> Rect {
        let ((a, b), (c, d)) = (self.from, self.to);
        (a.min(c), b.min(d), (a - c).abs(), (b - d).abs())
    }
}
/// What the window has to do after an input event.
#[derive(Default)]
struct Todo { redraw: Vec<Rect>, all: bool, launch: Option<(Kind, String)>, menu: bool, native: Option<&'static str>, save: bool }

pub struct State {
    cfg: Config,
    w: i32,
    h: i32,
    grid: Grid,
    items: Vec<Item>,
    cache: IconCache,
    sel: BTreeSet<usize>,
    drag: Option<Drag>,
    band: Option<Band>,
    folder: Option<Folder>,
    /// Icon under files dragged from another program.
    target: Option<usize>,
}

fn hit(items: &[Item], g: &Grid, x: i32, y: i32) -> Option<usize> {
    items.iter().position(|i| (0..g.cw).contains(&(x - i.x)) && (0..g.ch).contains(&(y - i.y)))
}

impl State {
    pub fn new(cfg: Config, w: i32, h: i32) -> Self {
        let grid = Grid::new(&cfg, w, h);
        State { cfg, w, h, grid, items: vec![], cache: IconCache::default(), sel: BTreeSet::new(), drag: None, band: None, folder: None, target: None }
    }
    pub fn reload(&mut self) {
        self.grid = Grid::new(&self.cfg, self.w, self.h);
        self.items = items::desktop(&self.cfg, &mut self.cache);
        self.grid.arrange(&mut self.items, &config::load_positions());
        self.sel.clear();
        (self.drag, self.band, self.folder, self.target) = (None, None, None, None);
    }
    pub fn open_system(&mut self) {
        let apps = items::system_apps(&mut self.cache);
        self.folder = Some(Folder::new(apps, &self.grid, self.w, self.h));
    }
    fn cell_rect(&self, it: &Item) -> Rect { (it.x - 4, it.y - 4, self.grid.cw + 8, self.grid.ch + 8) }
    fn positions(&self) -> Positions {
        let mut p = config::load_positions(); // keep places of currently hidden icons
        p.extend(self.items.iter().map(|i| (i.key.clone(), i.cell)));
        p
    }

    fn press(&mut self, x: i32, y: i32, button: u32, double: bool, ctrl: bool) -> Todo {
        let mut t = Todo::default();
        if let Some(f) = &mut self.folder {
            let r = f.rect;
            t.all = true;
            if x < r.0 || y < r.1 || x >= r.0 + r.2 || y >= r.1 + r.3 { self.folder = None; return t }
            if y >= r.1 + r.3 - 40 { if !double { f.turn(if x < r.0 + r.2 / 2 { -1 } else { 1 }) } return t }
            let range = f.range();
            f.sel = hit(&f.items[range.clone()], &self.grid, x, y).map(|i| i + range.start);
            if let (Some(i), true, 1) = (f.sel, double, button) {
                t.launch = Some((f.items[i].kind.clone(), f.items[i].name.clone()));
                self.folder = None;
            }
            return t;
        }
        let it = hit(&self.items, &self.grid, x, y);
        if double {
            (self.drag, self.band) = (None, None);
            match it.filter(|_| button == 1).map(|i| &self.items[i]) {
                Some(i) if matches!(i.kind, Kind::System) => { self.open_system(); t.all = true }
                Some(i) => t.launch = Some((i.kind.clone(), i.name.clone())),
                None => {}
            }
            return t;
        }
        let before = self.sel.clone();
        match it {
            Some(i) if ctrl && button == 1 => { if !self.sel.remove(&i) { self.sel.insert(i); } }
            Some(i) if !self.sel.contains(&i) => self.sel = [i].into(),
            None if !ctrl => self.sel.clear(),
            _ => {} // a press on a selected icon keeps the group, so that it can be dragged
        }
        t.redraw = self.changed(&before);
        match (button, it) {
            (1, Some(i)) if self.sel.contains(&i) => self.drag = Some(Drag { i, start: (x, y), moved: false }),
            (1, None) => self.band = Some(Band { from: (x, y), to: (x, y), keep: self.sel.clone() }),
            (3, Some(_)) => t.menu = true,
            (3, None) => t.native = Some("xfdesktop --menu"),
            (2, None) => t.native = Some("xfdesktop --windowlist"),
            _ => {}
        }
        t
    }
    /// Areas of icons whose selection differs from `before`.
    fn changed(&self, before: &BTreeSet<usize>) -> Vec<Rect> { self.sel.symmetric_difference(before).map(|&i| self.cell_rect(&self.items[i])).collect() }

    fn motion(&mut self, x: i32, y: i32) -> Todo {
        let mut t = Todo::default();
        if let Some(b) = &mut self.band {
            let old = b.rect();
            b.to = (x, y);
            let (r, before) = (b.rect(), self.sel.clone());
            // the icon or its name has to be touched, not just the empty edge of its cell
            let inside = self.items.iter().enumerate().filter(|(_, i)| {
                i.x + 20 < r.0 + r.2 && r.0 < i.x + self.grid.cw - 20 && i.y + 4 < r.1 + r.3 && r.1 < i.y + self.grid.ch - 10
            }).map(|(n, _)| n);
            self.sel = b.keep.iter().copied().chain(inside).collect();
            t.redraw = self.changed(&before);
            t.redraw.extend([old, r].map(|r| (r.0 - 4, r.1 - 4, r.2 + 8, r.3 + 8)));
            return t;
        }
        let Some(d) = &mut self.drag else { return t };
        let (dx, dy) = (x - d.start.0, y - d.start.1);
        if !d.moved && dx.abs() + dy.abs() < 6 { return t }
        d.moved = true;
        for &i in &self.sel {
            t.redraw.push(self.cell_rect(&self.items[i]));
            let home = self.grid.pos(self.items[i].cell);
            (self.items[i].x, self.items[i].y) = (home.0 + dx, home.1 + dy);
            t.redraw.push(self.cell_rect(&self.items[i]));
        }
        t
    }
    fn release(&mut self, ctrl: bool) -> Todo {
        let mut t = Todo::default();
        if let Some(b) = self.band.take() {
            let r = b.rect();
            t.redraw.push((r.0 - 4, r.1 - 4, r.2 + 8, r.3 + 8));
            return t;
        }
        let Some(d) = self.drag.take() else { return t };
        if !d.moved {
            // a plain click on one icon of a group selects just that icon
            if !ctrl { let before = std::mem::replace(&mut self.sel, [d.i].into()); t.redraw = self.changed(&before) }
            return t;
        }
        // Move the whole group by the same number of cells, kept inside the grid.
        let (from, to) = (self.items[d.i].cell, self.grid.nearest(self.items[d.i].x, self.items[d.i].y));
        let group: Vec<_> = self.sel.iter().map(|&i| self.items[i].cell).collect();
        let fit = |v: i32, cells: &[i32], n: i32| v.clamp(-cells.iter().min().unwrap(), n - 1 - cells.iter().max().unwrap());
        let dx = fit(to.0 - from.0, &group.iter().map(|c| c.0).collect::<Vec<_>>(), self.grid.cols);
        let dy = fit(to.1 - from.1, &group.iter().map(|c| c.1).collect::<Vec<_>>(), self.grid.rows);
        let dest: HashSet<_> = group.iter().map(|c| (c.0 + dx, c.1 + dy)).collect();
        // Icons that were in the way take the cells the group has left.
        let mut vacated = group.into_iter().filter(|c| !dest.contains(c));
        for i in 0..self.items.len() {
            let c = self.items[i].cell;
            let new = if self.sel.contains(&i) { (c.0 + dx, c.1 + dy) } else if dest.contains(&c) { vacated.next().unwrap_or(c) } else { continue };
            t.redraw.push(self.cell_rect(&self.items[i]));
            self.items[i].cell = new;
            (self.items[i].x, self.items[i].y) = self.grid.pos(new);
            t.redraw.push(self.cell_rect(&self.items[i]));
        }
        t.save = true;
        t
    }

    /// Highlights a folder or the trash below dragged files.
    fn drag_over(&mut self, at: Option<(i32, i32)>) -> Todo {
        let mut t = Todo { all: at.is_some() && self.folder.take().is_some(), ..Todo::default() };
        let new = at.and_then(|(x, y)| hit(&self.items, &self.grid, x, y)).filter(|&i| drop_dir(&self.items[i].kind).is_some() || self.items[i].key == "@trash");
        if new != self.target { t.redraw = self.target.into_iter().chain(new).map(|i| self.cell_rect(&self.items[i])).collect() }
        self.target = new;
        t
    }
    /// Free cells closest to the drop point for the named files.
    fn reserve(&self, names: &[String], x: i32, y: i32) -> Positions {
        let (cx, cy) = self.grid.nearest(x - self.grid.cw / 2, y - self.grid.ch / 2);
        let mut free: Vec<_> = (0..self.grid.cols).flat_map(|c| (0..self.grid.rows).map(move |r| (c, r)))
            .filter(|c| self.items.iter().all(|i| i.cell != *c)).collect();
        free.sort_by_key(|&(c, r)| ((c - cx).pow(2) + (r - cy).pow(2), c, r));
        let mut p = self.positions();
        p.extend(names.iter().cloned().zip(free));
        p
    }

    pub fn paint(&mut self, c: &cairo::Context) -> Result<(), cairo::Error> {
        c.set_operator(cairo::Operator::Source);
        c.set_source_rgba(0., 0., 0., 0.);
        c.paint()?;
        c.set_operator(cairo::Operator::Over);
        let clip = c.clip_extents()?;
        let dragged = if self.drag.is_some() { self.sel.clone() } else { BTreeSet::new() };
        for i in (0..self.items.len()).filter(|i| !dragged.contains(i)).chain(dragged.iter().copied()) {
            paint_item(c, &mut self.items[i], self.sel.contains(&i) || self.target == Some(i), &self.grid, &self.cfg, clip)?;
        }
        if let Some(b) = &self.band {
            let r = b.rect();
            let (x, y, w, h) = (r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64);
            c.set_source_rgba(AMBER[0], AMBER[1], AMBER[2], 0.18);
            c.rectangle(x, y, w, h);
            c.fill()?;
            c.set_source_rgb(AMBER[0], AMBER[1], AMBER[2]);
            for (x, y, w, h) in [(x, y, w, 2.), (x, y + h - 2., w, 2.), (x, y, 2., h), (x + w - 2., y, 2., h)] { c.rectangle(x, y, w, h) }
            c.fill()?;
        }
        let Some(f) = &mut self.folder else { return Ok(()) };
        let (x, y, w, h) = (f.rect.0 as f64, f.rect.1 as f64, f.rect.2 as f64, f.rect.3 as f64);
        // stepped "pixel" corners
        for (inset, rgb, a) in [(0., [0.74, 0.58, 0.82], 1.), (4., [0.09, 0.07, 0.20], 0.96)] {
            c.set_source_rgba(rgb[0], rgb[1], rgb[2], a);
            c.set_operator(cairo::Operator::Source);
            c.rectangle(x + inset + 4., y + inset, w - 2. * inset - 8., h - 2. * inset);
            c.rectangle(x + inset, y + inset + 4., w - 2. * inset, h - 2. * inset - 8.);
            c.fill()?;
        }
        c.set_operator(cairo::Operator::Over);
        let title = f.sel.map_or("System", |i| f.items[i].name.as_str());
        text(c, title, x + 16., y + 14., f.rect.2 - 32, self.cfg.font_px + 4, AMBER)?;
        if f.pages() > 1 {
            let s = format!("{}  {} / {}  {}", if f.page > 0 { "<" } else { " " }, f.page + 1, f.pages(), if f.page + 1 < f.pages() { ">" } else { " " });
            text(c, &s, x + 16., y + h - 32., f.rect.2 - 32, self.cfg.font_px, LIGHT)?;
        }
        for i in f.range() { paint_item(c, &mut f.items[i], f.sel == Some(i), &self.grid, &self.cfg, clip)? }
        Ok(())
    }
}

fn drop_dir(k: &Kind) -> Option<PathBuf> { match k { Kind::File(p) if p.is_dir() => Some(p.clone()), _ => None } }

fn layout(c: &cairo::Context, s: &str, width: i32, px: i32) -> pango::Layout {
    let l = pangocairo::functions::create_layout(c);
    if let Ok(mut o) = cairo::FontOptions::new() {
        o.set_antialias(cairo::Antialias::None);
        pangocairo::functions::context_set_font_options(&l.context(), Some(&o));
    }
    l.set_font_description(Some(&pango::FontDescription::from_string(&format!("Terminus, Hack Nerd Font, monospace Bold {px}px"))));
    l.set_width(width * pango::SCALE);
    l.set_alignment(pango::Alignment::Center);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l.set_text(s);
    l
}
fn text(c: &cairo::Context, s: &str, x: f64, y: f64, w: i32, px: i32, rgb: [f64; 3]) -> Result<(), cairo::Error> {
    c.set_source_rgb(rgb[0], rgb[1], rgb[2]);
    c.move_to(x, y);
    pangocairo::functions::show_layout(c, &layout(c, s, w, px));
    c.status()
}

fn paint_item(c: &cairo::Context, it: &mut Item, on: bool, g: &Grid, cfg: &Config, clip: (f64, f64, f64, f64)) -> Result<(), cairo::Error> {
    let (x, y) = (it.x as f64, it.y as f64);
    if x > clip.2 || y > clip.3 || x + (g.cw as f64) < clip.0 || y + (g.ch as f64) < clip.1 { return Ok(()) }
    c.save()?;
    c.translate(x, y);
    let (ix, size) = (((g.cw - g.icon) / 2) as f64, g.icon as f64);
    if on {
        c.set_source_rgb(AMBER[0], AMBER[1], AMBER[2]);
        for (x0, sx) in [(ix - 8., 1.), (ix + size + 8., -1.)] {
            for (y0, sy) in [(0., 1.), (size + 12., -1.)] {
                c.rectangle(x0, y0, sx * 12., sy * 4.);
                c.rectangle(x0, y0, sx * 4., sy * 12.);
            }
        }
        c.fill()?;
    }
    c.save()?;
    c.translate(ix, 4.);
    c.scale(cfg.scale as f64, cfg.scale as f64);
    c.set_source_surface(&it.surf, 0., 0.)?;
    c.source().set_filter(cairo::Filter::Nearest);
    c.paint()?;
    c.restore()?;
    let l = it.label.get_or_insert_with(|| layout(c, &it.name, g.cw - 8, cfg.font_px));
    for (d, rgb) in [(2., DARK), (1., DARK), (0., if on { AMBER } else { LIGHT })] {
        c.set_source_rgb(rgb[0], rgb[1], rgb[2]);
        c.move_to(4. + d, size + 16. + d);
        pangocairo::functions::show_layout(c, l);
    }
    c.restore()
}

type Shared = Rc<RefCell<State>>;

fn place(win: &gtk::Window, st: &Shared) {
    let Some(m) = gdk::Display::default().and_then(|d| d.primary_monitor().or_else(|| d.monitor(0))) else { return };
    let (g, a) = (m.geometry(), m.workarea());
    let mut s = st.borrow_mut();
    (s.w, s.h) = (g.width(), a.y() + a.height() - g.y()); // keep icons clear of a bottom panel
    win.set_default_size(g.width(), g.height());
    win.move_(g.x(), g.y());
    win.resize(g.width(), g.height());
}

fn popup(win: &gtk::Window, chosen: Vec<(Kind, String)>) {
    let m = gtk::Menu::new();
    m.set_attach_widget(Some(win));
    let add = |label: &str, n: usize, f: Box<dyn Fn()>| {
        let i = gtk::MenuItem::with_label(&if n > 1 { format!("{label} ({n})") } else { label.to_string() });
        i.connect_activate(move |_| f());
        m.append(&i);
    };
    let desk = items::desktop_dir();
    let files: Vec<PathBuf> = chosen.iter().filter_map(|(k, _)| match k { Kind::File(p) if p.starts_with(&desk) => Some(p.clone()), _ => None }).collect();
    let open: Vec<_> = chosen.into_iter().filter(|(k, _)| !matches!(k, Kind::System)).collect();
    if !open.is_empty() { add("Otwórz", open.len(), Box::new(move || for (k, n) in &open { items::launch(k, n) })) }
    if !files.is_empty() {
        let shortcuts = files.iter().all(|p| p.extension().is_some_and(|e| e == "desktop"));
        let label = match (shortcuts, files.len()) { (true, 1) => "Usuń skrót (do kosza)", (true, _) => "Usuń skróty (do kosza)", _ => "Przenieś do kosza" };
        let uris: Vec<String> = files.iter().map(|p| gio::File::for_path(p).uri().into()).collect();
        add(label, files.len(), Box::new(move || files::trash(uris.clone())));
        add("Pokaż w folderze", 1, Box::new(|| items::launch(&Kind::File(items::desktop_dir()), "Pulpit")));
    }
    add("Ustawienia pulpitu", 1, Box::new(open_settings));
    m.show_all();
    m.popup_at_pointer(None);
}
fn open_settings() {
    if let Ok(e) = std::env::current_exe() { let _ = glib::spawn_command_line_async(format!("{} settings", glib::shell_quote(e).to_string_lossy())); }
}

fn apply(win: &gtk::Window, st: &Shared, t: Todo) {
    if t.all { win.queue_draw() }
    for r in t.redraw { win.queue_draw_area(r.0, r.1, r.2, r.3) }
    if t.save { config::save_positions(&st.borrow().positions()) }
    if let Some((k, n)) = t.launch { items::launch(&k, &n) }
    if t.menu { let v = { let s = st.borrow(); s.sel.iter().map(|&i| (s.items[i].kind.clone(), s.items[i].name.clone())).collect() }; popup(win, v) }
    if let Some(cmd) = t.native {
        if let Some(d) = gdk::Display::default() { if let Some(s) = d.default_seat() { s.ungrab() } d.flush() }
        let _ = glib::spawn_command_line_async(cmd);
    }
}

/// Accepts files dragged from file managers and browsers.
fn accept_drops(win: &gtk::Window, st: &Shared) {
    use gdk::{DragAction as A, ModifierType as M};
    let targets = [gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 0)];
    win.drag_dest_set(gtk::DestDefaults::empty(), &targets, A::COPY | A::MOVE);
    // Ctrl copies, Shift moves; otherwise move within a disk and copy between disks, as Thunar does
    let choose = |w: &gtk::Window, ctx: &gdk::DragContext| {
        let keys = w.window().zip(w.display().default_seat().and_then(|s| s.pointer())).map_or(M::empty(), |(g, p)| g.device_position(&p).3);
        if !ctx.actions().contains(A::MOVE) || keys.contains(M::CONTROL_MASK) { Op::Copy }
        else if keys.contains(M::SHIFT_MASK) || !ctx.actions().contains(A::COPY) { Op::Move } else { Op::Auto }
    };
    let s = st.clone();
    win.connect_drag_motion(move |w, ctx, x, y, time| {
        let ok = ctx.list_targets().iter().any(|t| t.name() == "text/uri-list");
        let t = s.borrow_mut().drag_over(ok.then_some((x, y)));
        apply(w, &s, t);
        let act = match choose(w, ctx) { _ if !ok => A::empty(), Op::Copy => A::COPY, Op::Move => A::MOVE, Op::Auto => ctx.suggested_action() };
        ctx.drag_status(act, time);
        ok
    });
    let s = st.clone();
    win.connect_drag_leave(move |w, _, _| { let t = s.borrow_mut().drag_over(None); apply(w, &s, t) });
    win.connect_drag_drop(|w, ctx, _, _, time| {
        let Some(t) = ctx.list_targets().into_iter().find(|t| t.name() == "text/uri-list") else { return false };
        w.drag_get_data(ctx, &t, time);
        true
    });
    let s = st.clone();
    win.connect_drag_data_received(move |w, ctx, x, y, data, _, time| {
        let uris: Vec<String> = data.uris().iter().map(|u| u.to_string()).collect();
        let (dir, bin) = {
            let mut s = s.borrow_mut();
            s.drag_over(Some((x, y)));
            let on = s.target.take().map(|i| &s.items[i]);
            (on.and_then(|i| drop_dir(&i.kind)), on.is_some_and(|i| i.key == "@trash"))
        };
        w.queue_draw();
        // We do the moving ourselves, so the source must never delete anything.
        ctx.drag_finish(!uris.is_empty(), false, time);
        if bin { return files::trash(uris) }
        let desk = items::desktop_dir();
        let (jobs, refused) = files::plan(&uris, dir.as_deref().unwrap_or(&desk), choose(w, ctx));
        if !refused.is_empty() { items::notify("Pixel Desktop", "Na pulpit można upuszczać pliki. Adresy stron nie są obsługiwane.") }
        if dir.is_none() && !jobs.is_empty() {
            let names: Vec<_> = jobs.iter().map(|j| j.to.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            config::save_positions(&s.borrow().reserve(&names, x, y));
        }
        files::start(jobs);
    });
}

pub fn activate(app: &gtk::Application) {
    if !app.windows().is_empty() { return }
    let mut cfg = config::load();
    if let Some(old) = wallpaper::hide_xfce_icons() { cfg.xfce_icon_style = old; config::save(&cfg) }

    let win = gtk::Window::new(gtk::WindowType::Toplevel);
    win.set_title("pixel-desktop");
    win.set_type_hint(gdk::WindowTypeHint::Desktop);
    win.set_decorated(false);
    win.set_accept_focus(false);
    win.set_skip_taskbar_hint(true);
    win.set_skip_pager_hint(true);
    win.stick();
    win.set_app_paintable(true);
    if let Some(s) = GtkWindowExt::screen(&win) {
        match s.rgba_visual() { Some(v) => win.set_visual(Some(&v)), None => eprintln!("no compositor: transparency unavailable") }
    }
    let st: Shared = Rc::new(RefCell::new(State::new(cfg.clone(), 0, 0)));
    place(&win, &st);
    st.borrow_mut().reload();

    use gdk::EventMask as E;
    win.add_events(E::BUTTON_PRESS_MASK | E::BUTTON_RELEASE_MASK | E::BUTTON1_MOTION_MASK | E::SCROLL_MASK);
    let s = st.clone();
    win.connect_draw(move |_, c| { if let Err(e) = s.borrow_mut().paint(c) { eprintln!("paint: {e}") } Propagation::Stop });
    let s = st.clone();
    win.connect_button_press_event(move |w, e| {
        let (x, y) = e.position();
        let double = match e.event_type() { gdk::EventType::ButtonPress => false, gdk::EventType::DoubleButtonPress => true, _ => return Propagation::Stop };
        let t = s.borrow_mut().press(x as i32, y as i32, e.button(), double, e.state().contains(gdk::ModifierType::CONTROL_MASK));
        apply(w, &s, t);
        Propagation::Stop
    });
    let s = st.clone();
    win.connect_motion_notify_event(move |w, e| {
        let (x, y) = e.position();
        let t = s.borrow_mut().motion(x as i32, y as i32);
        apply(w, &s, t);
        Propagation::Stop
    });
    let s = st.clone();
    win.connect_button_release_event(move |w, e| { let t = s.borrow_mut().release(e.state().contains(gdk::ModifierType::CONTROL_MASK)); apply(w, &s, t); Propagation::Stop });
    let s = st.clone();
    win.connect_scroll_event(move |w, e| {
        if let Some(f) = &mut s.borrow_mut().folder {
            f.turn(match e.direction() { gdk::ScrollDirection::Up => -1, gdk::ScrollDirection::Down => 1, _ => 0 });
            w.queue_draw();
        }
        Propagation::Stop
    });

    accept_drops(&win, &st);

    let paper = Rc::new(RefCell::new(Wallpaper::new().map_err(|e| eprintln!("wallpaper: {e}")).ok()));
    let tick = { let (p, s) = (paper.clone(), st.clone()); move || if let Some(p) = p.borrow_mut().as_mut() { let c = s.borrow().cfg.clone(); p.tick(&c) } };
    glib::timeout_add_local(Duration::from_secs(3), { let t = tick.clone(); move || { t(); glib::ControlFlow::Continue } });

    // coalesced reload after changes on the desktop, in settings or in the monitor layout
    let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
    let reload = {
        let (win, st, tick) = (win.clone(), st.clone(), tick.clone());
        move || {
            if pending.borrow().is_some() { return }
            let (w, s, t, p) = (win.clone(), st.clone(), tick.clone(), pending.clone());
            *pending.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(200), move || {
                *p.borrow_mut() = None;
                s.borrow_mut().cfg = config::load();
                place(&w, &s);
                s.borrow_mut().reload();
                w.queue_draw();
                t();
            }));
        }
    };
    let _ = std::fs::create_dir_all(config::dir());
    for (dir, only) in [(items::desktop_dir(), None), (config::dir(), Some("config.json")), (config::dir(), Some("reset"))] {
        if let Ok(m) = gio::File::for_path(&dir).monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            let r = reload.clone();
            m.connect_changed(move |_, a, b, _| {
                let is = |f: &gio::File| only.is_none_or(|n| f.basename().is_some_and(|p| p.as_os_str() == n));
                if is(a) || b.is_some_and(is) { r() }
            });
            std::mem::forget(m); // lives as long as the process
        }
    }
    if let Some(s) = GtkWindowExt::screen(&win) { let r = reload.clone(); s.connect_monitors_changed(move |_| r()); }

    let quit = gio::SimpleAction::new("quit", None);
    let stop = { let (a, p, s) = (app.clone(), paper, st); move || {
        if let Some(p) = p.borrow_mut().as_mut() { p.stop() }
        wallpaper::set_xfce_icons(s.borrow().cfg.xfce_icon_style);
        a.quit();
    } };
    quit.connect_activate({ let s = stop.clone(); move |_, _| s() });
    app.add_action(&quit);
    for sig in [libc::SIGTERM, libc::SIGINT] { let s = stop.clone(); glib::unix_signal_add_local(sig, move || { s(); glib::ControlFlow::Break }); }
    app.add_window(&win);
    win.show_all();
    tick();
}

/// Off-screen preview over the bundled still: desktop, or the open System folder.
pub fn render(out: &str, folder: bool, band: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut f = std::fs::File::open(config::asset("night-lake.png"))?;
    let bg = cairo::ImageSurface::create_from_png(&mut f)?;
    let mut st = State::new(config::load(), bg.width(), bg.height() - 36);
    st.reload();
    if folder { st.open_system() }
    if band { let y = MY + st.grid.ch * 3 - 30; st.press(260, 6, 1, false, false); st.motion(60, y); }
    let top = cairo::ImageSurface::create(cairo::Format::ARgb32, bg.width(), bg.height())?;
    st.paint(&cairo::Context::new(&top)?)?;
    let c = cairo::Context::new(&bg)?;
    c.set_source_surface(&top, 0., 0.)?;
    c.paint()?;
    drop(c);
    bg.write_to_png(&mut std::fs::File::create(out)?)?;
    Ok(())
}

/// Time to draw everything, to redraw one dragged icon, and to open the System folder.
pub fn bench() -> Result<(), Box<dyn std::error::Error>> {
    let mut st = State::new(Config::default(), 1920, 1044);
    let t = std::time::Instant::now();
    st.reload();
    println!("load_icons_ms {:.2}", t.elapsed().as_secs_f64() * 1e3);
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, 1920, 1080)?;
    let c = cairo::Context::new(&s)?;
    st.paint(&c)?;
    let t = std::time::Instant::now();
    for _ in 0..200 { st.paint(&c)? }
    println!("full_paint_ms {:.3}", t.elapsed().as_secs_f64() * 1e3 / 200.);
    let t = std::time::Instant::now();
    for i in 0..1000 {
        st.items[0].x = MX + i % 600;
        let r = st.cell_rect(&st.items[0]);
        c.save()?;
        c.rectangle(r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64);
        c.clip();
        st.paint(&c)?;
        c.restore()?;
    }
    println!("drag_step_ms {:.4}", t.elapsed().as_secs_f64() * 1e3 / 1000.);
    let t = std::time::Instant::now();
    st.open_system();
    println!("open_system_ms {:.1}", t.elapsed().as_secs_f64() * 1e3);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state(keys: &[&str]) -> State {
        let mut s = State::new(Config::default(), 1920, 1044);
        s.items = keys.iter().map(|k| Item::new(k, k, art::draw(&art::HOME), Kind::Uri("x:".into()))).collect();
        s.grid.clone().arrange(&mut s.items, &Positions::new());
        s
    }
    #[test]
    fn arrange_uses_saved_cells_and_never_overlaps() {
        let mut s = state(&["a", "b", "c", "d"]);
        let saved = Positions::from([("b".into(), (3, 2)), ("c".into(), (3, 2)), ("d".into(), (99, 0))]);
        s.grid.clone().arrange(&mut s.items, &saved);
        let cells: HashSet<_> = s.items.iter().map(|i| i.cell).collect();
        assert_eq!(cells.len(), 4);
        assert_eq!(s.items[1].cell, (3, 2));
    }
    #[test]
    fn click_does_not_move_but_drag_snaps_and_swaps() {
        let mut s = state(&["a", "b"]);
        let (w, h) = (s.grid.cw, s.grid.ch);
        s.press(MX + 50, MY + 50, 1, false, false);
        s.motion(MX + 52, MY + 51);
        assert!(!s.release(false).save && s.items[0].cell == (0, 0) && s.sel == [0].into());
        s.press(MX + 50, MY + 50, 1, false, false);
        s.motion(MX + 50 + 2 * w + 20, MY + 50 + h - 10);
        assert!(s.items[0].x == MX + 2 * w + 20, "follows the pointer exactly");
        assert!(s.release(false).save);
        assert_eq!(s.items[0].cell, (2, 1));
        s.press(MX + 2 * w + 50, MY + h + 50, 1, false, false);
        s.motion(MX + 50, MY + h + 50);
        s.release(false);
        assert_eq!((s.items[0].cell, s.items[1].cell), ((0, 1), (2, 1)));
    }
    #[test]
    fn band_and_ctrl_select_several() {
        let mut s = state(&["a", "b", "c"]); // one column
        s.press(600, 5, 1, false, false);
        s.motion(60, MY + s.grid.ch + 40);
        assert_eq!(s.sel, [0, 1].into());
        s.motion(60, 40); // shrinking the band deselects again
        assert_eq!(s.sel, [0].into());
        s.release(false);
        assert!(s.band.is_none());
        let at = |s: &State, i: usize| (s.items[i].x + 50, s.items[i].y + 50);
        let (x, y) = at(&s, 2);
        s.press(x, y, 1, false, true);
        s.release(true);
        assert_eq!(s.sel, [0, 2].into());
        assert!(s.press(x, y, 3, false, false).menu && s.sel.len() == 2, "menu works on the group");
        s.press(x, y, 1, false, true);
        s.release(true);
        assert_eq!(s.sel, [0].into());
        s.press(900, 900, 1, false, false);
        s.release(false);
        assert!(s.sel.is_empty());
    }
    #[test]
    fn group_moves_together_and_never_overlaps() {
        let mut s = state(&["a", "b", "c", "d"]);
        let (x, y) = (s.items[1].x + 50, s.items[1].y + 50);
        s.sel = [0, 1].into();
        s.press(x, y, 1, false, false);
        s.motion(x, y + s.grid.ch); // down by one: "c" is in the way
        assert_eq!(s.items[0].y, MY + s.grid.ch);
        assert!(s.release(false).save);
        assert_eq!(s.items.iter().map(|i| i.cell).collect::<Vec<_>>(), [(0, 1), (0, 2), (0, 0), (0, 3)]);
        let (x, y) = (s.items[1].x + 50, s.items[1].y + 50);
        s.press(x, y, 1, false, false);
        s.motion(x + 9000, y - 9000); // stays inside the grid with its shape intact
        s.release(false);
        let far = s.grid.cols - 1;
        assert_eq!((s.items[0].cell, s.items[1].cell), ((far, 0), (far, 1)));
        s.press(s.items[0].x + 50, s.items[0].y + 50, 1, false, false);
        s.release(false);
        assert_eq!(s.sel, [0].into(), "a plain click narrows the selection");
    }
    #[test]
    fn dropped_files_get_free_cells_near_the_pointer() {
        let s = state(&["a", "b"]);
        let (x, y) = s.grid.pos((5, 3));
        let p = s.reserve(&["n1".into(), "n2".into()], x + 60, y + 60);
        assert_eq!(p["n1"], (5, 3));
        assert!(p["n2"] != p["n1"] && (p["n2"].0 - 5).abs() + (p["n2"].1 - 3).abs() == 1);
        let q = s.reserve(&["n".into()], MX + 60, MY + 60); // occupied cell
        assert!(q["n"] != (0, 0) && q["n"] != (0, 1) && q["a"] == (0, 0));
    }
    #[test]
    fn only_folders_and_trash_take_drops() {
        let mut s = state(&["a", "@trash", "dir"]);
        s.items[2].kind = Kind::File("/tmp".into());
        let at = |s: &State, i: usize| Some((s.items[i].x + 9, s.items[i].y + 9));
        for (i, want) in [(0, None), (1, Some(1)), (2, Some(2))] { let p = at(&s, i); s.drag_over(p); assert_eq!(s.target, want) }
        s.drag_over(None);
        assert_eq!(s.target, None);
    }
    #[test]
    fn double_click_launches_and_empty_space_opens_xfce_menu() {
        let mut s = state(&["a"]);
        assert!(s.press(MX + 50, MY + 50, 1, true, false).launch.is_some());
        assert!(s.press(900, 900, 1, true, false).launch.is_none());
        assert_eq!(s.press(900, 900, 3, false, false).native, Some("xfdesktop --menu"));
    }
    #[test]
    fn folder_pages_launch_and_close() {
        let mut s = state(&["a"]);
        let apps = (0..50).map(|i| Item::new(&i.to_string(), "app", art::draw(&art::DISK), Kind::Uri(i.to_string()))).collect();
        s.folder = Some(Folder::new(apps, &s.grid, 1920, 1044));
        let r = s.folder.as_ref().unwrap().rect;
        assert_eq!(s.folder.as_ref().unwrap().pages(), 2);
        s.press(r.0 + r.2 - 20, r.1 + r.3 - 10, 1, false, false);
        assert_eq!(s.folder.as_ref().unwrap().range(), 40..50);
        let t = s.press(r.0 + 60, r.1 + 90, 1, true, false);
        assert!(matches!(t.launch, Some((Kind::Uri(u), _)) if u == "40") && s.folder.is_none());
        s.folder = Some(Folder::new(vec![], &s.grid, 1920, 1044));
        s.press(2, 2, 1, false, false);
        assert!(s.folder.is_none());
    }
}
