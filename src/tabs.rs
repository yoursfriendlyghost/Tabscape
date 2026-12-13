//! Tabs inside windows, for search: browser tabs (Chrome, Edge, Brave, Opera, Vivaldi, Firefox)
//! and File Explorer tabs. Typing a tab's title lights up its window, and opening the window
//! switches to that tab.
//!
//! Read through UI Automation (the accessibility interface screen readers use) on a background
//! thread when the overview opens, so the panel never waits for it. Firefox-family browsers
//! (Firefox, Zen, Floorp, LibreWolf, Waterfox) don't always show their tabs that way, so for
//! them the browser's own session file is read too (it lists every open tab, folders and
//! pinned ones included).
//!
//! The "tabs" search keyword shows what was found.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

/// Window → the titles of its tabs
static TABS: OnceLock<Mutex<HashMap<isize, Vec<String>>>> = OnceLock::new();

enum Job {
    /// Read the tabs of these windows (and the program each belongs to)
    Read(Vec<(isize, Option<String>)>),
    /// Switch this window to the tab with this title
    Select(isize, String),
}

static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

fn tabs() -> &'static Mutex<HashMap<isize, Vec<String>>> {
    TABS.get_or_init(Default::default)
}

/// The first tab of a window whose title has `query` (lower case) in it.
pub fn find(hwnd: isize, query: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    let t = tabs().lock().ok()?;
    t.get(&hwnd)?.iter().find(|name| name.to_lowercase().contains(query)).cloned()
}

/// Read the tabs of these windows again (in the background).
pub fn refresh(hwnds: Vec<(isize, Option<String>)>) {
    send(Job::Read(hwnds));
}

/// Switch a window to one of its tabs (in the background; the window is brought up by the caller).
pub fn select(hwnd: isize, title: String) {
    send(Job::Select(hwnd, title));
}

fn send(job: Job) {
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("tabs".into())
            .spawn(move || {
                let Some(ui) = imp::Uia::new() else { return };
                while let Ok(mut job) = rx.recv() {
                    // a newer read replaces an older one still waiting
                    while let Ok(next) = rx.try_recv() {
                        match (&job, &next) {
                            (Job::Read(_), Job::Read(_)) => job = next,
                            _ => {
                                run(&ui, job);
                                job = next;
                            }
                        }
                    }
                    run(&ui, job);
                }
            })
            .ok();
        Mutex::new(tx)
    });
    if let Ok(tx) = worker.lock() {
        let _ = tx.send(job);
    }
}

