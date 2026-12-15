//! Tabscape - a minimal virtual desktop overview for Windows 11.
//! Press the shortcut (Alt+Tab by default) to see every desktop and its apps; drag apps between them.
//!
//! main.rs      start-up, tray icon, shortcut, Settings window
//! overview.rs  the panel: opening/closing, contents, keyboard, live previews
//! snap.rs      the snap picker (drop an app outside the panel)
//! layout.rs    where everything goes
//! themes.rs    colour themes
//! thumbs.rs    live window previews
//! win.rs       everything that talks to Windows
//! update.rs    checking for and installing new versions

#![windows_subsystem = "windows"]

#![cfg_attr(feature = "minimal", allow(dead_code))]

mod alttab;
mod apps;
mod commands;
mod config;
mod everything;
mod files;
mod search;
#[cfg(feature = "minimal")]
mod minimal;
#[cfg(feature = "minimal")]
use minimal::{free, update, widget_ui, widgets};
#[cfg(not(feature = "minimal"))]
mod free;
#[cfg(not(feature = "minimal"))]
mod battery;
mod layout;
#[cfg(not(feature = "minimal"))]
mod net;
mod overview;
mod procs;
mod snap;
mod stack;
mod tabs;
mod themes;
mod thumbs;
#[cfg(not(feature = "minimal"))]
mod update;
#[cfg(not(feature = "minimal"))]
mod widget_ui;
#[cfg(not(feature = "minimal"))]
mod widgets;
mod win;
mod workspaces;
mod shortcut;

slint::include_modules!();

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use slint::{ComponentHandle, Model, ModelRc, Timer, VecModel};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use config::Config;
use layout::Layout;
use themes::Preset;
use win::{IconCache, WinInfo};

pub struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    edit: MenuItem,
    startup: CheckMenuItem,
    settings: MenuItem,
    restart: MenuItem,
    quit: MenuItem,
}

/// A drop outside the panel, waiting for a spot to be picked.
pub struct SnapRequest {
    pub dragged: WinInfo,
    pub partner: Option<WinInfo>,
    pub work_area: win::Monitor,
}

pub struct App {
    pub ui: Overview,
    pub settings: Option<Settings>,
    /// The first-run page, while it's open
    pub welcome: Option<Welcome>,
    pub config: Config,
    pub theme: &'static Preset,
    hotkeys: GlobalHotKeyManager,
    hotkey: Option<HotKey>,
    tray: Option<Tray>,

    // what's on screen
    pub windows: Vec<WinInfo>,
    /// Same-app windows grouped per desktop (see overview::Stack)
    pub stacks: Vec<Vec<overview::Stack>>,
    /// The window that shows one stack's windows over the panel (src/stack.rs)
    pub stack_view: Option<StackView>,
    pub stack_hwnd: isize,
    pub stack_thumbs: thumbs::Thumbs,
    pub stack_watch: Timer,
    pub stack_opened: Instant,
    /// The stack that's open: (desktop, app) and its windows
    pub stack_open: Option<(u32, String, Vec<WinInfo>)>,
    pub icons: IconCache,
    pub layout: Layout,
    /// The overview's width the last time it was shown without a search (the search panel keeps it)
    pub overview_w: f32,
    pub current: u32,
    /// How many virtual desktops there are (when last read)
    pub desk_count: u32,
    /// Each desktop's name ("" for none)
    pub desk_names: Vec<String>,
    pub query: String,
    pub selected: Option<isize>,
    pub monitor: win::Monitor,
    /// The app you were using before opening the overview (the snap picker's partner)
    pub previous: isize,

    // our windows and their state
    pub visible: bool,
    pub shown_at: Instant,
    pub hwnd: isize,
    pub focus_watch: Timer,
    pub thumbs: thumbs::Thumbs,
    pub thumb_timer: Timer,
    pub popup: Option<thumbs::HoverPopup>,
    pub hover_timer: Timer,
    pub hover_id: isize,

    pub picker: Option<SnapPicker>,
    pub picker_hwnd: isize,
    pub picker_watch: Timer,
    pub picker_opened: Instant,
    pub snap: Option<SnapRequest>,

    // edit mode
    pub editing: bool,
    /// Moving a window in edit mode: which one (None = the panel, Some(i) = capsule i),
    /// where the mouse started, where the window started
    pub moving: Option<(Option<usize>, (i32, i32), (i32, i32))>,
    /// Free layout: the widgets' own windows
    pub widget_windows: Vec<free::Capsule>,
    /// The panel's rectangle on screen (x, y, width, height) when last placed
    pub panel_rect: (i32, i32, i32, i32),
    /// Moved to the screen's centre for search results (src/overview.rs place_search)
    pub search_placed: bool,

