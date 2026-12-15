//! Tabscape's own file index: the names of the files and folders on your PC, so search can
//! find them as you type. Two parts, each kept in %AppData%\Tabscape so search works the
//! moment the app starts:
//!
//! - home (index.db): your user folder (Desktop, Documents, Downloads, projects...) and OneDrive.
//!   Rebuilt a little after something changes there, so new files show up quickly.
//! - drives (index-drives.db): every other folder on your fixed drives (D:\, C:\Games...).
//!   Rebuilt at most every 10 minutes after changes, and every hour.
//!
//! Left out everywhere: Windows, Program Files, ProgramData, AppData, the Recycle Bin, hidden and
//! system files, and the clutter of code projects (node_modules, .git, target...).
//!
//! Names are packed into one big string per part (a few dozen bytes per file), so even a
//! million files stay small.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Most entries per part
const MAX: usize = 1_500_000;

struct Part {
    file: &'static str,
    /// Wait this long after the last change before rebuilding...
    settle: Duration,
    /// ...but don't rebuild more often than this
    min_gap: Duration,
    /// Rebuild at least this often anyway
    every: Duration,
}

const HOME: Part = Part { file: "index.db", settle: Duration::from_secs(15), min_gap: Duration::from_secs(30), every: Duration::from_secs(20 * 60) };
const DRIVES: Part = Part { file: "index-drives.db", settle: Duration::from_secs(30), min_gap: Duration::from_secs(10 * 60), every: Duration::from_secs(60 * 60) };

#[derive(Clone, Copy)]
struct Entry {
    /// Where its name is in `names` / `lower` (same place in both)
    off: u32,
    len: u16,
    dir: bool,
    /// Index of the folder it's in (u32::MAX for a root)
    parent: u32,
}

#[derive(Default)]
pub struct Index {
    names: String,
    /// `names` in lower case, byte for byte the same length
    lower: String,
    entries: Vec<Entry>,
    /// The folder each root entry stands for (its full path)
    roots: Vec<(u32, PathBuf)>,
}

/// Both parts: [home, drives]
#[derive(Default)]
pub struct Both {
    pub parts: [Index; 2],
    /// For the "index" keyword: what each part covers, when it was last built (or loaded),
    /// how long that took, and whether it's being built right now
    pub status: [Status; 2],
    /// Set by "index" → Rebuild now
    pub rebuild: bool,
}

#[derive(Default, Clone)]
pub struct Status {
    pub roots: Vec<PathBuf>,
    pub built: Option<SystemTime>,
    pub took: Option<Duration>,
    pub building: bool,
    pub loaded_from_disk: bool,
}

pub type Shared = Arc<RwLock<Both>>;

/// The recent files as last read (`refresh_recent`), for "/" on its own.
static RECENT: std::sync::Mutex<Vec<Hit>> = std::sync::Mutex::new(Vec::new());

/// Read the recent files again, in the background (the Recent folder can hold thousands of
/// shortcuts, each resolved through the shell: too slow for the panel's thread).
pub fn refresh_recent() {
    let _ = std::thread::Builder::new().name("recent".into()).spawn(|| {
        let list = recent(15);
        *RECENT.lock().unwrap_or_else(|e| e.into_inner()) = list;
    });
}

/// The recent files from the last `refresh_recent`.
pub fn recent_cached() -> Vec<Hit> {
    RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The files and folders you opened lately, newest first: Windows keeps a shortcut to each in
/// its Recent folder.
fn recent(max: usize) -> Vec<Hit> {
    let Some(dir) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Recent")) else {
        return Vec::new();
    };
    let mut links: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    links.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<Hit> = Vec::new();
    // only the newest few are resolved (each takes a moment)
    for (_, lnk) in links.into_iter().take(max * 2) {
        let Some(path) = crate::apps::shortcut_target(&lnk) else { continue };
        if out.iter().any(|h| h.path == path) {
            continue;
        }
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().to_string());
        out.push(Hit { name, dir: path.is_dir(), path, pinned: false });
        if out.len() == max {
            break;
        }
    }
    out
}

#[derive(Clone)]
pub struct Hit {
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
    /// Pinned to the top of FILES (set by src/search.rs)
    pub pinned: bool,
}

/// Lower case without changing the length (for the rare letters where it would, keep them)
fn lower_same_len(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mut l = c.to_lowercase();
        match (l.next(), l.next()) {
            (Some(x), None) if x.len_utf8() == c.len_utf8() => out.push(x),
            _ => out.push(c),
        }
    }
    out
}

impl Index {
    fn push(&mut self, name: &str, dir: bool, parent: u32) -> u32 {
        let off = self.names.len() as u32;
        let name = if name.len() > u16::MAX as usize { &name[..name.floor_char_boundary_compat(u16::MAX as usize)] } else { name };
        self.names.push_str(name);
        self.lower.push_str(&lower_same_len(name));
        self.entries.push(Entry { off, len: name.len() as u16, dir, parent });
        (self.entries.len() - 1) as u32
    }

