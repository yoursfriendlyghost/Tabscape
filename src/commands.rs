//! Search keywords: a word at the start of the search turns it into a command.
//!
//!   kill discord   end an app (all of its processes at once)
//!   = 12*(3+4)     calculator (Enter copies the answer)
//!   g / yt ...     search Google / YouTube
//!   run cmd        run a command (Shift+Enter: as administrator)
//!   sys            lock, sleep, restart, shut down, sign out, empty the Recycle Bin, Task Manager
//!   set wifi       open a page of Windows Settings
//!   note ...       add to the Notes widget
//!   timer 10       start the Timer widget (10 = minutes; also 90s, 1h, 1:30)
//!   ws work        open a workspace (its apps) on a new desktop
//!   save work      save the apps on this desktop as a workspace

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Kill,
    Calc,
    Google,
    YouTube,
    Run,
    Set,
    Note,
    Timer,
    /// What the file index covers, and "Rebuild now"
    Index,
    /// Apps hidden from search (Enter shows one again); rows filled in by src/search.rs
    Unhide,
    /// The browser / Explorer tabs search knows about; rows filled in by src/search.rs
    Tabs,
    /// Workspaces to open; rows filled in by src/overview.rs
    Workspace,
    /// Save this desktop's apps as a workspace; row filled in by src/overview.rs
    Save,
}

const WORDS: &[(&str, Kind)] = &[
    ("kill", Kind::Kill),
    #[cfg(not(feature = "minimal"))]
    ("g", Kind::Google),
    #[cfg(not(feature = "minimal"))]
    ("yt", Kind::YouTube),
    ("run", Kind::Run),
    ("set", Kind::Set),
    ("sys", Kind::Set),
    #[cfg(not(feature = "minimal"))]
    ("note", Kind::Note),
    #[cfg(not(feature = "minimal"))]
    ("timer", Kind::Timer),
    #[cfg(not(feature = "minimal"))]
    ("index", Kind::Index),
    ("unhide", Kind::Unhide),
    ("tabs", Kind::Tabs),
    ("ws", Kind::Workspace),
    ("save", Kind::Save),
];

