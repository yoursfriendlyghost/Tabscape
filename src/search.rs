//! Search beyond the open windows: the apps you can start and your files, shown in place of
//! the widgets while you type. Where the keyboard is (windows / apps / files), the actions menu
//! (→) and looking inside folders (right-click) live here; src/overview.rs routes the keys.
//!
//! Prefixes: ">" apps only, "/" files only.

use std::path::{Path, PathBuf};

use crate::{apps, files};

/// Row and header heights of the results lists (ui/app.slint uses the same)
pub const ROW: f32 = 44.0;
pub const HEADER: f32 = 34.0;
/// Most rows a folder's contents menu shows at once
pub const MENU_ROWS: usize = 10;
/// Files found at first, and how many more each time you scroll near the end
const FIRST_LOAD: usize = 40;
const MORE: usize = 60;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Section {
    #[default]
    Windows,
    Apps,
    Files,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Only {
    #[default]
    All,
    Apps,
    Files,
    /// A keyword command ("kill ...", "= ...")
    Command,
}

#[derive(Clone)]
pub enum Item {
    App(apps::App),
    File(files::Hit),
    Cmd(crate::commands::Row),
    /// An open window (and the tab of it that matched, if it was a tab)
    Win(crate::win::WinInfo, Option<String>),
}

/// One level of looking inside a folder
pub struct Level {
    pub dir: PathBuf,
    pub items: Vec<files::Hit>,
    pub sel: usize,
}

#[derive(Default)]
pub struct State {
    pub section: Section,
    pub index: usize,
    /// The left list is: system actions / Settings pages that match, then open windows, then apps
    pub sys: Vec<crate::commands::Row>,
    pub wins: Vec<(crate::win::WinInfo, Option<String>)>,
    /// The windows' icons (same order)
    pub win_icons: Vec<slint::Image>,
    pub apps: Vec<apps::App>,
    /// How many pinned apps lead `apps`: they go above everything else in the left list
    pub top: usize,
    /// Pinned / hidden app ids (from the settings, for programs the file search finds)
    pinned_apps: Vec<String>,
    hidden_apps: Vec<String>,
    pub files: Vec<files::Hit>,
    /// Files and folders pinned to the top of FILES
    pub pinned_files: Vec<std::path::PathBuf>,
    /// How many files match in all (more than are shown)
    pub files_total: usize,
    /// The files came from Everything (not our own index)
    pub everything: bool,
    /// Rows that fit in each list, and the first row shown in each: [apps, files]
    pub rows: usize,
    pub scroll: [usize; 2],
    /// Files are looked for on a background thread (typing never waits for them): which search
    /// that was, and whether an answer is still to come
    pub gen: u64,
    pub pending: bool,
    pub only: Only,
    /// The search text without its prefix, lower case
    pub text: String,
    /// Actions menu open: which one is highlighted
    pub menu: Option<usize>,
    /// Looking inside folders (deepest last); empty = not
    pub browse: Vec<Level>,
    /// A short message for the hint line ("Path copied") and when it was set
    pub note: Option<(String, std::time::Instant)>,
    /// A keyword command's rows (shown in the files list's place)
    pub cmd: Option<crate::commands::Command>,
    /// A risky command (shut down...) waiting for a second Enter: its row
    pub armed: Option<usize>,
}

/// What can be done with a result
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Open,
    Admin,
    OpenWith,
    Location,
    Terminal,
    CopyPath,
    CopyFile,
    Properties,
    Pin,
    Unpin,
    Hide,
    CloseWindow,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Act::Open => "Open",
            Act::Admin => "Run as administrator",
            Act::OpenWith => "Open with…",
            Act::Location => "Open containing folder",
            Act::Terminal => "Open in Terminal",
            Act::CopyPath => "Copy path",
            Act::CopyFile => "Copy file",
            Act::Properties => "Properties",
            Act::Pin => "Pin to the top",
            Act::Unpin => "Unpin",
            Act::Hide => "Hide from search",
            Act::CloseWindow => "Close window",
        }
    }
}