    fn name(&self, i: u32) -> &str {
        let e = self.entries[i as usize];
        &self.names[e.off as usize..e.off as usize + e.len as usize]
    }

    fn lower(&self, i: u32) -> &str {
        let e = self.entries[i as usize];
        &self.lower[e.off as usize..e.off as usize + e.len as usize]
    }

    pub fn path_of(&self, i: u32) -> PathBuf {
        let mut parts = Vec::new();
        let mut at = i;
        loop {
            let e = self.entries[at as usize];
            if e.parent == u32::MAX {
                let base = self.roots.iter().find(|(r, _)| *r == at).map(|(_, p)| p.clone()).unwrap_or_default();
                return parts.iter().rev().fold(base, |p: PathBuf, n: &&str| p.join(n));
            }
            parts.push(self.name(at));
            at = e.parent;
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

trait FloorBoundary {
    fn floor_char_boundary_compat(&self, i: usize) -> usize;
}
impl FloorBoundary for str {
    fn floor_char_boundary_compat(&self, mut i: usize) -> usize {
        while i > 0 && !self.is_char_boundary(i) {
            i -= 1;
        }
        i
    }
}

impl Both {
    pub fn len(&self) -> usize {
        self.parts.iter().map(Index::len).sum()
    }
}

// ---------- what gets indexed ----------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// Home part: the user folder, plus OneDrive if it lives somewhere else.
fn home_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = home_dir().into_iter().collect();
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(p) = std::env::var_os(var).map(PathBuf::from) {
            out.push(p);
        }
    }
    tidy(out)
}

/// Drives part: every fixed drive (C:\, D:\...).
#[cfg(windows)]
fn drive_roots() -> Vec<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        if unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } == 3 {
            out.push(PathBuf::from(root)); // DRIVE_FIXED
        }
    }
    out
}

#[cfg(not(windows))]
fn drive_roots() -> Vec<PathBuf> {
    Vec::new()
}

fn tidy(mut out: Vec<PathBuf>) -> Vec<PathBuf> {
    out.retain(|p| p.is_dir());
    let all = out.clone();
    out.retain(|p| !all.iter().any(|o| o != p && p.starts_with(o)));
    out.sort();
    out.dedup();
    out
}

/// Folders and files never indexed, by name (anywhere)
fn skip_name(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('$')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "node_modules" | "appdata" | "__pycache__" | "target" | "venv" | ".venv" | "site-packages" | "thumbs.db"
                | "desktop.ini" | "system volume information" | "windows" | "program files" | "program files (x86)"
                | "programdata" | "recovery" | "perflogs" | "msocache" | "config.msi" | "windows.old" | "obj"
                | "bower_components" | "intel" | "amd" | "nvidia" | "onedrivetemp"
        )
}

/// Is a changed path (relative to a watched root) something the index cares about?
fn relevant(rel: &str) -> bool {
    !rel.split(['\\', '/']).any(skip_name)
}

// ---------- building ----------

/// `not_under`: folders to leave out (the drives part leaves out the home part's folders)
fn build(roots: &[PathBuf], not_under: &[PathBuf]) -> Index {
    let mut idx = Index::default();
    for root in roots {
        if idx.entries.len() >= MAX {
            break;
        }
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
        let at = idx.push(&name, true, u32::MAX);
        idx.roots.push((at, root.clone()));
        // breadth first, so a huge folder deep down doesn't crowd out the shallow ones
        let mut queue = std::collections::VecDeque::from([(at, root.clone())]);
        while let Some((parent, dir)) = queue.pop_front() {
            let Ok(list) = std::fs::read_dir(&dir) else { continue };
            for item in list.flatten() {
                if idx.entries.len() >= MAX {
                    break;
                }
                let Ok(ft) = item.file_type() else { continue };
                if ft.is_symlink() {
                    continue; // also junctions like "My Documents"
                }
                let name = item.file_name().to_string_lossy().into_owned();
                if skip_name(&name) || hidden(&item) {
                    continue;
                }
                let is_dir = ft.is_dir();
                let path = item.path();
                if is_dir && not_under.iter().any(|n| *n == path) {
                    continue;
                }
                let i = idx.push(&name, is_dir, parent);
                if is_dir {
                    queue.push_back((i, path));
                }
            }
        }
    }
    idx.names.shrink_to_fit();
    idx.lower.shrink_to_fit();
    idx.entries.shrink_to_fit();
    idx
}

#[cfg(windows)]
fn hidden(item: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    // hidden or system
    item.metadata().map(|m| m.file_attributes() & 0x6 != 0).unwrap_or(false)
}

#[cfg(not(windows))]
fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}