#[derive(Clone, Debug)]
pub enum Do {
    Kill { name: String, pids: Vec<u32> },
    Copy(String),
    Open(String),
    Run { exe: String, args: String },
    Sys(Sys),
    Note(String),
    Timer(u64),
    RebuildIndex,
    Unhide(String),
    /// Tabscape's own Settings window
    OpenSettings,
    /// Start these apps (ids or exe paths) on a new desktop
    /// name, app ids
    OpenWorkspace(String, Vec<String>),
    /// Store these apps as the workspace with this name
    SaveWorkspace { name: String, apps: Vec<String> },
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sys {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
    EmptyBin,
    TaskManager,
}

impl Sys {
    /// Asks for a second Enter first
    pub fn risky(self) -> bool {
        matches!(self, Sys::Restart | Sys::Shutdown | Sys::SignOut | Sys::EmptyBin)
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    pub detail: String,
    /// An icon from Windows' icon font (Segoe Fluent Icons / MDL2), when there's no file icon
    pub glyph: Option<&'static str>,
    /// A file whose icon to show (an .exe for kill / run)
    pub icon: Option<PathBuf>,
    pub act: Do,
}

pub struct Command {
    pub kind: Kind,
    pub heading: String,
    pub rows: Vec<Row>,
}

/// Is the search a command? ("kill disc" → Kill, "disc")
pub fn detect(query: &str) -> Option<(Kind, String)> {
    let q = query.trim_start();
    if let Some(rest) = q.strip_prefix('=') {
        return Some((Kind::Calc, rest.trim().to_string()));
    }
    let lower = q.to_lowercase();
    for (word, kind) in WORDS {
        if lower == *word {
            return Some((*kind, String::new()));
        }
        if lower.starts_with(word) && lower[word.len()..].starts_with(' ') {
            return Some((*kind, q[word.len()..].trim().to_string()));
        }
    }
    None
}

/// `index`: the file index, for the "index" keyword
pub fn build_with(kind: Kind, rest: &str, max: usize, index: Option<&crate::files::Shared>) -> Command {
    let row = |name: String, detail: &str, act: Do| Row { name, detail: detail.into(), glyph: None, icon: None, act };
    let (heading, rows) = match kind {
        Kind::Kill => ("END AN APP  ·  Enter ends all of its processes".into(), kill_rows(rest, max)),
        Kind::Calc => {
            let r = if rest.is_empty() {
                row("Type a sum: 12*(3+4), 2^10, sqrt(2), 15% of 80".into(), "", Do::Nothing)
            } else {
                match calc(rest) {
                    Some(v) => {
                        let s = format_number(v);
                        row(format!("= {s}"), &format!("{rest}   ·   Enter copies it"), Do::Copy(s))
                    }
                    None => row("…".into(), "Not a sum (yet)", Do::Nothing),
                }
            };
            ("CALCULATOR".into(), vec![r])
        }
        Kind::Google | Kind::YouTube => {
            let (site, url) = if kind == Kind::Google {
                ("Google", "https://www.google.com/search?q=")
            } else {
                ("YouTube", "https://www.youtube.com/results?search_query=")
            };
            let r = if rest.is_empty() {
                row(format!("Search {site} for…"), "type what to look for", Do::Nothing)
            } else {
                Row { icon: Some(PathBuf::from("page.html")), ..row(format!("{rest}"), &format!("Search {site}"), Do::Open(format!("{url}{}", url_encode(rest)))) }
            };
            (format!("SEARCH {}", site.to_uppercase()), vec![r])
        }
        Kind::Run => {
            let r = if rest.is_empty() {
                row("Type a command: notepad, cmd, control, regedit…".into(), "", Do::Nothing)
            } else {
                let (exe, args) = split_command(rest);
                Row {
                    icon: Some(PathBuf::from(if exe.contains('.') { exe.clone() } else { format!("{exe}.exe") })),
                    ..row(rest.to_string(), "Enter runs it   ·   Shift+Enter as administrator", Do::Run { exe, args })
                }
            };
            ("RUN".into(), vec![r])
        }
        Kind::Set => {
            let q = rest.to_lowercase();
            let rows = SETTINGS
                .iter()
                .filter(|(n, keys, _, _)| q.is_empty() || n.to_lowercase().contains(&q) || keys.contains(&q.as_str()) || keys.iter().any(|k| k.starts_with(&q)))
                .take(max)
                .map(|(n, _, uri, g)| Row { glyph: Some(*g), ..row(n.to_string(), "Windows Settings", Do::Open(format!("ms-settings:{uri}"))) })
                .collect();
            ("SETTINGS".into(), rows)
        }
        Kind::Note => {
            let r = if rest.is_empty() {
                row("Type a note".into(), "it goes on the Notes widget", Do::Nothing)
            } else {
                row(rest.to_string(), "Enter adds it to Notes", Do::Note(rest.to_string()))
            };
            ("NOTE".into(), vec![r])
        }
        Kind::Index => {
            let mut rows = vec![row("Rebuild now".into(), "read every folder again (takes a while for big drives)", Do::RebuildIndex)];
            rows.push(row(
                if crate::everything::available() { "Everything: running - file search uses it".into() } else { "Everything: not running - using Tabscape's own index".into() },
                if crate::everything::available() { "whole PC, always up to date" } else { "install / start Everything (voidtools.com) for instant whole-PC search" },
                Do::Nothing,
            ));
            if let Some(index) = index {
                let b = index.read().unwrap_or_else(|e| e.into_inner());
                for (i, label) in ["Your folder", "Other drives"].iter().enumerate() {
                    let st = &b.status[i];
                    let when = match (st.building, st.built) {
                        (true, _) => "indexing now…".to_string(),
                        (false, Some(t)) => {
                            let ago = t.elapsed().map(|d| d.as_secs()).unwrap_or(0);
                            let ago = if ago < 90 { format!("{ago} s ago") } else if ago < 5400 { format!("{} min ago", ago / 60) } else { format!("{} h ago", ago / 3600) };
                            let took = st.took.map(|d| format!(" in {:.0} s", d.as_secs_f32().max(1.0))).unwrap_or_default();
                            format!("built {ago}{took}{}", if st.loaded_from_disk { " (saved copy)" } else { "" })
                        }
                        _ => "not built yet".into(),
                    };
                    let roots: Vec<String> = st.roots.iter().map(|r| r.display().to_string()).collect();
                    rows.push(row(
                        format!("{label}: {} files and folders", b.parts[i].len()),
                        &format!("{when}   ·   {}", if roots.is_empty() { "nothing to index".into() } else { roots.join(", ") }),
                        Do::Nothing,
                    ));
                }
            }
            ("FILE INDEX".into(), rows)
        }
        Kind::Unhide => ("HIDDEN APPS  ·  Enter shows one in search again".into(), Vec::new()),
        Kind::Tabs => ("TABS SEARCH CAN FIND  ·  read when the panel opens".into(), Vec::new()),
        Kind::Workspace => ("WORKSPACES  ·  Enter opens its apps on a new desktop".into(), Vec::new()),
        Kind::Save => (
            "SAVE A WORKSPACE".into(),
            if rest.is_empty() { vec![row("Type a name".into(), "the apps on this desktop are saved under it", Do::Nothing)] } else { Vec::new() },
        ),
        Kind::Timer => {
            let r = match parse_duration(rest) {
                Some(secs) => row(format!("Timer: {}", show_duration(secs)), "Enter starts it", Do::Timer(secs)),
                None => row("How long? 10 (minutes), 90s, 1h, 1:30".into(), "", Do::Nothing),
            };
            ("TIMER".into(), vec![r])
        }
    };
    Command { kind, heading, rows }
}

fn split_command(s: &str) -> (String, String) {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some((exe, args)) = rest.split_once('"') {
            return (exe.to_string(), args.trim().to_string());
        }
    }
    match s.split_once(' ') {
        Some((exe, args)) => (exe.to_string(), args.trim().to_string()),
        None => (s.to_string(), String::new()),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

const SETTINGS: &[(&str, &[&str], &str, &str)] = &[
    ("Display", &["screen", "brightness", "resolution", "scale", "monitor"], "display", "\u{E7F4}"),
    ("Night light", &["night", "blue light"], "nightlight", "\u{E706}"),
    ("Sound", &["audio", "volume", "speaker", "mic", "microphone"], "sound", "\u{E767}"),
    ("Bluetooth & devices", &["bluetooth", "bt", "devices", "pair"], "bluetooth", "\u{E702}"),
    ("Wi-Fi", &["wifi", "wireless", "network", "internet"], "network-wifi", "\u{E701}"),
    ("Network & internet", &["network", "ethernet", "vpn", "proxy"], "network", "\u{E968}"),
    ("Personalization", &["theme", "look"], "personalization", "\u{E771}"),
    ("Background", &["wallpaper", "background"], "personalization-background", "\u{E91B}"),
    ("Colors", &["dark", "light", "accent", "color", "mode"], "personalization-colors", "\u{E790}"),
    ("Taskbar", &["taskbar"], "taskbar", "\u{E7C4}"),
    ("Start menu", &["start"], "personalization-start", "\u{E8FC}"),
    ("Apps", &["apps", "uninstall", "programs"], "appsfeatures", "\u{E71D}"),
    ("Default apps", &["default", "browser"], "defaultapps", "\u{E71D}"),
    ("Startup apps", &["startup", "boot"], "startupapps", "\u{E7B5}"),
    ("Power & battery", &["power", "battery", "sleep"], "powersleep", "\u{E83F}"),
    ("Storage", &["disk", "space", "storage", "cleanup"], "storagesense", "\u{EDA2}"),
    ("Mouse", &["mouse", "cursor", "pointer"], "mousetouchpad", "\u{E962}"),
    ("Touchpad", &["touchpad", "trackpad"], "devices-touchpad", "\u{EFA5}"),
    ("Keyboard", &["keyboard", "typing"], "typing", "\u{E765}"),
    ("Printers & scanners", &["printer", "scanner", "print"], "printers", "\u{E749}"),
    ("Notifications", &["notifications", "alerts"], "notifications", "\u{EA8F}"),
    ("Focus / Do not disturb", &["focus", "dnd", "quiet"], "quiethours", "\u{E708}"),
    ("Date & time", &["date", "time", "clock", "timezone"], "dateandtime", "\u{E787}"),
    ("Language & region", &["language", "region"], "regionlanguage", "\u{E774}"),
    ("Accounts", &["account", "user", "sign in", "password"], "yourinfo", "\u{E77B}"),
    ("Privacy & security", &["privacy", "security", "camera", "location"], "privacy", "\u{EA18}"),
    ("Windows Update", &["update", "updates", "upgrade"], "windowsupdate", "\u{E895}"),
    ("Windows Security", &["defender", "antivirus", "virus"], "windowsdefender", "\u{EA18}"),
    ("Gaming", &["game", "gaming", "xbox", "game bar"], "gaming-gamebar", "\u{E7FC}"),
    ("Multitasking", &["snap", "multitasking", "desktops", "alt tab"], "multitasking", "\u{E7C4}"),
    ("About this PC", &["about", "pc name", "specs", "system"], "about", "\u{E946}"),
];

// ---------- timer ----------

/// "10" → 10 min, "90s", "1h", "1h30", "1:30" (min:sec), "25m"
pub fn parse_duration(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase().replace(' ', "");
    if s.is_empty() {
        return None;
    }
    if let Some((m, sec)) = s.split_once(':') {
        let (m, sec): (u64, u64) = (m.parse().ok()?, sec.parse().ok()?);
        return Some(m * 60 + sec).filter(|v| *v > 0);
    }
    let mut total = 0u64;
    let mut num = String::new();
    let mut any_unit = false;
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let n: f64 = num.parse().ok()?;
        num.clear();
        any_unit = true;
        total += match c {
            'h' => n * 3600.0,
            'm' => n * 60.0,
            's' => n,
            _ => return None,
        } as u64;
    }
    if !num.is_empty() {
        let n: f64 = num.parse().ok()?;
        // a bare number is minutes; after "1h" it's minutes too
        total += (n * 60.0) as u64;
    }
    let _ = any_unit;
    Some(total).filter(|v| *v > 0 && *v <= 24 * 3600)
}

pub fn show_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    if s > 0 {
        parts.push(format!("{s} s"));
    }
    parts.join(" ")
}

// ---------- calculator ----------

/// Work out a sum: + - * / ^ %, brackets, sqrt sin cos tan log ln abs round floor ceil,
/// pi and e, "x% of y".
pub fn calc(s: &str) -> Option<f64> {
    let s = s.to_lowercase().replace("×", "*").replace("÷", "/").replace(',', "");
    // "15% of 80"
    if let Some((a, b)) = s.split_once("% of") {
        return Some(calc(a)? / 100.0 * calc(b)?);
    }
    let mut p = Parser { s: s.as_bytes(), i: 0 };
    let v = p.expr()?;
    p.ws();
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c) = self.peek() {
            match c {
                b'+' => {
                    self.i += 1;
                    v += self.term()?;
                }
                b'-' => {
                    self.i += 1;
                    v -= self.term()?;
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    v *= self.power()?;
                }
                Some(b'/') => {
                    self.i += 1;
                    v /= self.power()?;
                }
                // "2(3+4)", "2pi"
                Some(c) if c == b'(' || c.is_ascii_alphabetic() => v *= self.power()?,
                _ => break,
            }
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let exp = self.power()?; // right to left
            return Some(base.powf(exp));
        }
        Some(base)
    }
    fn unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'-' => {
                self.i += 1;
                Some(-self.unary()?)
            }
            b'+' => {
                self.i += 1;
                self.unary()
            }
            _ => self.postfix(),
        }
    }
    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while self.peek() == Some(b'%') {
            self.i += 1;
            v /= 100.0;
        }
        Some(v)
    }
    fn atom(&mut self) -> Option<f64> {
        let c = self.peek()?;
        if c == b'(' {
            self.i += 1;
            let v = self.expr()?;
            if self.peek() == Some(b')') {
                self.i += 1;
            }
            return Some(v);
        }
        if c.is_ascii_digit() || c == b'.' {
            let start = self.i;
            while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
                self.i += 1;
            }
            let mut v: f64 = std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()?;
            // 1e6, 2k
            match self.s.get(self.i) {
                Some(b'k') if !self.s.get(self.i + 1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                    self.i += 1;
                    v *= 1e3;
                }
                _ => {}
            }
            return Some(v);
        }
        if c.is_ascii_alphabetic() {
            let start = self.i;
            while self.i < self.s.len() && self.s[self.i].is_ascii_alphabetic() {
                self.i += 1;
            }
            let name = std::str::from_utf8(&self.s[start..self.i]).ok()?;
            return match name {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                _ => {
                    let x = self.power()?;
                    Some(match name {
                        "sqrt" => x.sqrt(),
                        "sin" => x.to_radians().sin(),
                        "cos" => x.to_radians().cos(),
                        "tan" => x.to_radians().tan(),
                        "log" => x.log10(),
                        "ln" => x.ln(),
                        "abs" => x.abs(),
                        "round" => x.round(),
                        "floor" => x.floor(),
                        "ceil" => x.ceil(),
                        _ => return None,
                    })
                }
            };
        }
        None
    }
}