    // widgets
    pub music: Option<widgets::Music>,
    pub track: Option<widgets::Track>,
    pub timer: widget_ui::TimerState,
    /// System widget: CPU use is measured between readings; ticks once a second while shown
    pub sys_meter: procs::CpuMeter,
    pub sys_tick: Timer,
    pub weather_at: Option<Instant>,
    pub weather_busy: bool,
    /// Battery widget: when it was last read, and whether a read is running
    pub battery_at: Option<Instant>,
    pub battery_busy: bool,
    /// When the running battery read started (one that never ends is given up on)
    pub battery_started: Option<Instant>,
    /// The notes checklist (shared by every window that shows it)
    pub notes: Rc<VecModel<NoteItem>>,
    /// The month the calendar shows (year, month 1-12)
    pub cal_month: (i32, u32),
    /// The latest release on GitHub (after "Check for updates")
    pub release: Option<update::Release>,

    // search: the Start menu's apps, the file index, and where you are in the results
    pub apps: apps::Shared,
    pub files: files::Shared,
    pub search: search::State,
}

pub type Shared = Rc<RefCell<App>>;

impl App {
    /// The panel's last known rectangle as (left, top, right, bottom).
    pub fn panel_rect_ltrb(&self) -> (i32, i32, i32, i32) {
        let (x, y, w, h) = self.panel_rect;
        (x, y, x + w, y + h)
    }
}

thread_local! {
    static APP: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// Run something against the app later, on the UI thread (used by tray/hotkey callbacks).
pub fn post(f: impl FnOnce(&Shared) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            f(&app);
        }
    });
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("{info}");
        let _ = std::fs::create_dir_all(config::folder());
        let _ = std::fs::write(config::folder().join("error.log"), &msg);
        win::message_box(&format!("Tabscape crashed:\n\n{msg}\n\nDetails were saved to error.log in %AppData%\\Tabscape."));
    }));

    let restarting = std::env::args().any(|a| a == "--restart");
    if !win::single_instance(restarting) {
        return; // already running
    }
    update::cleanup();

    if winvd::get_desktop_count().is_err() {
        win::message_box("Couldn't read your virtual desktops.\nTabscape needs Windows 11.");
        return;
    }

    let ui = Overview::new().expect("couldn't create the window");
    let config = Config::load();
    #[cfg(feature = "minimal")]
    let config = minimal::trim(config);
    let theme = themes::find(&config.theme);
    win::set_backdrop_kind(theme.backdrop);
    ui.set_theme(theme.to_ui());
    ui.set_accent(config.accent());

    let app: Shared = Rc::new(RefCell::new(App {
        ui: ui.clone_strong(),
        settings: None,
        welcome: None,
        config,
        theme,
        hotkeys: GlobalHotKeyManager::new().expect("couldn't set up the keyboard shortcut"),
        hotkey: None,
        tray: None,
        windows: Vec::new(),
        stacks: Vec::new(),
        stack_view: None,
        stack_hwnd: 0,
        stack_thumbs: thumbs::Thumbs::default(),
        stack_watch: Timer::default(),
        stack_opened: Instant::now(),
        stack_open: None,
        icons: IconCache::default(),
        overview_w: 0.0,
        layout: layout::compute(&layout::Options {
            apps: &[0],
            room: &[],
            single: false,
            per_row: 5,
            mode: layout::Mode::Icons,
            orient: layout::Orient::Horizontal,
            widgets: &[],
            widgets_first: false,
            max_w: 4000.0,
            max_h: 4000.0,
            top: 0.0,
            widget_w: 248.0,
            widget_h: 156.0,
            results: false,
        }),
        current: 0,
        desk_count: 1,
        desk_names: Vec::new(),
        query: String::new(),
        selected: None,
        monitor: win::monitor(false),
        previous: 0,
        visible: false,
        shown_at: Instant::now(),
        hwnd: 0,
        focus_watch: Timer::default(),
        thumbs: thumbs::Thumbs::default(),
        thumb_timer: Timer::default(),
        popup: None,
        hover_timer: Timer::default(),
        hover_id: 0,
        picker: None,
        picker_hwnd: 0,
        picker_watch: Timer::default(),
        picker_opened: Instant::now(),
        snap: None,
        editing: false,
        moving: None,
        widget_windows: Vec::new(),
        panel_rect: (0, 0, 0, 0),
        search_placed: false,
        music: None,
        track: None,
        timer: widget_ui::TimerState::default(),
        weather_at: None,
        weather_busy: false,
        battery_at: None,
        battery_busy: false,
        battery_started: None,
        sys_meter: Default::default(),
        sys_tick: Timer::default(),
        apps: Default::default(),
        files: files::start(),
        search: Default::default(),
        notes: Rc::new(VecModel::default()),
        cal_month: (2026, 1),
        release: None,
    }));
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));

    overview::wire(&app);
    widget_ui::wire(&app);
    let hotkey_text = app.borrow().config.hotkey.clone();
    alttab::set_close_key(&app.borrow().config.close_key);
    if let Err(e) = register_hotkey(&app, &hotkey_text) {
        win::message_box(&format!("{e}\nUsing Alt+Tab instead. You can change it in Settings (tray icon)."));
        let _ = register_hotkey(&app, "Alt+Tab");
    }
    create_tray(&app);
    win::move_old_startup();

    GlobalHotKeyEvent::set_event_handler(Some(|e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            post(move |app| {
                let ours = {
                    let a = app.borrow();
                    a.hotkey.map(|h| h.id()) == Some(e.id)
                };
                if ours {
                    alttab::shortcut(app);
                }
            });
        }
    }));

    let welcomed = config::folder().join(".welcomed");
    let first_run = !welcomed.exists();
    if !restarting && first_run {
        let _ = std::fs::write(&welcomed, "");
        show_welcome(&app);
    }
    if !restarting {
        workspaces::open_daily(&app);
    }
    // a new version: what's new, once (not on a first run, which has the welcome)
    let seen = config::folder().join(".version");
    if !restarting && std::fs::read_to_string(&seen).unwrap_or_default().trim() != VERSION {
        let _ = std::fs::write(&seen, VERSION);
        if !first_run {
            show_whats_new(&app);
        }
    }

    slint::run_event_loop_until_quit().expect("event loop failed");
    std::process::exit(0);
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What's new in this version: shown once, the first time it runs after an update.
const NEWS: &[&str] = &[
    "Now called Tabscape. Your settings came along.",
    "Alt+Tab opens it, and moves tile by tile from the desktop you're on. Another shortcut gives Alt+Tab back to Windows.",
    "Right-click a desktop to name it.",
    "Type / on its own for the files you opened lately. Search forgives typos (dicsord finds Discord).",
    "Close the highlighted window with your own key (Settings: e.g. Win+Q), and choose when an app's windows stack.",
    "Workspaces: save a desktop's apps with save <name>, open them with ws <name>, or every morning by themselves.",
    "7 new themes and 6 accent colours, and rounder corners.",
];

