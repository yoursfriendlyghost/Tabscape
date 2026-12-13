//! File search through Everything (voidtools.com), when it's running: instant results from the
//! whole PC, always up to date. Talks to it the way its own SDK does (window messages), so
//! nothing extra has to be installed. Without Everything, search uses Tabscape's own index
//! (src/files.rs).
//!
//! The queries go through one background thread that owns a hidden window for Everything's
//! replies; callers wait at most a moment for the answer.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::files::Hit;

/// Never shown (the same junk Tabscape's own index leaves out)
const EXCLUDE: &str = r#"!\appdata\ !c:\windows\ !"c:\program files" !c:\programdata\ !$recycle.bin !\node_modules\ !\.git\ !"\system volume information\" !\__pycache__\ !\venv\ !\. !\target\debug\ !\target\release\ !\cache\ !\caches\ !\cache2\"#;

// everything_ipc.h
const COPYDATA_QUERY2W: usize = 18;
const REQUEST_FILE_NAME: u32 = 0x1;
const REQUEST_PATH: u32 = 0x2;
const IPC_FOLDER: u32 = 0x1;
const SORT_DATE_MODIFIED_DESCENDING: u32 = 14;
const SORT_NAME_ASCENDING: u32 = 1;
/// Our tag on Everything's reply
const REPLY_TAG: u32 = 0x574F_5653;

struct Request {
    search: String,
    max: u32,
    sort: u32,
    reply: Sender<Option<(Vec<Hit>, usize)>>,
}

static WORKER: OnceLock<Mutex<Sender<Request>>> = OnceLock::new();

/// Is Everything running?
#[cfg(windows)]
pub fn available() -> bool {
    everything_window().is_some()
}

#[cfg(not(windows))]
pub fn available() -> bool {
    false
}

/// Is Everything installed (running, or in its usual folder)?
pub fn installed() -> bool {
    available()
        || ["ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|dir| PathBuf::from(dir).join(r"Everything\Everything.exe").exists())
}

/// Install it with winget, in a console window you can watch (it asks for admin there).
pub fn install() {
    crate::win::shell_open("cmd.exe", "open", Some("/k winget install --id voidtools.Everything -e && echo. && echo Done: start Everything, then search in Tabscape."));
}

#[cfg(windows)]
fn everything_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe {
        [w!("EVERYTHING_TASKBAR_NOTIFICATION"), w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)")]
            .into_iter()
            .find_map(|class| FindWindowW(class, None).ok().filter(|h| !h.is_invalid()))
    }
}

/// Files matching `q` (what was typed, lower case), best first, and how many match in all.
/// None if Everything isn't running or doesn't answer (then use our own index).
pub fn search(q: &str, max: usize) -> Option<(Vec<Hit>, usize)> {
    let q = q.trim();
    if q.is_empty() || !available() {
        return None;
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let first = words[0].trim_matches('"');
    // 1. names that start with what you typed (they come first), 2. everything else that
    // matches, most recently changed first
    let starts = ask(format!("startwith:\"{}\" {} {EXCLUDE}", first.replace('"', ""), words[1..].join(" ")), 60, SORT_NAME_ASCENDING);
    let (all, total) = ask(format!("{q} {EXCLUDE}"), 200, SORT_DATE_MODIFIED_DESCENDING)?;
    let mut list: Vec<Hit> = starts.map(|(s, _)| s).unwrap_or_default();
    for h in all {
        if !list.iter().any(|x| x.path == h.path) {
            list.push(h);
        }
    }
    // same order as our own index: starts with it > a word starts with it > contains it;
    // your own files first; folders before files; then Everything's order (recent first)
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let mut ranked: Vec<(u8, bool, bool, usize, Hit)> = list
        .into_iter()
        .enumerate()
        .map(|(i, h)| {
            let l = h.name.to_lowercase();
            let rank = if l.starts_with(q) {
                0
            } else if l.starts_with(first) {
                1
            } else if l.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(first)) {
                2
            } else {
                3
            };
            let mine = home.as_ref().is_some_and(|hm| h.path.starts_with(hm));
            (rank, !mine, !h.dir, i, h)
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    let hits = ranked.into_iter().take(max).map(|r| r.4).collect();
    Some((hits, total))
}

fn ask(search: String, max: u32, sort: u32) -> Option<(Vec<Hit>, usize)> {
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Request>();
        std::thread::Builder::new().name("everything".into()).spawn(move || worker(rx)).ok();
        Mutex::new(tx)
    });
    let (reply, answer) = channel();
    worker.lock().ok()?.send(Request { search, max, sort, reply }).ok()?;
    answer.recv_timeout(Duration::from_millis(800)).ok().flatten()
}

#[cfg(not(windows))]
fn worker(_: Receiver<Request>) {}