pub fn format_number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{:.10}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

// ---------- kill ----------

/// Apps you can end, one row per program (all its processes), biggest first.
fn kill_rows(filter: &str, max: usize) -> Vec<Row> {
    let q = filter.to_lowercase();
    let mut groups: Vec<(String, Vec<u32>, u64, Option<PathBuf>)> = Vec::new();
    for p in crate::procs::list() {
        let key = p.name.to_lowercase();
        if !q.is_empty() && !key.contains(&q) {
            continue;
        }
        match groups.iter_mut().find(|g| g.0.to_lowercase() == key) {
            Some(g) => {
                g.1.push(p.pid);
                g.2 += p.memory;
                if g.3.is_none() {
                    g.3 = p.path;
                }
            }
            None => groups.push((p.name, vec![p.pid], p.memory, p.path)),
        }
    }
    groups.sort_by(|a, b| b.2.cmp(&a.2));
    groups
        .into_iter()
        .take(max)
        .map(|(name, pids, mem, path)| {
            let shown = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(&name).to_string();
            let n = pids.len();
            Row {
                detail: format!(
                    "{} · {}",
                    if n == 1 { "1 process".to_string() } else { format!("{n} processes") },
                    show_memory(mem)
                ),
                name: shown.clone(),
                glyph: None,
                icon: path,
                act: Do::Kill { name: shown, pids },
            }
        })
        .collect()
}

