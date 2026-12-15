//! The apps you can start: everything in the Start menu's "All apps" (desktop programs and
//! Store apps alike), read from Windows' Applications folder (shell:AppsFolder) on a background
//! thread, with their icons.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::*;

/// Icon size (pixels) read for each app
/// (48: drawn at 24-28 px, it stays sharp on 150-200% scaled screens)
pub const ICON: i32 = 48;

#[derive(Clone)]
pub struct App {
    pub name: String,
    pub lower: String,
    /// What Windows calls it inside the Applications folder: a program's path (often starting
    /// with a known-folder id) or a Store app's id ("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
    pub parsing: String,
    /// The program file, for programs (not Store apps)
    pub path: Option<PathBuf>,
    /// ICON×ICON RGBA
    pub icon: Option<Arc<Vec<u8>>>,
    /// Pinned to the top of search (set when searching)
    pub pinned: bool,
}

#[derive(Default)]
pub struct Apps {
    pub list: Vec<App>,
    pub read_at: Option<Instant>,
    busy: bool,
}

pub type Shared = Arc<Mutex<Apps>>;

/// Read the list again in the background if it's missing or older than 10 minutes.
pub fn refresh(apps: &Shared) {
    {
        let mut a = apps.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = a.read_at.is_some_and(|t| t.elapsed() < Duration::from_secs(600));
        if fresh || a.busy {
            return;
        }
        a.busy = true;
    }
    let apps = apps.clone();
    std::thread::Builder::new()
        .name("apps".into())
        .spawn(move || {
            let list = unsafe { read_all() }.unwrap_or_default();
            let mut a = apps.lock().unwrap_or_else(|e| e.into_inner());
            if !list.is_empty() || a.list.is_empty() {
                a.list = list;
            }
            a.read_at = Some(Instant::now());
            a.busy = false;
        })
        .ok();
}

fn pwstr_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

unsafe fn read_all() -> windows::core::Result<Vec<App>> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
    let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
    let mut out = Vec::new();
    loop {
        let mut one = [None];
        let mut got = 0u32;
        if items.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
            break;
        }
        let Some(item) = one[0].take() else { break };
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(pwstr_string).unwrap_or_default();
        let parsing = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(pwstr_string).unwrap_or_default();
        if name.is_empty() || parsing.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        // not things people mean to start
        if lower.starts_with("uninstall") || lower.contains("uninstaller") || parsing.starts_with("http") {
            continue;
        }
        // the program behind it: from its id, or (for apps listed by their app id, like
        // Discord) from the Start menu shortcut it comes from
        let path = program_path(&parsing).or_else(|| link_target(&item));
        let mut icon = icon_of(&item);
        // Some apps hand over a blank page instead of their icon: then use the program's own
        if icon.as_deref().map_or(true, |px| greyish(px)) {
            if let Some(exe) = path.as_ref().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))) {
                let w: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
                let own = SHCreateItemFromParsingName::<_, _, IShellItem>(windows::core::PCWSTR(w.as_ptr()), None).ok().and_then(|i| icon_of(&i));
                if own.as_deref().is_some_and(|px| !greyish(px)) || icon.is_none() {
                    icon = own.or(icon);
                }
            }
        }
        out.push(App { name, lower, parsing, path, icon, pinned: false });
    }
    out.sort_by(|a, b| a.lower.cmp(&b.lower));
    out.dedup_by(|a, b| a.lower == b.lower && a.parsing == b.parsing);
    Ok(out)
}

/// A shell item's icon, ICON×ICON RGBA.
unsafe fn icon_of(item: &IShellItem) -> Option<Arc<Vec<u8>>> {
    let f = item.cast::<IShellItemImageFactory>().ok()?;
    let bmp = f.GetImage(SIZE { cx: ICON, cy: ICON }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
    let px = crate::win::read_bitmap(bmp, ICON, ICON);
    let _ = DeleteObject(bmp);
    px.map(|bgra| Arc::new(unpremultiply_bgra(&bgra)))
}

/// Where a .lnk file points, if that's still there.
pub fn shortcut_target(lnk: &std::path::Path) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let w: Vec<u16> = lnk.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
        let item = SHCreateItemFromParsingName::<_, _, IShellItem>(windows::core::PCWSTR(w.as_ptr()), None).ok()?;
        link_target(&item)
    }
}

