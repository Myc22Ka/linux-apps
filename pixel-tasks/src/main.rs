//! Pixel Tasks: a task manager with a pixel-art look.
mod act; mod history; mod pages; mod procs; mod sample; mod ui;
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

const NAMES: [(&str, &str); 5] = [("procs", "Procesy"), ("perf", "Wydajność"), ("history", "Historia"), ("net", "Połączenia"), ("files", "Pliki")];

const ART: [&[&str]; 5] = [
    &["############", "#..........#", "#.##.#####.#", "#..........#", "#.##.####..#", "#..........#", "#.##.#####.#", "#..........#", "#.##.###...#", "#..........#", "############"],
    &["............", "..........##", "..........##", "......##..##", "......##..##", "..##..##..##", "..##..##..##", "##.##.##..##", "##.##.##..##", "............", "############"],
    &["...######...", "..#......#..", ".#...##...#.", "#....##....#", "#....##....#", "#....#####.#", "#....#####.#", "#..........#", ".#........#.", "..#......#..", "...######..."],
    &["...######...", "...#....#...", "...######...", ".....##.....", ".##########.", ".#...##...#.", ".#...##...#.", "####.##.####", "#..#.##.#..#", "####.##.####"],
    &["............", "#####.......", "#...######..", "#.........#.", "#.........#.", "#.........#.", "#.........#.", "#.........#.", "###########.", "............"],
];

fn autostart() -> std::path::PathBuf { glib::user_config_dir().join("autostart/pixel-tasks-record.desktop") }
/// Records usage without a window until the session ends or the setting is switched off.
fn record() {
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10); }
    let (dir, mut s, mut lock) = (history::dir(), sample::Sampler::default(), None);
    s.sample();
    loop {
        std::thread::sleep(Duration::from_secs(history::EVERY));
        if !autostart().exists() { return }
        let (m, p) = s.sample();
        if lock.is_none() { lock = history::lock(&dir) } // the window may hold it for now
        if let Some(l) = &lock { if let Err(e) = history::save(&dir, &history::point(&m, &p), l) { eprintln!("{e}") } }
    }
}
fn set_record(on: bool) -> std::io::Result<()> {
    let f = autostart();
    if !on { return if f.exists() { std::fs::remove_file(f) } else { Ok(()) } }
    std::fs::create_dir_all(f.parent().unwrap())?;
    let exe = std::env::current_exe()?;
    std::fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=Pixel Tasks: historia\nExec=\"{}\" record\nIcon=pixel-tasks\nNoDisplay=true\n", exe.display()))?;
    std::process::Command::new(exe).arg("record").spawn().map(|_| ())
}

struct App { root: gtk::Box, tabs: gtk::Box, strip: pages::Strip, stack: gtk::Stack, procs: Rc<procs::Page>, perf: pages::Performance, history: Rc<pages::History>, net: Rc<pages::Connections>, files: Rc<pages::Files>, sampler: RefCell<sample::Sampler>, lock: RefCell<Option<history::Lock>>, saved: Cell<u64> }
impl App {
    fn new() -> Rc<App> {
        let switch = gtk::CheckButton::with_label("Zapisuj też w tle");
        switch.set_tooltip_text(Some("Zapisuje zużycie co 15 sekund także przy zamkniętym oknie i po zalogowaniu. Trzyma 30 dni."));
        switch.set_active(autostart().exists());
        switch.connect_toggled(|s| if let Err(e) = set_record(s.is_active()) { ui::tell(s, &format!("Nie udało się zmienić ustawienia: {e}")) });
        let stack = gtk::Stack::new();
        let me: Rc<RefCell<std::rc::Weak<App>>> = Default::default();
        let w = me.clone();
        let tabs = ui::choice(&NAMES.map(|_| ""), 0, move |i| if let Some(a) = w.borrow().upgrade() { a.stack.set_visible_child_name(NAMES[i].0); a.opened() });
        tabs.set_orientation(gtk::Orientation::Vertical);
        tabs.set_spacing(2);
        tabs.style_context().add_class("side");
        for (b, (n, art)) in tabs.children().iter().zip(NAMES.map(|n| n.1).into_iter().zip(ART)) {
            let Some(b) = b.downcast_ref::<gtk::RadioButton>() else { continue };
            if let Some(c) = b.child() { b.remove(&c) }
            let r = ui::row(12);
            r.add(&ui::glyph(art)); r.add(&ui::label(n, ""));
            b.add(&r);
        }
        let t = tabs.clone();
        let strip = pages::Strip::new(move || if let Some(b) = t.children()[1].downcast_ref::<gtk::RadioButton>() { b.set_active(true) });
        let a = Rc::new(App { root: ui::row(0), tabs, strip, stack: stack.clone(), procs: procs::Page::new(), perf: pages::Performance::new(), history: pages::History::new(switch.upcast()), net: pages::Connections::new(), files: pages::Files::new(), sampler: Default::default(), lock: Default::default(), saved: Cell::new(0) });
        me.replace(Rc::downgrade(&a));
        let pages: [&gtk::Widget; 5] = [a.procs.root.upcast_ref(), a.perf.root.upcast_ref(), a.history.root.upcast_ref(), a.net.root.upcast_ref(), a.files.root.upcast_ref()];
        for (w, (id, _)) in pages.iter().zip(NAMES) { stack.add_named(*w, id); w.show_all() }
        a.procs.root.pack_start(&a.strip.root, false, false, 0);
        a.procs.root.reorder_child(&a.strip.root, 0);
        a.strip.root.show_all();
        a.root.add(&a.tabs);
        a.root.add(&stack);
        a
    }
    fn page(&self) -> String { self.stack.visible_child_name().map(|s| s.to_string()).unwrap_or_default() }
    fn opened(&self) { match self.page().as_str() { "history" => self.history.reload(), "net" => self.net.update(), _ => {} } }
    fn tick(&self) {
        let (m, p) = self.sampler.borrow_mut().sample();
        self.perf.update(&m);
        self.strip.update(&m);
        let now = history::now();
        if now >= self.saved.get() + history::EVERY {
            let first = self.saved.replace(now) == 0; // rates need two samples
            let mut lock = self.lock.borrow_mut();
            if lock.is_none() { *lock = history::lock(&history::dir()) }
            if let (false, Some(l)) = (first, &*lock) { if let Err(e) = history::save(&history::dir(), &history::point(&m, &p), l) { eprintln!("{e}") } }
        }
        match self.page().as_str() { "procs" => self.procs.update(p), "net" => self.net.update(), _ => {} }
    }
}