/// The "What's new" card (NEWS)
fn show_whats_new(app: &Shared) {
    let Ok(w) = WhatsNew::new() else { return };
    {
        let a = app.borrow();
        w.set_look(a.theme.to_ui());
        w.set_accent(a.config.accent());
    }
    w.set_version(VERSION.into());
    w.set_news(ModelRc::new(VecModel::from(NEWS.iter().map(|s| (*s).into()).collect::<Vec<slint::SharedString>>())));
    let weak = w.as_weak();
    w.on_done(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let _ = w.show();
    // it stays alive while it's open (dropped when it's closed and the app quits)
    WHATS_NEW.with(|k| *k.borrow_mut() = Some(w));
}

thread_local! {
    static WHATS_NEW: std::cell::RefCell<Option<WhatsNew>> = const { std::cell::RefCell::new(None) };
}

/// "Change" the shortcut on a window that has the recorder (Settings, Welcome)
macro_rules! wire_recorder {
    ($app:expr, $w:expr) => {{
        let w = $w.as_weak();
        let a = Rc::downgrade($app);
        $w.on_record_start(move || {
            let (Some(app), Some(w)) = (a.upgrade(), w.upgrade()) else { return };
            shortcut::start(&app);
            w.set_record_live("".into());
            w.set_record_error("".into());
            w.set_recording(true);
        });
        let w = $w.as_weak();
        let a = Rc::downgrade($app);
        $w.on_record_cancel(move || {
            let (Some(app), Some(w)) = (a.upgrade(), w.upgrade()) else { return };
            if w.get_recording() {
                shortcut::cancel(&app);
            }
            w.set_recording(false);
            w.set_record_error("".into());
        });
        let w = $w.as_weak();
        let a = Rc::downgrade($app);
        $w.on_record_key(move |text, alt, ctrl, shift, meta| {
            let (Some(app), Some(w)) = (a.upgrade(), w.upgrade()) else { return };
            match shortcut::key(&app, &text, alt, ctrl, shift, meta) {
                shortcut::Outcome::Live(t) => {
                    w.set_record_live(t.into());
                }
                shortcut::Outcome::Cancel => {
                    shortcut::cancel(&app);
                    w.set_recording(false);
                    w.set_record_error("".into());
                }
                shortcut::Outcome::Error(e) => {
                    w.set_record_live("".into());
                    w.set_record_error(e.into());
                }
                shortcut::Outcome::Done(combo) => {
                    w.set_recording(false);
                    w.set_record_error("".into());
                    show_shortcut(&app, &combo);
                }
            }
        });
    }};
}

/// Alt+Tab pressed while recording a shortcut: the hook caught it (Windows keeps it from the
/// window), so hand it to whichever window is recording, as if the window had seen it.
pub fn record_alt_tab(app: &Shared) {
    let (s, w) = {
        let a = app.borrow();
        (a.settings.as_ref().map(|s| s.clone_strong()), a.welcome.as_ref().map(|w| w.clone_strong()))
    };
    if let Some(s) = s.filter(|s| s.get_recording()) {
        s.invoke_record_key("\t".into(), true, false, false, false);
    } else if let Some(w) = w.filter(|w| w.get_recording()) {
        w.invoke_record_key("\t".into(), true, false, false, false);
    }
}

/// The shortcut changed: show it everywhere it's shown
fn show_shortcut(app: &Shared, combo: &str) {
    let keys = ModelRc::new(VecModel::from(shortcut::keys(combo)));
    let (s, w) = {
        let a = app.borrow();
        (a.settings.as_ref().map(|s| s.clone_strong()), a.welcome.as_ref().map(|w| w.clone_strong()))
    };
    if let Some(s) = s {
        s.set_hotkey(combo.into());
        s.set_hotkey_keys(keys.clone());
    }
    if let Some(w) = w {
        w.set_hotkey_keys(keys);
    }
}

/// The first time it runs: how to open it, and a chance to change the shortcut
fn show_welcome(app: &Shared) {
    let Ok(w) = Welcome::new() else { return };
    {
        let a = app.borrow();
        w.set_look(a.theme.to_ui());
        w.set_accent(a.config.accent());
        w.set_icon_font(widget_ui::icon_font().into());
        w.set_hotkey_keys(ModelRc::new(VecModel::from(shortcut::keys(&a.config.hotkey))));
    }
    w.set_everything_installed(everything::installed());
    w.on_install_everything(everything::install);
    wire_recorder!(app, w);
    let weak = w.as_weak();
    let a = Rc::downgrade(app);
    w.on_done(move || {
        let (Some(app), Some(w)) = (a.upgrade(), weak.upgrade()) else { return };
        if w.get_recording() {
            shortcut::cancel(&app);
        }
        let _ = app.borrow().config.save();
        let _ = w.hide();
        app.borrow_mut().welcome = None;
    });
    let weak = w.as_weak();
    let a = Rc::downgrade(app);
    w.window().on_close_requested(move || {
        if let (Some(app), Some(w)) = (a.upgrade(), weak.upgrade()) {
            w.invoke_done();
            let _ = app;
        }
        slint::CloseRequestResponse::HideWindow
    });
    let _ = w.show();
    app.borrow_mut().welcome = Some(w);
}

fn register_hotkey(app: &Shared, text: &str) -> Result<(), String> {
    // One shortcut at a time: Alt+Tab is caught by the keyboard hook (it can't be registered),
    // anything else is registered and leaves Alt+Tab to Windows.
    if alttab::is_alt_tab(text) {
        {
            let mut a = app.borrow_mut();
            if let Some(old) = a.hotkey.take() {
                let _ = a.hotkeys.unregister(old);
            }
        }
        alttab::set(true);
        return Ok(());
    }
    let new = config::parse_hotkey(text).ok_or_else(|| format!("\"{text}\" isn't a shortcut I understand."))?;
    let mut a = app.borrow_mut();
    if a.hotkey == Some(new) {
        alttab::set(false);
        return Ok(());
    }
    let old = a.hotkey.take();
    if let Some(old) = old {
        let _ = a.hotkeys.unregister(old);
    }
    match a.hotkeys.register(new) {
        Ok(()) => {
            a.hotkey = Some(new);
            alttab::set(false);
            Ok(())
        }
        Err(_) => {
            // Put the old one back
            if let Some(old) = old {
                if a.hotkeys.register(old).is_ok() {
                    a.hotkey = Some(old);
                }
            }
            Err(format!("{text} is already used by another app."))
        }
    }
}

// ===================== tray =====================

fn create_tray(app: &Shared) {
    let open = MenuItem::new("Open", true, None);
    let startup = CheckMenuItem::new("Start with Windows", true, win::startup_enabled(), None);
    let settings = MenuItem::new("Settings\u{2026}", true, None);
    let edit = MenuItem::new("Edit layout\u{2026}", true, None);
    let restart_item = MenuItem::new("Restart", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &startup,
        &edit,
        &settings,
        &PredefinedMenuItem::separator(),
        &restart_item,
        &quit_item,
    ]);

    let icon = tray_icon::Icon::from_rgba(include_bytes!("../assets/tray32.rgba").to_vec(), 32, 32).ok();
    let mut builder = TrayIconBuilder::new()
        .with_tooltip(tooltip(&app.borrow().config.hotkey))
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    let Ok(tray) = builder.build() else { return };
    app.borrow_mut().tray = Some(Tray { icon: tray, open, edit, startup, settings, restart: restart_item, quit: quit_item });

    MenuEvent::set_event_handler(Some(|e: MenuEvent| {
        post(move |app| {
            let which = {
                let a = app.borrow();
                let Some(t) = &a.tray else { return };
                [t.open.id(), t.startup.id(), t.settings.id(), t.restart.id(), t.quit.id(), t.edit.id()]
                    .iter()
                    .position(|id| **id == e.id)
            };
            match which {
                Some(0) => overview::show(app),
                Some(1) => {
                    win::set_startup(!win::startup_enabled());
                    if let Some(t) = &app.borrow().tray {
                        t.startup.set_checked(win::startup_enabled());
                    }
                }
                Some(2) => open_settings(app),
                Some(3) => restart(),
                Some(4) => quit(),
                Some(5) => overview::edit_start(app),
                _ => {}
            }
        });
    }));

    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            post(|app| overview::show(app));
        }
    }));
}