fn run(ui: &imp::Uia, job: Job) {
    match job {
        Job::Read(hwnds) => {
            let mut found = HashMap::new();
            let mut sessions: HashMap<String, Vec<String>> = HashMap::new();
            for (h, exe) in hwnds {
                if !imp::has_tabs(h) {
                    continue;
                }
                let mut list = ui.tab_names(h);
                // Firefox family: add the tabs from its session file
                if let Some(dir) = exe.as_deref().and_then(firefox::profiles_dir) {
                    let key = dir.display().to_string();
                    let extra = sessions.entry(key).or_insert_with(|| firefox::session_titles(&dir)).clone();
                    for t in extra {
                        if !list.contains(&t) {
                            list.push(t);
                        }
                    }
                }
                if !list.is_empty() {
                    found.insert(h, list);
                }
            }
            if let Ok(mut t) = tabs().lock() {
                *t = found;
            }
            // if a search is going on, light up the windows whose tabs match
            crate::post(|app| {
                if !app.borrow().query.is_empty() {
                    crate::overview::refresh_matches(app);
                }
            });
        }
        Job::Select(h, title) => {
            // give the window a moment to come up first
            std::thread::sleep(std::time::Duration::from_millis(120));
            ui.select(h, &title);
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows::core::VARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::UI::Accessibility::*;
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

    /// Windows whose tabs are worth reading: browsers and File Explorer
    pub fn has_tabs(hwnd: isize) -> bool {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(crate::win::hwnd(hwnd), &mut buf) };
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        // Chromium browsers (and, harmlessly, Electron apps: they have no tabs to find),
        // Firefox, File Explorer
        matches!(class.as_str(), "Chrome_WidgetWin_1" | "MozillaWindowClass" | "CabinetWClass")
    }

    pub struct Uia {
        ui: IUIAutomation,
        tab_strip: IUIAutomationCondition,
        tab: IUIAutomationCondition,
    }

    impl Uia {
        pub fn new() -> Option<Uia> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
                let tab_strip = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabControlTypeId.0)).ok()?;
                let tab = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0)).ok()?;
                Some(Uia { ui, tab_strip, tab })
            }
        }

        /// The tab items of a window. The tab strip comes early in the window's tree, so it's
        /// found without walking through the web page.
        fn tab_items(&self, hwnd: isize) -> Vec<IUIAutomationElement> {
            unsafe {
                let Ok(root) = self.ui.ElementFromHandle(crate::win::hwnd(hwnd)) else { return Vec::new() };
                let Ok(strip) = root.FindFirst(TreeScope_Descendants, &self.tab_strip) else { return Vec::new() };
                // Tabs aren't always right inside the tab strip: vertical tabs, tab folders /
                // groups, and pinned tabs kept in a box next to it (Zen, Arc-style sidebars,
                // Edge vertical tabs). So look through everything around the strip, which is
                // still only the sidebar / tab bar, not the web page.
                let around = self.ui.ControlViewWalker().and_then(|w| w.GetParentElement(&strip)).unwrap_or(strip.clone());
                let found = around.FindAll(TreeScope_Descendants, &self.tab).or_else(|_| strip.FindAll(TreeScope_Descendants, &self.tab));
                let Ok(items) = found else { return Vec::new() };
                let n = items.Length().unwrap_or(0);
                (0..n).filter_map(|i| items.GetElement(i).ok()).collect()
            }
        }

        pub fn tab_names(&self, hwnd: isize) -> Vec<String> {
            self.tab_items(hwnd)
                .iter()
                .filter_map(|e| unsafe { e.CurrentName().ok() }.map(|b| b.to_string()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        }

        pub fn select(&self, hwnd: isize, title: &str) {
            // the name in the tab strip can differ from the session file's: other case, cut
            // short ("..."), or with extra text. Exact first, then cut short, then either inside the other.
            let norm = |s: &str| s.trim().trim_end_matches(['…', '.']).trim().to_lowercase();
            let want = norm(title);
            let items: Vec<(IUIAutomationElement, String)> = self
                .tab_items(hwnd)
                .into_iter()
                .map(|e| {
                    let n = unsafe { e.CurrentName() }.map(|b| norm(&b.to_string())).unwrap_or_default();
                    (e, n)
                })
                .filter(|(_, n)| !n.is_empty())
                .collect();
            let best = items
                .iter()
                .find(|(_, n)| *n == want)
                .or_else(|| items.iter().find(|(_, n)| want.starts_with(n.as_str()) || n.starts_with(want.as_str())))
                .or_else(|| items.iter().find(|(_, n)| want.contains(n.as_str()) || n.contains(want.as_str())));
            if let Some((e, _)) = best {
                unsafe {
                    // the usual way, then what older tab strips understand
                    if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                        if p.Select().is_ok() {
                            return;
                        }
                    }
                    if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
                        if p.DoDefaultAction().is_ok() {
                            return;
                        }
                    }
                    if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                        let _ = p.Invoke();
                    }
                }
                return;
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn has_tabs(_: isize) -> bool {
        false
    }
    pub struct Uia;
    impl Uia {
        pub fn new() -> Option<Uia> {
            None
        }
        pub fn tab_names(&self, _: isize) -> Vec<String> {
            Vec::new()
        }
        pub fn select(&self, _: isize, _: &str) {}
    }
}

/// Everything found, for the "tabs" keyword: (window, its tabs)
pub fn snapshot() -> Vec<(isize, Vec<String>)> {
    tabs().lock().map(|t| t.iter().map(|(h, v)| (*h, v.clone())).collect()).unwrap_or_default()
}