fn show_memory(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums() {
        assert_eq!(calc("12*(3+4)"), Some(84.0));
        assert_eq!(calc("2^10"), Some(1024.0));
        assert_eq!(calc("-3 + 5"), Some(2.0));
        assert_eq!(calc("15% of 80"), Some(12.0));
        assert_eq!(calc("2(3+4)"), Some(14.0));
        assert_eq!(calc("sqrt(16)"), Some(4.0));
        assert_eq!(calc("2^3^2"), Some(512.0));
        assert_eq!(calc("10/4"), Some(2.5));
        assert_eq!(calc("2pi").map(|v| (v * 1000.0).round()), Some(6283.0));
        assert_eq!(calc("3 +"), None);
        assert_eq!(calc("hello"), None);
        assert_eq!(format_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("10"), Some(600));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("1h30"), Some(5400));
        assert_eq!(parse_duration("1:30"), Some(90));
        assert_eq!(parse_duration("25m"), Some(1500));
        assert_eq!(parse_duration("abc"), None);
    }

    #[test]
    fn keywords() {
        assert_eq!(detect("kill disc").map(|d| d.0), Some(Kind::Kill));
        assert_eq!(detect("killer").map(|d| d.0), None);
        assert_eq!(detect("=2+2").map(|d| d.1), Some("2+2".into()));
        assert_eq!(detect("sys").map(|d| d.0), Some(Kind::Set));
        assert_eq!(detect("google").map(|d| d.0), None);
        assert_eq!(detect("ws Work").map(|d| (d.0, d.1)), Some((Kind::Workspace, "Work".into())));
        assert_eq!(detect("save my set").map(|d| (d.0, d.1)), Some((Kind::Save, "my set".into())));
        assert_eq!(detect("wsx").map(|d| d.0), None);
        assert_eq!(build_with(Kind::Save, "", 5, None).rows[0].name, "Type a name");
    }
}