fn tooltip(hotkey: &str) -> String {
    format!("Tabscape v{} ({hotkey})", VERSION)
}

fn quit() {
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            let mut a = app.borrow_mut();
            a.thumbs.clear();
            a.popup = None;
            a.tray = None; // removes the tray icon right away
        }
    });
    let _ = slint::quit_event_loop();
}

pub fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        restart_from(exe);
    }
}

/// Start `exe` (it waits for this one to close), then quit.
pub fn restart_from(exe: std::path::PathBuf) {
    let _ = std::process::Command::new(exe).arg("--restart").spawn();
    quit();
}

// ===================== settings window =====================

pub fn open_settings(app: &Shared) {
    let existing = app.borrow().settings.as_ref().map(|s| s.clone_strong());
    let s = match existing {
        Some(s) => s,
        None => {
            let Ok(s) = Settings::new() else { return };
            let w = Rc::downgrade(app);
            let w1 = w.clone();
            s.on_save(move || {
                if let Some(app) = w1.upgrade() {
                    save_settings(&app);
                }
            });
            s.on_close_window(move || {
                if let Some(app) = w.upgrade() {
                    if let Some(s) = &app.borrow().settings {
                        let _ = s.hide();
                    }
                }
            });
            s.set_themes(ModelRc::new(VecModel::from(themes::choices())));
            s.set_icon_font(widget_ui::icon_font().into());
            let s2 = s.as_weak();
            s.on_privacy_toggle(move |i, on| {
                if let Some(s) = s2.upgrade() {
                    let model = s.get_privacy_apps();
                    if let Some(mut row) = model.row_data(i as usize) {
                        row.on = on;
                        model.set_row_data(i as usize, row);
                    }
                }
            });
            wire_workspaces(app, &s);
            s.on_install_everything(everything::install);
            let w1 = Rc::downgrade(app);
            s.on_edit_on_screen(move || {
                if let Some(app) = w1.upgrade() {
                    if let Some(s) = &app.borrow().settings {
                        let _ = s.hide();
                    }
                    overview::edit_start(&app);
                }
            });
            let w1 = Rc::downgrade(app);
            s.on_reset_position(move || {
                if let Some(app) = w1.upgrade() {
                    overview::reset_position(&app);
                    if let Some(s) = &app.borrow().settings {
                        s.set_custom_position(false);
                    }
                }
            });
            let w1 = Rc::downgrade(app);
            s.on_check_updates(move || {
                if let Some(app) = w1.upgrade() {
                    update::check(&app);
                }
            });
            let w1 = Rc::downgrade(app);
            s.on_install_update(move || {
                if let Some(app) = w1.upgrade() {
                    update::install(&app);
                }
            });
            let w1 = Rc::downgrade(app);
            s.on_open_release(move || {
                let page = w1.upgrade().and_then(|a| a.borrow().release.as_ref().map(|r| r.page.clone()));
                win::open_url(&page.unwrap_or_else(update::release_page));
            });
            // Picking a theme shows it on this window right away (it's saved with Save)
            let s2 = s.as_weak();
            s.on_theme_picked(move |name| {
                if let Some(s) = s2.upgrade() {
                    s.set_look(themes::find(&name).to_ui());
                }
            });
            s.set_version(VERSION.into());
            wire_recorder!(app, s);
            // closing Settings while recording: take the old shortcut back
            let weak = s.as_weak();
            let a = Rc::downgrade(app);
            s.window().on_close_requested(move || {
                if let (Some(app), Some(s)) = (a.upgrade(), weak.upgrade()) {
                    if s.get_recording() {
                        shortcut::cancel(&app);
                        s.set_recording(false);
                    }
                }
                slint::CloseRequestResponse::HideWindow
            });
            app.borrow_mut().settings = Some(s.clone_strong());
            s
        }
    };

    {
        let a = app.borrow();
        let c = &a.config;
        s.set_hotkey(c.hotkey.as_str().into());
        s.set_close_key(c.close_key.as_str().into());
        s.set_hotkey_keys(ModelRc::new(VecModel::from(shortcut::keys(&c.hotkey))));
        s.set_recording(false);
        s.set_record_error("".into());
        s.set_previews(c.previews());
        s.set_hover_preview(c.hover_preview);
        s.set_per_row(c.desktops_per_row as i32);
        s.set_stack_after(c.stack_after as i32);
        s.set_top_margin(c.top_margin_percent.round() as i32);
        s.set_mouse_monitor(c.open_on_mouse_monitor);
        s.set_startup(win::startup_enabled());
        s.set_accent(c.accent());
        s.set_theme(a.theme.name.into());
        s.set_look(a.theme.to_ui());
        s.set_free_layout(c.free_layout);
        s.set_vertical(c.vertical());
        s.set_widgets_first(c.widgets_first);
        s.set_widget_size(c.widget_size.to_ascii_lowercase().as_str().into());
        s.set_privacy(c.privacy_mode);
        s.set_one_desktop(c.one_desktop);
        s.set_search_mode(c.search_mode.to_ascii_lowercase().as_str().into());
        s.set_privacy_apps(ModelRc::new(VecModel::from(privacy_list(&a))));
        s.set_everything_installed(everything::installed());
        apps::refresh(&a.apps); // for the workspaces' names and icons, and the app picker
        let items: Vec<WorkspaceItem> = {
            let list = a.apps.lock().unwrap_or_else(|e| e.into_inner());
            c.workspaces
                .iter()
                .map(|w| WorkspaceItem {
                    name: w.name.as_str().into(),
                    daily: w.daily,
                    apps: ModelRc::new(VecModel::from(w.apps.iter().map(|id| ws_app(&list.list, id)).collect::<Vec<_>>())),
                })
                .collect()
        };
        s.set_workspaces(ModelRc::new(VecModel::from(items)));
        s.set_ws_picking(-1);
        s.set_flags(overview::flags(c));
        s.set_city(c.weather_city.as_str().into());
        s.set_fahrenheit(c.weather_fahrenheit);
        s.set_custom_position(c.panel_x >= 0.0 || c.widget_groups.iter().any(|g| g.x >= 0.0));
        s.set_status("".into());
    }
    let _ = s.show();
}