/// ">spo" → (Apps, "spo"); "/notes" → (Files, "notes")
pub fn parse(query: &str) -> (Only, String) {
    if let Some((_, rest)) = crate::commands::detect(query) {
        return (Only::Command, rest.to_lowercase());
    }
    let q = query.trim_start();
    let (only, rest) = match q.chars().next() {
        Some('>') => (Only::Apps, &q[1..]),
        Some('/') => (Only::Files, &q[1..]),
        _ => (Only::All, q),
    };
    (only, rest.trim().to_lowercase())
}

impl State {
    pub fn clear(&mut self) {
        *self = State::default();
    }

    /// The search text changed: find apps and files again (keeps the place if it can).
    pub fn update(
        &mut self,
        query: &str,
        apps: &apps::Shared,
        index: &files::Shared,
        rows: usize,
        pinned: &[String],
        pinned_files: &[String],
        hidden: &[String],
        uses: &std::collections::HashMap<String, u32>,
    ) {
        self.pinned_files = pinned_files.iter().map(std::path::PathBuf::from).collect();
        self.pinned_apps = pinned.to_vec();
        self.hidden_apps = hidden.to_vec();
        self.top = 0;
        let (only, text) = parse(query);
        self.only = only;
        self.text = text.clone();
        self.menu = None;
        self.browse.clear();
        self.armed = None;
        let rows = rows.max(1);
        self.rows = rows;
        self.scroll = [0, 0];
        self.cmd = crate::commands::detect(query).map(|(kind, rest)| crate::commands::build_with(kind, &rest, FIRST_LOAD * 4, Some(index)));
        if let Some(c) = self.cmd.as_mut() {
            if c.kind == crate::commands::Kind::Unhide {
                let list = apps.lock().unwrap_or_else(|e| e.into_inner());
                c.rows = hidden
                    .iter()
                    .filter(|id| text.is_empty() || id.to_lowercase().contains(&text) || list.list.iter().any(|a| &a.parsing == *id && a.lower.contains(&text)))
                    .map(|id| crate::commands::Row {
                        glyph: None,
                        name: list.list.iter().find(|a| &a.parsing == id).map_or_else(|| id.clone(), |a| a.name.clone()),
                        detail: "hidden from search".into(),
                        icon: None,
                        act: crate::commands::Do::Unhide(id.clone()),
                    })
                    .collect();
            }
        }
        if let Some(c) = self.cmd.as_mut() {
            if c.kind == crate::commands::Kind::Tabs {
                let mut rows = Vec::new();
                for (_, list) in crate::tabs::snapshot() {
                    for t in list {
                        if text.is_empty() || t.to_lowercase().contains(&text) {
                            rows.push(crate::commands::Row { name: t, detail: "tab".into(), glyph: None, icon: None, act: crate::commands::Do::Nothing });
                        }
                    }
                }
                if rows.is_empty() {
                    rows.push(crate::commands::Row {
                        glyph: None,
                        name: "No tabs found".into(),
                        detail: "open the panel with a browser or Explorer window open, then type \"tabs\" again".into(),
                        icon: None,
                        act: crate::commands::Do::Nothing,
                    });
                }
                c.rows = rows;
            }
        }
        self.sys = if only == Only::All && self.cmd.is_none() { crate::commands::auto(&text) } else { Vec::new() };
        if let Some(c) = &self.cmd {
            self.apps.clear();
            self.wins.clear();
            self.files.clear();
            self.section = Section::Files;
            self.index = self.index.min(c.rows.len().saturating_sub(1));
            self.keep_visible();
            return;
        }
        // every matching app (there are only a few hundred apps); files a page at a time
        let used = |a: &apps::App| uses.get(&a.parsing).copied().unwrap_or(0);
        self.apps = if only == Only::Apps && text.is_empty() {
            // ">" alone: your pinned apps, then the ones you start most
            let mut most: Vec<(&String, &u32)> = uses.iter().filter(|(id, _)| !pinned.contains(id)).collect();
            most.sort_by(|a, b| b.1.cmp(a.1));
            let ids: Vec<String> = pinned.iter().cloned().chain(most.into_iter().take(12).map(|(id, _)| id.clone())).collect();
            apps::by_ids(apps, &ids)
        } else if text.is_empty() || only == Only::Files {
            Vec::new()
        } else {
            let mut list = apps::search(apps, &text, 500);
            // pinned first; then how well the name matches; then the ones you use most
            list.sort_by_key(|a| {
                let (r, s) = apps::rank(&a.lower, &text).unwrap_or((9, 0));
                let s = -s;
                (!pinned.contains(&a.parsing), r, s, std::cmp::Reverse(used(a)), a.lower.len())
            });
            list
        };
        // hidden apps never show
        self.apps.retain(|a| !hidden.contains(&a.parsing));
        for a in &mut self.apps {
            a.pinned = pinned.contains(&a.parsing);
        }
        // a pinned app that matches goes above windows, system actions and Settings pages,
        // and the highlight starts on it
        if only == Only::All && !text.is_empty() {
            self.top = self.apps.iter().take_while(|a| a.pinned).count();
            if self.top > 0 {
                self.section = Section::Apps;
                self.index = 0;
            }
        }
        self.gen += 1;
        if only == Only::Files && text.is_empty() {
            // "/" alone: your pinned files, then the ones you opened lately
            self.files.clear();
            self.files_total = 0;
            self.pending = false;
            self.pin_files();
            for h in files::recent_cached() {
                if !self.files.iter().any(|f| f.path == h.path) {
                    self.files.push(h);
                }
            }
            self.files_total = self.files.len();
        } else if text.is_empty() || only == Only::Apps {
            self.files.clear();
            self.files_total = 0;
            self.pending = false;
        } else {
            // the last search's files stay until the new ones arrive (no flicker while typing)
            self.pending = true;
            find_files(Job { gen: self.gen, text: text.clone(), max: FIRST_LOAD, append: false }, index);
            self.pin_files();
        }
        self.index = self.index.min(self.len(self.section).saturating_sub(1));
        self.keep_visible();
    }