#[cfg(windows)]
thread_local! {
    static REPLY: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(windows)]
unsafe extern "system" fn wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_COPYDATA};
    if msg == WM_COPYDATA && lparam.0 != 0 {
        let cds = &*(lparam.0 as *const COPYDATASTRUCT);
        if cds.dwData == REPLY_TAG as usize && !cds.lpData.is_null() {
            let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize).to_vec();
            REPLY.with(|r| *r.borrow_mut() = Some(bytes));
            return LRESULT(1);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(windows)]
fn worker(rx: Receiver<Request>) {
    use std::time::Instant;
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: instance.into(), lpszClassName: w!("TabscapeEverythingReply"), ..Default::default() };
        RegisterClassW(&class);
        match CreateWindowExW(Default::default(), w!("TabscapeEverythingReply"), w!(""), Default::default(), 0, 0, 0, 0, HWND_MESSAGE, None, instance, None) {
            Ok(h) => h,
            Err(_) => return,
        }
    };
    for req in rx {
        let answer = (|| -> Option<(Vec<Hit>, usize)> {
            let target = everything_window()?;
            // EVERYTHING_IPC_QUERY2, then the search text (UTF-16, ends in 0)
            let mut packet: Vec<u8> = Vec::new();
            for v in [hwnd.0 as usize as u32, REPLY_TAG, 0, 0, req.max, REQUEST_FILE_NAME | REQUEST_PATH, req.sort] {
                packet.extend_from_slice(&v.to_le_bytes());
            }
            for c in req.search.encode_utf16().chain(Some(0)) {
                packet.extend_from_slice(&c.to_le_bytes());
            }
            let cds = COPYDATASTRUCT { dwData: COPYDATA_QUERY2W, cbData: packet.len() as u32, lpData: packet.as_mut_ptr() as *mut _ };
            REPLY.with(|r| *r.borrow_mut() = None);
            let sent = unsafe { SendMessageTimeoutW(target, WM_COPYDATA, WPARAM(hwnd.0 as usize), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 500, None) };
            if sent.0 == 0 {
                return None;
            }
            // wait for the reply (it comes back as a message to our window)
            let start = Instant::now();
            loop {
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if let Some(bytes) = REPLY.with(|r| r.borrow_mut().take()) {
                    return parse(&bytes);
                }
                if start.elapsed() > Duration::from_millis(700) {
                    return None;
                }
                unsafe {
                    MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
                }
            }
        })();
        let _ = req.reply.send(answer);
    }
}

/// EVERYTHING_IPC_LIST2: totitems, numitems, offset, request_flags, sort_type, then
/// numitems × (flags, data_offset); each item's data is the name then the path, each a
/// length (in characters) and the text with its ending 0.
fn parse(b: &[u8]) -> Option<(Vec<Hit>, usize)> {
    let u32_at = |at: usize| -> Option<u32> { b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])) };
    let text_at = |at: usize| -> Option<(String, usize)> {
        let len = u32_at(at)? as usize;
        let start = at + 4;
        let raw = b.get(start..start + len * 2)?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((String::from_utf16_lossy(&units), start + (len + 1) * 2))
    };
    let total = u32_at(0)? as usize;
    let count = u32_at(4)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let item = 20 + i * 8;
        let flags = u32_at(item)?;
        let data = u32_at(item + 4)? as usize;
        let (name, next) = text_at(data)?;
        let (path, _) = text_at(next)?;
        let full = PathBuf::from(&path).join(&name);
        out.push(Hit { name, path: full, dir: flags & IPC_FOLDER != 0, pinned: false });
    }
    Some((out, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_reply() {
        // two items: a folder "Music" in C:\Users\me and a file "a.txt" in D:\x
        let mut b = Vec::new();
        let text = |s: &str| -> Vec<u8> {
            let mut v = (s.encode_utf16().count() as u32).to_le_bytes().to_vec();
            for c in s.encode_utf16().chain(Some(0)) {
                v.extend_from_slice(&c.to_le_bytes());
            }
            v
        };
        let d1: Vec<u8> = [text("Music"), text("C:\\Users\\me")].concat();
        let d2: Vec<u8> = [text("a.txt"), text("D:\\x")].concat();
        let base = 20 + 2 * 8;
        for v in [7u32, 2, 0, 3, 1, 1, base as u32, 0, (base + d1.len()) as u32] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&d1);
        b.extend_from_slice(&d2);
        let (hits, total) = parse(&b).unwrap();
        assert_eq!(total, 7);
        assert_eq!(hits.len(), 2);
        assert!(hits[0].dir && hits[0].name == "Music");
        assert_eq!(hits[1].path, PathBuf::from("D:\\x").join("a.txt"));
        assert!(!hits[1].dir);
    }
}