/// Firefox-family browsers keep the open tabs in sessionstore-backups\recovery.jsonlz4 in the
/// profile folder (JSON, LZ4-compressed), updated every few seconds.
mod firefox {
    use std::path::{Path, PathBuf};

    /// The Profiles folder for a Firefox-family browser program, if it is one.
    pub fn profiles_dir(exe: &str) -> Option<PathBuf> {
        let name = Path::new(exe).file_stem()?.to_string_lossy().to_lowercase();
        let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
        let dir = match name.as_str() {
            "firefox" => appdata.join("Mozilla").join("Firefox"),
            "zen" => appdata.join("zen"),
            "floorp" => appdata.join("Floorp"),
            "librewolf" => appdata.join("librewolf"),
            "waterfox" => appdata.join("Waterfox"),
            "mercury" => appdata.join("mercury"),
            _ => return None,
        };
        Some(dir.join("Profiles")).filter(|d| d.is_dir())
    }

    /// Titles of the open tabs, from the most recently used profile.
    pub fn session_titles(profiles: &Path) -> Vec<String> {
        let newest = std::fs::read_dir(profiles)
            .into_iter()
            .flatten()
            .flatten()
            .map(|p| p.path().join("sessionstore-backups").join("recovery.jsonlz4"))
            .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
            .max_by_key(|(t, _)| *t);
        let Some((_, file)) = newest else { return Vec::new() };
        let Some(json) = std::fs::read(&file).ok().and_then(|b| unmozlz4(&b)) else { return Vec::new() };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&json) else { return Vec::new() };
        let mut out = Vec::new();
        for w in v["windows"].as_array().into_iter().flatten() {
            for t in w["tabs"].as_array().into_iter().flatten() {
                let entries = t["entries"].as_array();
                let i = t["index"].as_u64().unwrap_or(1).max(1) as usize - 1;
                let title = entries.and_then(|e| e.get(i).or(e.last())).and_then(|e| e["title"].as_str());
                if let Some(title) = title.map(str::trim).filter(|s| !s.is_empty()) {
                    if !out.iter().any(|o: &String| o == title) {
                        out.push(title.to_string());
                    }
                }
            }
        }
        out
    }

    /// "mozLz40\0", the size, then one LZ4 block.
    fn unmozlz4(b: &[u8]) -> Option<Vec<u8>> {
        if b.len() < 12 || &b[..8] != b"mozLz40\0" {
            return None;
        }
        let size = u32::from_le_bytes(b[8..12].try_into().ok()?) as usize;
        lz4_block(&b[12..], size)
    }

    /// Plain LZ4 block decompression.
    pub fn lz4_block(src: &[u8], size: usize) -> Option<Vec<u8>> {
        let mut out: Vec<u8> = Vec::with_capacity(size);
        let mut i = 0;
        while i < src.len() {
            let token = src[i];
            i += 1;
            let mut lit = (token >> 4) as usize;
            if lit == 15 {
                loop {
                    let b = *src.get(i)?;
                    i += 1;
                    lit += b as usize;
                    if b != 255 {
                        break;
                    }
                }
            }
            out.extend_from_slice(src.get(i..i + lit)?);
            i += lit;
            if i >= src.len() {
                break; // the last sequence is literals only
            }
            let off = u16::from_le_bytes([*src.get(i)?, *src.get(i + 1)?]) as usize;
            i += 2;
            if off == 0 || off > out.len() {
                return None;
            }
            let mut len = (token & 15) as usize;
            if len == 15 {
                loop {
                    let b = *src.get(i)?;
                    i += 1;
                    len += b as usize;
                    if b != 255 {
                        break;
                    }
                }
            }
            len += 4;
            let start = out.len() - off;
            for k in 0..len {
                let c = out[start + k];
                out.push(c);
            }
        }
        (out.len() == size).then_some(out)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn lz4() {
            // "abcabcabcabc!" : literals "abc", match off 3 len 9, then literal "!"
            let block = [0x35, b'a', b'b', b'c', 3, 0, 0x10, b'!'];
            assert_eq!(super::lz4_block(&block, 13).unwrap(), b"abcabcabcabc!".to_vec());
        }
    }
}