/// A workspace's app for Settings (an exe path shows its file's name and icon).
fn ws_app(list: &[apps::App], id: &str) -> WsApp {
    match list.iter().find(|a| a.parsing == id) {
        Some(a) => WsApp { id: id.into(), name: a.name.as_str().into(), icon: overview::app_image(a) },
        None => {
            let p = std::path::Path::new(id);
            let name = p.file_stem().map_or_else(|| id.to_string(), |n| n.to_string_lossy().into_owned());
            WsApp { id: id.into(), name: name.into(), icon: win::file_icon(p, false) }
        }
    }
}

/// Settings > Workspaces: edits change the page's list; Save writes it to the config.
fn wire_workspaces(app: &Shared, s: &Settings) {
    fn model(s: &Settings) -> ModelRc<WorkspaceItem> {
        s.get_workspaces()
    }
    fn vec(s: &Settings) -> Vec<WorkspaceItem> {
        s.get_workspaces().iter().collect()
    }
    fn put(s: &Settings, v: Vec<WorkspaceItem>) {
        s.set_workspaces(ModelRc::new(VecModel::from(v)));
    }

    let s2 = s.as_weak();
    s.on_ws_new(move || {
        let Some(s) = s2.upgrade() else { return };
        let mut v = vec(&s);
        let mut n = v.len() + 1;
        while v.iter().any(|w| w.name.eq_ignore_ascii_case(&format!("Workspace {n}"))) {
            n += 1;
        }
        v.push(WorkspaceItem { name: format!("Workspace {n}").into(), daily: false, apps: ModelRc::new(VecModel::from(Vec::<WsApp>::new())) });
        s.set_ws_picking(v.len() as i32 - 1);
        put(&s, v);
        s.invoke_ws_filter("".into());
    });
    let s2 = s.as_weak();
    s.on_ws_delete(move |i| {
        let Some(s) = s2.upgrade() else { return };
        let mut v = vec(&s);
        if (i as usize) < v.len() {
            v.remove(i as usize);
            put(&s, v);
        }
    });
    // only the row's data: the name field keeps its text and cursor
    let s2 = s.as_weak();
    s.on_ws_rename(move |i, name| {
        let Some(s) = s2.upgrade() else { return };
        let m = model(&s);
        if let Some(mut w) = m.row_data(i as usize) {
            w.name = name;
            m.set_row_data(i as usize, w);
        }
    });
    let s2 = s.as_weak();
    s.on_ws_daily(move |i, on| {
        let Some(s) = s2.upgrade() else { return };
        let m = model(&s);
        if let Some(mut w) = m.row_data(i as usize) {
            w.daily = on;
            m.set_row_data(i as usize, w);
        }
    });
    let s2 = s.as_weak();
    s.on_ws_remove_app(move |i, j| {
        let Some(s) = s2.upgrade() else { return };
        let m = model(&s);
        if let Some(mut w) = m.row_data(i as usize) {
            let mut apps: Vec<WsApp> = w.apps.iter().collect();
            if (j as usize) < apps.len() {
                apps.remove(j as usize);
                w.apps = ModelRc::new(VecModel::from(apps));
                m.set_row_data(i as usize, w);
            }
        }
    });
    let s2 = s.as_weak();
    s.on_ws_add_app(move |i, k| {
        let Some(s) = s2.upgrade() else { return };
        let (m, Some(pick)) = (model(&s), s.get_ws_choices().row_data(k as usize)) else { return };
        if let Some(mut w) = m.row_data(i as usize) {
            let mut apps: Vec<WsApp> = w.apps.iter().collect();
            if !apps.iter().any(|a| a.id == pick.id) {
                apps.push(pick);
                w.apps = ModelRc::new(VecModel::from(apps));
                m.set_row_data(i as usize, w);
            }
        }
    });
    let s2 = s.as_weak();
    let a2 = Rc::downgrade(app);
    s.on_ws_filter(move |text| {
        let (Some(s), Some(app)) = (s2.upgrade(), a2.upgrade()) else { return };
        let q = text.trim().to_lowercase();
        let shared = app.borrow().apps.clone();
        let found = if q.is_empty() { Vec::new() } else { apps::search(&shared, &q, 8) };
        let hint = if q.is_empty() {
            "Type to find an app"
        } else if shared.lock().unwrap_or_else(|e| e.into_inner()).list.is_empty() {
            "Loading apps…"
        } else {
            "No app by that name"
        };
        s.set_ws_hint(hint.into());
        let items: Vec<WsApp> = found.iter().map(|a| WsApp { id: a.parsing.as_str().into(), name: a.name.as_str().into(), icon: overview::app_image(a) }).collect();
        s.set_ws_choices(ModelRc::new(VecModel::from(items)));
    });
}