    /// Files found (on the background thread) arrived. False if they're for an older search.
    pub fn files_found(&mut self, job: &Job, hits: Vec<files::Hit>, total: usize, everything: bool) -> bool {
        if job.gen != self.gen {
            return false;
        }
        self.pending = false;
        self.everything = everything;
        self.files_total = total;
        if job.append {
            for h in hits {
                if !self.files.iter().any(|f| f.path == h.path) {
                    self.files.push(h);
                }
            }
        } else {
            self.files = hits;
        }
        self.pin_files();
        self.add_found_programs();
        if self.section == Section::Files && !job.append {
            self.index = self.index.min(self.files.len().saturating_sub(1));
        }
        self.keep_visible();
        true
    }

    /// Programs (.exe) the file search found that the apps list doesn't have: show them as apps
    /// too (pinned ones with the other pinned apps, at the top). A program shown as an app is
    /// taken out of FILES, so it isn't listed twice.
    fn add_found_programs(&mut self) {
        if self.only != Only::All {
            return;
        }
        const SKIP: &[&str] = &["unins", "setup", "install", "update", "crashpad", "helper", "elevate"];
        let mut as_apps: Vec<PathBuf> = Vec::new();
        for f in &self.files {
            if f.dir || !f.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                continue;
            }
            let name = f.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let lower = name.to_lowercase();
            if SKIP.iter().any(|w| lower.contains(w)) {
                continue;
            }
            let id = f.path.display().to_string();
            if self.hidden_apps.contains(&id) {
                continue;
            }
            let same = |a: &apps::App| {
                a.lower == lower
                    || a.parsing.eq_ignore_ascii_case(&id)
                    || a.path.as_ref().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(f.path.as_os_str()))
            };
            as_apps.push(f.path.clone());
            if self.apps.iter().any(same) {
                continue;
            }
            let pinned = self.pinned_apps.contains(&id);
            let app = apps::App { name, lower, parsing: id, path: Some(f.path.clone()), icon: None, pinned };
            if pinned {
                self.apps.insert(self.top, app);
                self.top += 1;
            } else {
                self.apps.push(app);
            }
        }
        let before = self.files.len();
        self.files.retain(|f| !as_apps.contains(&f.path) || self.pinned_files.contains(&f.path));
        self.files_total = self.files_total.saturating_sub(before - self.files.len());
    }

    /// Pinned files that match go first in FILES (whether the search found them or not).
    fn pin_files(&mut self) {
        let pins = &self.pinned_files;
        let before = self.files.len();
        self.files.retain(|f| !pins.contains(&f.path));
        let removed = before - self.files.len();
        let text = &self.text;
        let mine: Vec<files::Hit> = pins
            .iter()
            .filter_map(|p| {
                let name = p.file_name()?.to_string_lossy().to_string();
                (text.is_empty() || name.to_lowercase().contains(text.as_str())).then_some(())?;
                let meta = std::fs::metadata(p).ok()?;
                Some(files::Hit { name, path: p.clone(), dir: meta.is_dir(), pinned: true })
            })
            .collect();
        self.files_total = (self.files_total + mine.len()).saturating_sub(removed).max(self.files.len() + mine.len());
        self.files.splice(0..0, mine);
    }

    /// Scrolled near the end of the files that are loaded: load more (they're added at the
    /// end, so nothing already on screen moves).
    pub fn fill(&mut self, index: &files::Shared) {
        if self.cmd.is_some() || self.pending || self.files.len() >= self.files_total || self.text.is_empty() {
            return;
        }
        let shown_to = self.scroll[1] + self.rows + 5;
        let at = if self.section == Section::Files { self.index + 5 } else { 0 };
        if shown_to.max(at) < self.files.len() {
            return;
        }
        self.pending = true;
        find_files(Job { gen: self.gen, text: self.text.clone(), max: self.files.len() + MORE, append: true }, index);
    }

    /// Scroll so the highlighted row is in view.
    pub fn keep_visible(&mut self) {
        let k = match self.section {
            Section::Apps => 0,
            Section::Files => 1,
            Section::Windows => return,
        };
        let rows = self.rows.max(1);
        if self.index < self.scroll[k] {
            self.scroll[k] = self.index;
        } else if self.index >= self.scroll[k] + rows {
            self.scroll[k] = self.index + 1 - rows;
        }
    }

    /// The mouse wheel over a list: 0 apps, 1 files; `lines` up (-) or down (+).
    pub fn wheel(&mut self, list: usize, lines: i32, index: &files::Shared) {
        let len = if list == 0 { self.len(Section::Apps) } else { self.len(Section::Files) };
        let max = len.saturating_sub(self.rows);
        self.scroll[list] = (self.scroll[list] as i32 + lines).clamp(0, max as i32) as usize;
        if list == 1 {
            self.fill(index);
        }
    }

    /// Which rows of a list are on screen: (first, how many)
    pub fn window(&self, list: usize) -> (usize, usize) {
        let len = if list == 0 { self.len(Section::Apps) } else { self.len(Section::Files) };
        let first = self.scroll[list].min(len.saturating_sub(1));
        (first, self.rows.min(len - first.min(len)))
    }

    /// The open windows that match (set by src/overview.rs, which knows the windows)
    pub fn set_windows(&mut self, wins: Vec<(crate::win::WinInfo, Option<String>)>, icons: Vec<slint::Image>) {
        let off = self.cmd.is_some() || self.only != Only::All;
        self.wins = if off { Vec::new() } else { wins };
        self.win_icons = if off { Vec::new() } else { icons };
        self.index = self.index.min(self.len(self.section).saturating_sub(1));
    }

    /// Row `i` of the left list
    /// (pinned apps that match, system actions / Settings pages, windows, the other apps)
    pub fn left(&self, i: usize) -> Option<Item> {
        if i < self.top {
            return self.apps.get(i).cloned().map(Item::App);
        }
        let i = i - self.top;
        if let Some(r) = self.sys.get(i) {
            return Some(Item::Cmd(r.clone()));
        }
        let i = i - self.sys.len();
        if let Some((w, tab)) = self.wins.get(i) {
            return Some(Item::Win(w.clone(), tab.clone()));
        }
        self.apps.get(self.top + i - self.wins.len()).cloned().map(Item::App)
    }

    /// Which window row `i` of the left list is (for its icon)
    pub fn win_at(&self, i: usize) -> usize {
        i.saturating_sub(self.top + self.sys.len())
    }

    pub fn len(&self, s: Section) -> usize {
        match s {
            Section::Windows => 0,
            Section::Apps => self.sys.len() + self.wins.len() + self.apps.len(),
            Section::Files => match &self.cmd {
                Some(c) => c.rows.len(),
                None => self.files.len(),
            },
        }
    }

    /// Put the keyboard on the first section that has something (after a new search).
    /// `windows`: some open window matches.
    pub fn settle(&mut self, windows: bool) {
        let here_ok = match self.section {
            Section::Windows => windows,
            s => self.len(s) > 0,
        };
        if here_ok {
            return;
        }
        let _ = windows; // (windows are in the left list now)
        self.index = 0;
        self.section = if self.len(Section::Apps) > 0 {
            Section::Apps
        } else if self.len(Section::Files) > 0 {
            Section::Files
        } else {
            Section::Apps
        };
    }

    /// The highlighted result (in a folder's contents, the highlighted item there).
    pub fn current(&self) -> Option<Item> {
        if let Some(l) = self.browse.last() {
            return l.items.get(l.sel).cloned().map(Item::File);
        }
        self.current_unmenued()
    }

    /// Move down (+1) / up (-1) through apps then files. Returns false at the top, so the
    /// caller can go back to the windows.
    pub fn step(&mut self, dir: i32) -> bool {
        if let Some(l) = self.browse.last_mut() {
            let n = l.items.len();
            if n > 0 {
                l.sel = (l.sel as i32 + dir).rem_euclid(n as i32) as usize;
            }
            return true;
        }
        if let Some(m) = self.menu {
            let n = actions(&self.current_unmenued()).len();
            if n > 0 {
                self.menu = Some((m as i32 + dir).rem_euclid(n as i32) as usize);
            }
            return true;
        }
        let order = [Section::Apps, Section::Files];
        let mut sec = self.section;
        let mut i = self.index as i32 + dir;
        if sec == Section::Windows {
            if dir < 0 {
                return false;
            }
            sec = Section::Apps;
            i = 0;
        }
        loop {
            let n = self.len(sec) as i32;
            if i >= 0 && i < n {
                self.section = sec;
                self.index = i as usize;
                return true;
            }
            let pos = order.iter().position(|s| *s == sec).unwrap_or(0) as i32;
            if i < 0 {
                if pos == 0 {
                    return false; // above the first app
                }
                sec = order[(pos - 1) as usize];
                i = self.len(sec) as i32 - 1;
                if i < 0 {
                    return false;
                }
            } else {
                if pos as usize + 1 >= order.len() {
                    return true; // stay on the last one
                }
                sec = order[(pos + 1) as usize];
                i = 0;
            }
        }
    }

    /// Tab: the left list ↔ files
    pub fn next_section(&mut self, windows: bool) {
        let _ = windows;
        let cycle = [Section::Apps, Section::Files];
        let mut at = cycle.iter().position(|s| *s == self.section).unwrap_or(1);
        for _ in 0..2 {
            at = (at + 1) % 2;
            let s = cycle[at];
            let ok = self.len(s) > 0;
            if ok {
                self.section = s;
                self.index = 0;
                return;
            }
        }
    }

    fn current_unmenued(&self) -> Option<Item> {
        if let Some(c) = &self.cmd {
            return c.rows.get(self.index).cloned().map(Item::Cmd);
        }
        match self.section {
            Section::Windows => None,
            Section::Apps => self.left(self.index),
            Section::Files => self.files.get(self.index).cloned().map(Item::File),
        }
    }

    /// → : open the actions menu on the highlighted result.
    pub fn open_menu(&mut self) -> bool {
        if self.section == Section::Windows || actions(&self.current_unmenued()).is_empty() {
            return false;
        }
        self.menu = Some(0);
        true
    }

    /// Look inside a folder (right-click, or → on a folder inside one).
    pub fn browse_into(&mut self, dir: &Path) {
        self.menu = None;
        let items = files::list_folder(dir, 500);
        self.browse.push(Level { dir: dir.to_path_buf(), items, sel: 0 });
    }

    /// ← / Esc: close the innermost thing that's open. False if nothing was.
    pub fn back(&mut self) -> bool {
        if self.browse.pop().is_some() {
            return true;
        }
        self.menu.take().is_some()
    }

    /// The actions for what the menu is open on
    pub fn menu_actions(&self) -> Vec<Act> {
        actions(&self.current_unmenued())
    }
}