/// Without a keyword: system actions and Settings pages whose name (or a word people use for
/// them) starts with what was typed ("res" → Restart, "wif" → Wi-Fi, "blue" → Bluetooth).
pub fn auto(q: &str) -> Vec<Row> {
    let q = q.trim().to_lowercase();
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let starts = |text: &str| text.split(|c: char| !c.is_alphanumeric()).any(|w| !w.is_empty() && w.starts_with(&q)) || text.starts_with(&q);
    let mut out = Vec::new();
    if ["settings", "preferences", "options", "tabscape", "overview"].iter().any(|w| w.starts_with(&q)) && q.chars().count() >= 3 {
        out.push(Row {
            name: "Tabscape settings".into(),
            detail: "theme, widgets, shortcut, layout".into(),
            glyph: Some("\u{E713}"),
            icon: None,
            act: Do::OpenSettings,
        });
    }
    const SYSTEM: &[(Sys, &str, &[&str], &str, &str)] = &[
        (Sys::Restart, "Restart", &["reboot"], "restart now (Enter twice)", "\u{E777}"),
        (Sys::Shutdown, "Shut down", &["shutdown", "power off", "turn off"], "shut down now (Enter twice)", "\u{E7E8}"),
        (Sys::Sleep, "Sleep", &["suspend"], "put the PC to sleep", "\u{E708}"),
        (Sys::Lock, "Lock", &["lock screen"], "lock the PC", "\u{E72E}"),
        (Sys::SignOut, "Sign out", &["log out", "logout", "log off"], "sign out of Windows (Enter twice)", "\u{E748}"),
        (Sys::EmptyBin, "Empty Recycle Bin", &["recycle", "trash", "bin"], "deletes it for good (Enter twice)", "\u{E74D}"),
        (Sys::TaskManager, "Task Manager", &["taskmgr", "processes"], "open it", "\u{E9D9}"),
    ];
    for (s, name, words, detail, glyph) in SYSTEM {
        if starts(&name.to_lowercase()) || words.iter().any(|w| starts(w)) {
            out.push(Row { name: name.to_string(), detail: detail.to_string(), glyph: Some(glyph), icon: None, act: Do::Sys(*s) });
        }
    }
    // (Settings pages only after the "sys" / "set" keyword)
    out
}

/// An icon for a keyword command's rows (when the row has no icon of its own)
pub fn kind_glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Kill => "\u{E711}",
        Kind::Calc => "\u{E8EF}",
        Kind::Google => "\u{E721}",
        Kind::YouTube => "\u{E714}",
        Kind::Run => "\u{E756}",
        Kind::Set => "\u{E713}",
        Kind::Note => "\u{E70B}",
        Kind::Timer => "\u{E916}",
        Kind::Index => "\u{E8B7}",
        Kind::Unhide => "\u{E7B3}",
        Kind::Tabs => "\u{E737}",
        Kind::Workspace => "\u{E8A9}",
        Kind::Save => "\u{E74E}",
    }
}