/// Apps to choose from for privacy mode: the ones open now, plus any already chosen.
fn privacy_list(a: &App) -> Vec<PrivacyApp> {
    let mut list: Vec<PrivacyApp> = Vec::new();
    let mut icons = IconCache::default();
    for w in win::list_windows(&[a.hwnd, a.picker_hwnd], win::current_desktop()) {
        let name = win::exe_name(&w.exe).to_lowercase();
        if name.is_empty() || name == "tabscape" || list.iter().any(|p| p.name == name) {
            continue;
        }
        list.push(PrivacyApp { on: a.config.private_apps.contains(&name), icon: icons.get(&w), name: name.into() });
    }
    for name in &a.config.private_apps {
        if !list.iter().any(|p| p.name == name.as_str()) {
            list.push(PrivacyApp { name: name.as_str().into(), icon: Default::default(), on: true });
        }
    }
    list.sort_by(|x, y| y.on.cmp(&x.on).then(x.name.cmp(&y.name)));
    list
}

fn save_settings(app: &Shared) {
    let Some(s) = app.borrow().settings.as_ref().map(|s| s.clone_strong()) else { return };
    let hotkey = s.get_hotkey().trim().to_string();

    if let Err(e) = register_hotkey(app, &hotkey) {
        s.set_status(e.into());
        s.set_status_error(true);
        return;
    }
    let close_key = s.get_close_key().trim().to_string();
    if !alttab::set_close_key(&close_key) {
        s.set_status(format!("Couldn't read the close key \"{close_key}\": try something like Win+Q or Ctrl+W").into());
        s.set_status_error(true);
        return;
    }
    app.borrow_mut().config.close_key = close_key;

    let result = {
        let mut a = app.borrow_mut();
        a.config.hotkey = hotkey.clone();
        a.config.mode = if s.get_previews() { "previews" } else { "icons" }.into();
        a.config.hover_preview = s.get_hover_preview();
        a.config.desktops_per_row = s.get_per_row().clamp(1, 10) as u32;
        a.config.stack_after = s.get_stack_after().clamp(1, 10) as u32;
        a.config.top_margin_percent = s.get_top_margin().clamp(0, 40) as f64;
        a.config.open_on_mouse_monitor = s.get_mouse_monitor();
        a.config.free_layout = s.get_free_layout();
        a.config.orientation = if s.get_vertical() { "vertical" } else { "horizontal" }.into();
        a.config.widgets_first = s.get_widgets_first();
        a.config.widget_size = s.get_widget_size().to_string();
        a.config.privacy_mode = s.get_privacy();
        a.config.one_desktop = s.get_one_desktop();
        a.config.search_mode = s.get_search_mode().to_string();
        let items = s.get_workspaces();
        a.config.workspaces = items
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let name = w.name.trim();
                config::Workspace {
                    name: if name.is_empty() { format!("Workspace {}", i + 1) } else { name.to_string() },
                    apps: w.apps.iter().map(|x| x.id.to_string()).collect(),
                    daily: w.daily,
                }
            })
            .collect();
        let privacy_apps = s.get_privacy_apps();
        for i in 0..privacy_apps.row_count() {
            if let Some(p) = privacy_apps.row_data(i) {
                a.config.set_private(&p.name, p.on);
            }
        }
        let f = s.get_flags();
        use layout::Widget;
        for (w, on) in [(Widget::Notes, f.notes), (Widget::Music, f.music), (Widget::Timer, f.timer), (Widget::Weather, f.weather), (Widget::Calendar, f.calendar), (Widget::Battery, f.battery), (Widget::System, f.system)] {
            a.config.set_widget(w, on);
        }
        let city = s.get_city().trim().to_string();
        let unit = s.get_fahrenheit();
        if city != a.config.weather_city || unit != a.config.weather_fahrenheit {
            a.config.weather_city = city;
            a.config.weather_fahrenheit = unit;
            a.config.weather_latitude = None; // look the city up again
            a.config.weather_longitude = None;
            a.weather_at = None;
        }
        a.config.accent_color = config::to_hex(s.get_accent());
        a.config.theme = s.get_theme().to_string();
        if let Some(t) = &a.tray {
            let _ = t.icon.set_tooltip(Some(tooltip(&hotkey)));
        }
        a.config.save()
    };
    apply_look(app);
    widget_ui::settings_changed(app);
    win::set_startup(s.get_startup());
    if let Some(t) = &app.borrow().tray {
        t.startup.set_checked(win::startup_enabled());
    }

    match result {
        Ok(()) => {
            s.set_status(format!("Saved. Press {hotkey} to try it.").into());
            s.set_status_error(false);
        }
        Err(e) => {
            s.set_status(format!("Couldn't save: {e}").into());
            s.set_status_error(true);
        }
    }
}

/// Apply the theme and accent colour to every window.
fn apply_look(app: &Shared) {
    let mut a = app.borrow_mut();
    a.theme = themes::find(&a.config.theme);
    win::set_backdrop_kind(a.theme.backdrop);
    let (ui_theme, accent) = (a.theme.to_ui(), a.config.accent());
    a.ui.set_theme(ui_theme.clone());
    a.ui.set_accent(accent);
    if let Some(p) = &a.picker {
        p.set_theme(ui_theme.clone());
        p.set_accent(accent);
    }
    if let Some(s) = &a.settings {
        s.set_look(a.theme.to_ui());
    }
    if let Some(v) = &a.stack_view {
        v.set_theme(ui_theme);
        v.set_accent(accent);
    }
    let (dark, border) = (a.theme.dark, a.theme.border_bgr());
    for h in [a.hwnd, a.picker_hwnd, a.stack_hwnd] {
        if h != 0 {
            win::set_border(h, dark, border);
        }
    }
    free::apply_look(&a);
    a.popup = None; // made again with the new colours when next needed
}