/// What each kind of result offers, in menu order (Alt+1, Alt+2...).
pub fn actions(item: &Option<Item>) -> Vec<Act> {
    match item {
        None => Vec::new(),
        Some(Item::App(a)) => {
            let mut v = vec![Act::Open, Act::Admin];
            if a.path.is_some() {
                v.extend([Act::Location, Act::CopyPath]);
            }
            v.push(if a.pinned { Act::Unpin } else { Act::Pin });
            v.push(Act::Hide);
            v
        }
        Some(Item::File(f)) => {
            let pin = if f.pinned { Act::Unpin } else { Act::Pin };
            if f.dir {
                vec![Act::Open, Act::Terminal, Act::CopyPath, Act::CopyFile, pin, Act::Properties]
            } else if crate::win::is_program(&f.path.display().to_string()) {
                vec![Act::Open, Act::Admin, Act::Location, Act::CopyPath, Act::CopyFile, pin, Act::Properties]
            } else {
                vec![Act::Open, Act::OpenWith, Act::Location, Act::CopyPath, Act::CopyFile, pin, Act::Properties]
            }
        }
        Some(Item::Cmd(_)) => Vec::new(),
        Some(Item::Win(..)) => vec![Act::Open, Act::CloseWindow],
    }
}

/// Do it. Returns true if the overview should close (something opened).
pub fn run(item: &Item, act: Act) -> bool {
    match item {
        Item::Cmd(_) | Item::Win(..) => return false, // src/overview.rs runs those
        Item::App(a) => match act {
            Act::Open => apps::launch(a, false),
            Act::Admin => apps::launch(a, true),
            Act::Location => {
                if let Some(p) = &a.path {
                    crate::win::show_in_folder(&p.display().to_string());
                }
            }
            Act::CopyPath => {
                if let Some(p) = &a.path {
                    crate::win::copy_text(&p.display().to_string());
                }
                return false;
            }
            _ => return false,
        },
        Item::File(f) => {
            let p = f.path.display().to_string();
            match act {
                Act::Open if !f.dir && crate::win::is_program(&p) => crate::win::run_program(&p, false),
                Act::Open => crate::win::open_detached(&p),
                Act::Admin => crate::win::run_program(&p, true),
                Act::OpenWith => crate::win::open_with(&p),
                Act::Location => crate::win::show_in_folder(&p),
                Act::Terminal => crate::win::open_terminal(&p),
                Act::CopyPath => {
                    crate::win::copy_text(&p);
                    return false;
                }
                Act::CopyFile => {
                    crate::win::copy_files(&[p]);
                    return false;
                }
                Act::Properties => crate::win::properties(&p),
                Act::Pin | Act::Unpin | Act::Hide | Act::CloseWindow => return false,
            }
        }
    }
    true
}