/// Where a Start menu entry's shortcut points (System.Link.TargetParsingPath), if it's a program.
unsafe fn link_target(item: &IShellItem) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    let key = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
    let item2 = item.cast::<IShellItem2>().ok()?;
    let p = PathBuf::from(pwstr_string(item2.GetString(&key).ok()?));
    (p.is_absolute() && p.exists()).then_some(p)
}

/// Mostly white / grey (a blank page or a generic icon, not a real app icon)?
fn greyish(rgba: &[u8]) -> bool {
    let (mut solid, mut colour) = (0u32, 0u32);
    for p in rgba.chunks_exact(4) {
        if p[3] < 128 {
            continue;
        }
        solid += 1;
        let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        if hi - lo > 40 {
            colour += 1;
        }
    }
    solid == 0 || colour * 100 < solid * 6
}

/// Windows hands icons over with premultiplied colours; Slint wants them straight.
fn unpremultiply_bgra(bgra: &[u8]) -> Vec<u8> {
    // some icons come without an alpha channel at all (every pixel 0): those are opaque
    if bgra.chunks_exact(4).all(|p| p[3] == 0) {
        return bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    }
    let mut out = Vec::with_capacity(bgra.len());
    for p in bgra.chunks_exact(4) {
        let a = p[3] as u32;
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        out.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), p[3]]);
    }
    out
}

/// "{6D809377-…}\Spotify\Spotify.exe" → "C:\Program Files\Spotify\Spotify.exe"; a plain path
/// as it is; None for Store apps.
fn program_path(parsing: &str) -> Option<PathBuf> {
    if parsing.contains('!') && !parsing.contains('\\') {
        return None; // a Store app id
    }
    if let Some(rest) = parsing.strip_prefix('{') {
        let (id, tail) = rest.split_once('}')?;
        let guid = GUID::try_from(id).ok()?;
        let base = unsafe { SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None) }.ok().map(pwstr_string)?;
        return Some(PathBuf::from(base).join(tail.trim_start_matches('\\')));
    }
    let p = PathBuf::from(parsing);
    p.is_absolute().then_some(p)
}

/// Start it (a new copy if it's already running).
pub fn launch(app: &App, admin: bool) {
    let verb = if admin { "runas" } else { "open" };
    let target = match (&app.path, admin) {
        (Some(p), true) => p.display().to_string(),
        // a program found by the file search (its id is its path): run the file
        (Some(p), false) if app.parsing == p.display().to_string() => p.display().to_string(),
        _ => format!("shell:AppsFolder\\{}", app.parsing),
    };
    if admin {
        crate::win::shell_open(&target, verb, None);
    } else {
        crate::win::open_detached(&target);
    }
}

/// Best matches for `q` (lower case): name starts with it, then a word starts with it, then
/// it's anywhere in the name.
pub fn search(apps: &Shared, q: &str, max: usize) -> Vec<App> {
    let a = apps.lock().unwrap_or_else(|e| e.into_inner());
    let mut hits: Vec<((u8, i32), usize, &App)> = a.list.iter().filter_map(|app| Some((rank(&app.lower, q)?, app.lower.len(), app))).collect();
    hits.sort_by_key(|((r, s), len, _)| (*r, -*s, *len));
    hits.into_iter().take(max).map(|(_, _, a)| a.clone()).collect()
}