fn open(app: &gtk::Application) {
    if let Some(w) = app.active_window() { return w.present() }
    let a = App::new();
    let w = gtk::ApplicationWindow::builder().application(app).title("Menedżer zadań").icon_name("pixel-tasks").default_width(1120).default_height(740).build();
    ui::style(&w);
    w.add(&a.root);
    let b = a.clone();
    w.connect_key_press_event(move |w, e| {
        if e.state().contains(gdk::ModifierType::CONTROL_MASK) && e.keyval() == gdk::keys::constants::f { if b.page() == "procs" { b.procs.search.grab_focus() } return glib::Propagation::Stop }
        if e.keyval() == gdk::keys::constants::Escape && !b.procs.search.text().is_empty() { b.procs.search.set_text(""); return glib::Propagation::Stop }
        if e.state().contains(gdk::ModifierType::CONTROL_MASK) && matches!(e.keyval(), gdk::keys::constants::q | gdk::keys::constants::w) { w.close(); return glib::Propagation::Stop }
        glib::Propagation::Proceed
    });
    w.show_all();
    a.tick();
    let first = a.clone();
    glib::timeout_add_local_once(Duration::from_millis(500), move || first.tick());
    let t = glib::timeout_add_local(Duration::from_secs(2), move || { a.tick(); glib::ControlFlow::Continue });
    let t = Cell::new(Some(t));
    w.connect_destroy(move |_| if let Some(t) = t.take() { t.remove() });
}

/// `shot PAGE FILE [PATH]` draws one page off-screen; used for documentation and checks.
fn shot(args: &[String]) {
    gtk::init().expect("no display");
    let a = App::new();
    let tab = NAMES.iter().position(|n| n.0 == args[0]).expect("unknown page");
    if let Some(b) = a.tabs.children()[tab].downcast_ref::<gtk::RadioButton>() { b.set_active(true) }
    for _ in 0..12 { a.tick(); std::thread::sleep(Duration::from_millis(250)) }
    a.opened();
    if let Some(p) = args.get(2) { if args[0] == "files" { a.files.look(p.into()) } }
    ui::snapshot(&a.root, 1120, 740, &args[1]);
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("record") => { record(); return glib::ExitCode::SUCCESS }
        Some("shot") if args.len() > 2 => { shot(&args[1..]); return glib::ExitCode::SUCCESS }
        Some("--version") => { println!("pixel-tasks {}", env!("CARGO_PKG_VERSION")); return glib::ExitCode::SUCCESS }
        Some(_) => { eprintln!("pixel-tasks [record | shot PAGE FILE | --version]"); return glib::ExitCode::FAILURE }
        None => {}
    }
    let app = gtk::Application::new(Some("io.github.myc22ka.PixelTasks"), gio::ApplicationFlags::empty());
    app.connect_activate(open);
    app.run()
}