/// Load the saved index, then keep it up to date on background threads.
pub fn start() -> Shared {
    let shared: Shared = Arc::new(RwLock::new(Both::default()));
    let s = shared.clone();
    std::thread::Builder::new()
        .name("file index".into())
        .spawn(move || run(s))
        .ok();
    shared
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Read the saved index from disk into memory.
fn load_saved(shared: &Shared) {
    for (i, part) in [HOME, DRIVES].iter().enumerate() {
        if let Some(saved) = load(part.file) {
            let mut b = shared.write().unwrap_or_else(|e| e.into_inner());
            b.parts[i] = saved;
            b.status[i].loaded_from_disk = true;
            b.status[i].built = std::fs::metadata(crate::config::folder().join(part.file)).and_then(|m| m.modified()).ok();
        }
    }
}

fn run(shared: Shared) {
    let mut in_memory = !crate::everything::available();
    if in_memory {
        load_saved(&shared);
    }
    let home = home_roots();
    let drives = drive_roots();
    {
        let mut b = shared.write().unwrap_or_else(|e| e.into_inner());
        b.status[0].roots = home.clone();
        b.status[1].roots = drives.clone();
    }
    // when something relevant last changed (seconds since 1970; 0 = not since the last build)
    let changed: Arc<[AtomicU64; 2]> = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
    for r in &home {
        watch(r.clone(), changed.clone(), 0, Vec::new());
    }
    for r in &drives {
        watch(r.clone(), changed.clone(), 1, home.clone());
    }
    let mut built: [Option<Instant>; 2] = [None, None];
    let mut built_once = [false, false];
    // the saved index is shown at once; the first rebuild waits a little so start-up stays quick
    let started = Instant::now();
    loop {
        let forced = std::mem::take(&mut shared.write().unwrap_or_else(|e| e.into_inner()).rebuild);
        // While Everything runs, search uses it: our own index isn't kept in memory (it's
        // read back from disk if Everything closes). "Rebuild now" still builds it.
        if crate::everything::available() && !forced {
            if in_memory {
                let mut b = shared.write().unwrap_or_else(|e| e.into_inner());
                b.parts = Default::default();
                in_memory = false;
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        if !in_memory {
            load_saved(&shared);
            in_memory = true;
            let now = Some(Instant::now());
            built = [now, now]; // the saved copy will do until something changes
        }
        if forced {
            built = [None, None];
        }
        for (i, part) in [HOME, DRIVES].iter().enumerate() {
            let last_change = changed[i].load(Ordering::Relaxed);
            let settled = last_change != 0 && now_secs().saturating_sub(last_change) >= part.settle.as_secs();
            let due = match built[i] {
                None => forced || built_once[i] || started.elapsed() >= Duration::from_secs(if i == 0 { 3 } else { 20 }),
                Some(b) => b.elapsed() >= part.every || (settled && b.elapsed() >= part.min_gap),
            };
            if !due {
                continue;
            }
            changed[i].store(0, Ordering::Relaxed);
            shared.write().unwrap_or_else(|e| e.into_inner()).status[i].building = true;
            let t = Instant::now();
            let fresh = if i == 0 { build(&home, &[]) } else { build(&drives, &home) };
            if let Err(e) = save(part.file, &fresh) {
                crate::config::log(&format!("file index: couldn't save {}: {e}", part.file));
            }
            {
                let mut b = shared.write().unwrap_or_else(|e| e.into_inner());
                b.parts[i] = fresh;
                b.status[i] = Status { roots: b.status[i].roots.clone(), built: Some(SystemTime::now()), took: Some(t.elapsed()), building: false, loaded_from_disk: false };
            }
            built[i] = Some(Instant::now());
            built_once[i] = true;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

// ---------- saving ----------

// A version line, the roots ("R<TAB>index<TAB>path"), then one line per entry:
// "parent<TAB>d|f<TAB>name" (parent "-" for roots)
fn save(file: &str, idx: &Index) -> std::io::Result<()> {
    use std::io::Write;
    let path = crate::config::folder().join(file);
    let tmp = path.with_extension("db.tmp");
    {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        writeln!(f, "WinOverview index 2")?;
        for (i, p) in &idx.roots {
            writeln!(f, "R\t{i}\t{}", p.display())?;
        }
        for (i, e) in idx.entries.iter().enumerate() {
            let parent = if e.parent == u32::MAX { "-".to_string() } else { e.parent.to_string() };
            writeln!(f, "{parent}\t{}\t{}", if e.dir { 'd' } else { 'f' }, idx.name(i as u32))?;
        }
        f.flush()?;
    }
    std::fs::rename(tmp, path)
}

fn load(file: &str) -> Option<Index> {
    let text = std::fs::read_to_string(crate::config::folder().join(file)).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "WinOverview index 2" {
        return None;
    }
    let mut idx = Index::default();
    for line in lines {
        let mut parts = line.splitn(3, '\t');
        let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
        if a == "R" {
            idx.roots.push((b.parse().ok()?, PathBuf::from(c)));
            continue;
        }
        let parent = if a == "-" { u32::MAX } else { a.parse().ok()? };
        if parent != u32::MAX && parent as usize >= idx.entries.len() {
            return None; // damaged
        }
        idx.push(c, b == "d", parent);
    }
    Some(idx)
}

// ---------- searching ----------

/// Best matches for `q` (lower case), and how many there are in all. Each word of the query has
/// to be in the name; a name that starts with the query beats one with a word starting with it,
/// which beats one that just contains it. Your own files before the rest of the drives, folders
/// before files, shorter names first.
pub fn search(index: &Shared, q: &str, max: usize) -> (Vec<Hit>, usize) {
    let q = q.trim();
    if q.is_empty() {
        return (Vec::new(), 0);
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let both = index.read().unwrap_or_else(|e| e.into_inner());
    // (rank, part, is file, name length, part, entry)
    let mut hits: Vec<(u8, u8, bool, u16, u32)> = Vec::new();
    for (p, idx) in both.parts.iter().enumerate() {
        for (i, e) in idx.entries.iter().enumerate() {
            if e.parent == u32::MAX {
                continue; // the roots themselves
            }
            let l = idx.lower(i as u32);
            if !words.iter().all(|w| l.contains(w)) {
                continue;
            }
            let rank = if l.starts_with(q) {
                0
            } else if l.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(words[0])) {
                1
            } else {
                2
            };
            hits.push((rank, p as u8, !e.dir, e.len, i as u32));
        }
    }
    let total = hits.len();
    let n = max.min(total);
    if n == 0 {
        return (Vec::new(), total);
    }
    hits.select_nth_unstable(n - 1);
    hits.truncate(n);
    hits.sort();
    let out = hits
        .into_iter()
        .map(|(_, p, _, _, i)| {
            let idx = &both.parts[p as usize];
            Hit { name: idx.name(i).to_string(), path: idx.path_of(i), dir: idx.entries[i as usize].dir, pinned: false }
        })
        .collect();
    (out, total)
}

/// What's in a folder, folders first (read from disk, not the index).
pub fn list_folder(dir: &Path, max: usize) -> Vec<Hit> {
    let Ok(list) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Hit> = list
        .flatten()
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().into_owned();
            if hidden(&item) || name == "desktop.ini" {
                return None;
            }
            let dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            Some(Hit { name, path: item.path(), dir, pinned: false })
        })
        .collect();
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out.truncate(max);
    out
}

// ---------- change watching ----------

/// Watch a folder tree on its own thread; when something the index cares about changes, note
/// the time in `changed[part]`. Changes under `ignore` (the home part's folders, for the drives
/// part) don't count.
#[cfg(windows)]
fn watch(root: PathBuf, changed: Arc<[AtomicU64; 2]>, part: usize, ignore: Vec<PathBuf>) {
    std::thread::Builder::new()
        .name("file watch".into())
        .spawn(move || unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::Storage::FileSystem::*;
            let w: Vec<u16> = root.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
            let Ok(dir) = CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            ) else {
                return;
            };
            // u32s so the records inside stay aligned
            let mut buf = vec![0u32; 16 * 1024];
            loop {
                let mut got = 0u32;
                let ok = ReadDirectoryChangesW(
                    dir,
                    buf.as_mut_ptr() as *mut _,
                    (buf.len() * 4) as u32,
                    true,
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                    Some(&mut got),
                    None,
                    None,
                );
                if ok.is_err() {
                    break;
                }
                if got == 0 {
                    // too many changes to list: assume something relevant changed
                    changed[part].store(now_secs(), Ordering::Relaxed);
                    continue;
                }
                let bytes = std::slice::from_raw_parts(buf.as_ptr() as *const u8, got as usize);
                let mut at = 0usize;
                loop {
                    if at + 12 > bytes.len() {
                        break;
                    }
                    let next = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
                    let len = u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap()) as usize;
                    let name_bytes = &bytes[(at + 12).min(bytes.len())..(at + 12 + len).min(bytes.len())];
                    let name: Vec<u16> = name_bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    let rel = String::from_utf16_lossy(&name);
                    let full = root.join(&rel);
                    if relevant(&rel) && !ignore.iter().any(|i| full.starts_with(i)) {
                        changed[part].store(now_secs(), Ordering::Relaxed);
                        break;
                    }
                    if next == 0 {
                        break;
                    }
                    at += next;
                }
            }
            let _ = CloseHandle(dir);
        })
        .ok();
}

#[cfg(not(windows))]
fn watch(_: PathBuf, _: Arc<[AtomicU64; 2]>, _: usize, _: Vec<PathBuf>) {}