/// "C:\Users\me\Documents\IIC" → "Documents\IIC"
pub fn short_folder(path: &Path) -> String {
    let parent = path.parent().unwrap_or(path);
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        if let Ok(rest) = parent.strip_prefix(&home) {
            let r = rest.display().to_string();
            return if r.is_empty() { "Home".into() } else { r };
        }
    }
    parent.display().to_string()
}

/// Split a name around the first place the search text is: (before, match, after).
pub fn split_hit(name: &str, text: &str) -> (String, String, String) {
    let word = text.split_whitespace().next().unwrap_or("");
    let lower = name.to_lowercase();
    if word.is_empty() || lower.len() != name.len() {
        return (name.into(), String::new(), String::new());
    }
    // prefer the start of a word
    let at = lower
        .match_indices(word)
        .map(|(i, _)| i)
        .find(|&i| i == 0 || !lower[..i].chars().last().is_some_and(char::is_alphanumeric))
        .or_else(|| lower.find(word));
    match at {
        Some(i) if name.is_char_boundary(i) && name.is_char_boundary(i + word.len()) => {
            (name[..i].into(), name[i..i + word.len()].into(), name[i + word.len()..].into())
        }
        _ => (name.into(), String::new(), String::new()),
    }
}

// ---------- looking for files in the background ----------