/// How well a name (lower case) matches, best first: 0 starts with it, 1 a word starts with it,
/// 2 has it, 3 the words' first letters ("vsc" → Visual Studio Code), 4 its letters in order
/// (3+ typed), 5 a word starts with it give or take a typo ("dicsord" → Discord, 4+ typed).
/// (The second number is for ordering finer matches; always 0 for now.)
pub fn rank(lower: &str, q: &str) -> Option<(u8, i32)> {
    if lower.starts_with(q) {
        Some((0, 0))
    } else if lower.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        Some((1, 0))
    } else if lower.contains(q) {
        Some((2, 0))
    } else if lower.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next()).collect::<String>().starts_with(q) {
        Some((3, 0))
    } else if q.chars().count() >= 3 && in_order(q, lower) {
        Some((4, 0))
    } else if near_word(lower, q) {
        Some((5, 0))
    } else {
        None
    }
}

/// A word of `s` starts with `q`, but for one typo (two from 8 letters): a letter wrong,
/// missing, extra, or two swapped.
fn near_word(s: &str, q: &str) -> bool {
    let q: Vec<char> = q.chars().collect();
    let allowed = match q.len() {
        0..=3 => return false,
        4..=7 => 1,
        _ => 2,
    };
    s.split(|c: char| !c.is_alphanumeric()).any(|w| {
        let w: Vec<char> = w.chars().collect();
        // the word's start, as long as what was typed (give or take the typos)
        (q.len().saturating_sub(allowed)..=q.len() + allowed).any(|n| n <= w.len() && n > 0 && typos(&q, &w[..n]) <= allowed)
    })
}

/// For filtering open windows by app name: typos count only from 5 letters ("code" mustn't
/// also show node.exe windows; a wrong match there hides the right one).
pub fn near_name(name: &str, q: &str) -> bool {
    q.chars().count() >= 5 && near_word(name, q)
}

/// Edits between two words (letters changed, added, removed, or two side by side swapped).
fn typos(a: &[char], b: &[char]) -> usize {
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// Every letter of `q` appears in `s`, in the same order.
fn in_order(q: &str, s: &str) -> bool {
    let mut rest = s.chars();
    q.chars().all(|c| rest.any(|x| x == c))
}

#[cfg(test)]
mod tests {
    use super::{near_name, rank};

    #[test]
    fn window_typos() {
        assert!(!near_name("node", "code"));
        assert!(near_name("discord", "dicsord"));
    }

    #[test]
    fn fuzzy() {
        assert_eq!(rank("visual studio code", "visual").map(|r| r.0), Some(0));
        assert_eq!(rank("visual studio code", "studio").map(|r| r.0), Some(1));
        assert_eq!(rank("visual studio code", "sual").map(|r| r.0), Some(2));
        assert_eq!(rank("visual studio code", "vsc").map(|r| r.0), Some(3));
        assert_eq!(rank("notepad++", "ntpd").map(|r| r.0), Some(4));
        assert_eq!(rank("notepad++", "np"), None); // 2 letters: too loose for in-order
        assert_eq!(rank("notepad++", "dpn"), None);
        // typos
        assert_eq!(rank("discord", "dicsord").map(|r| r.0), Some(5)); // swapped
        assert_eq!(rank("discord", "discrd").map(|r| r.0), Some(4)); // missing (letters still in order)
        assert_eq!(rank("discord", "disxord").map(|r| r.0), Some(5)); // wrong
        assert_eq!(rank("google chrome", "chrme").map(|r| r.0), Some(4));
        assert_eq!(rank("google chrome", "chorme").map(|r| r.0), Some(5));
        assert_eq!(rank("spotify", "spotfy").map(|r| r.0), Some(4));
        assert_eq!(rank("discord", "xyzord"), None);
    }
}

/// Every app by its id (for showing pinned and often-used apps with no search text)
pub fn by_ids(apps: &Shared, ids: &[String]) -> Vec<App> {
    let a = apps.lock().unwrap_or_else(|e| e.into_inner());
    ids.iter().filter_map(|id| a.list.iter().find(|x| &x.parsing == id).cloned()).collect()
}