/// One file search: for which search (gen), what, how many, and whether it adds to the list
#[derive(Clone)]
pub struct Job {
    pub gen: u64,
    pub text: String,
    pub max: usize,
    pub append: bool,
}

static FILE_WORKER: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<(Job, files::Shared)>>> = std::sync::OnceLock::new();

/// Ask the background thread for files. While you type, only the newest search is run.
fn find_files(job: Job, index: &files::Shared) {
    let worker = FILE_WORKER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(Job, files::Shared)>();
        std::thread::Builder::new()
            .name("file search".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    // skip searches that were typed over in the meantime
                    while let Ok(newer) = rx.try_recv() {
                        next = newer;
                    }
                    let (job, index) = next;
                    let (hits, total, everything) = match crate::everything::search(&job.text, job.max) {
                        Some((h, t)) => (h, t, true),
                        None => {
                            let (h, t) = files::search(&index, &job.text, job.max);
                            (h, t, false)
                        }
                    };
                    crate::post(move |app| crate::overview::files_found(app, job, hits, total, everything));
                }
            })
            .ok();
        std::sync::Mutex::new(tx)
    });
    if let Ok(tx) = worker.lock() {
        let _ = tx.send((job, index.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str) -> files::Hit {
        let path = PathBuf::from(path);
        files::Hit { name: path.file_name().unwrap().to_string_lossy().into(), path, dir: false, pinned: false }
    }

    #[test]
    fn found_program_is_an_app_not_a_file() {
        let mut s = State::default();
        s.files = vec![hit(r"C:\Apps\Cirno\CirnoV2.exe"), hit(r"C:\Apps\Cirno\readme.txt"), hit(r"C:\Apps\Cirno\setup.exe")];
        s.files_total = 3;
        s.add_found_programs();
        assert_eq!(s.apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["CirnoV2"]);
        // the program is only on the app side; the installer stays a file
        let left: Vec<String> = s.files.iter().map(|f| f.name.clone()).collect();
        assert_eq!(left, ["readme.txt", "setup.exe"]);
        assert_eq!(s.files_total, 2);
    }
}
