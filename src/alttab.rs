//! When the shortcut is Alt+Tab (the default), it opens the overview instead of Windows'
//! switcher; any other shortcut leaves Alt+Tab to Windows. A shortcut with Alt (e.g. Alt+`) can
//! switch the same way: see `shortcut`. While a new shortcut is being recorded, the hook hands
//! Alt+Tab to the recorder (Windows would keep it from the window).
//!
//! A low-level keyboard hook on its own thread: Alt+Tab opens the overview (nothing highlighted,
//! so you can search), each more Tab moves tile by tile from the current desktop (Shift+Tab goes
//! back), letting go of Alt opens the highlighted window, Esc cancels. Over a fullscreen game or
//! video Alt+Tab stays Windows' own. The hook only hands work to the UI thread (Windows drops a
//! hook that's slow to answer, and sending keys from inside it can make it slow). Admin windows don't send their keys to it: Windows' own Alt+Tab
//! shows over those.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Once;
use std::time::Duration;

use crate::Shared;

static ENABLED: AtomicBool = AtomicBool::new(false);
/// A new shortcut is being recorded (Settings, welcome page)
static RECORDING: AtomicBool = AtomicBool::new(false);
/// Alt is held and Tab opened the switcher
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Tracks Alt key state directly across focus shifts
static ALT_DOWN: AtomicBool = AtomicBool::new(false);
/// Increments on each Alt+Tab session so stale queued UI tasks after Esc are ignored
static SESSION: AtomicU64 = AtomicU64::new(0);
static HOOK_RAW: AtomicIsize = AtomicIsize::new(0);
/// The overview is open (the close key works only then)
static VISIBLE: AtomicBool = AtomicBool::new(false);
/// The close key (Settings): virtual key in the low 16 bits, then Ctrl 1<<16, Alt 1<<17,
/// Shift 1<<18, Win 1<<19. 0: none.
static CLOSE_KEY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const CTRL: u32 = 1 << 16;
const ALT: u32 = 1 << 17;
const SHIFT: u32 = 1 << 18;
const WIN: u32 = 1 << 19;
static STARTED: Once = Once::new();
/// Testing only (env TABSCAPE_ALTTAB_TEST=1): treat simulated keys as real and log each
/// Tab/Alt decision, so the switcher can be driven by a script.
static TEST: AtomicBool = AtomicBool::new(false);

/// Is this shortcut Alt+Tab? ("Alt+Tab", "tab + alt"...)
pub fn is_alt_tab(hotkey: &str) -> bool {
    let mut parts: Vec<String> = hotkey.split('+').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect();
    parts.sort();
    parts == ["alt", "tab"]
}

/// The switcher on (the shortcut is Alt+Tab) or off.
pub fn set(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        ensure_hook();
    }
}

/// The overview opened or closed.
pub fn overview_visible(on: bool) {
    VISIBLE.store(on, Ordering::Relaxed);
}

/// The key that closes the highlighted window while the overview is open ("Win+Q", "Ctrl+W";
/// "" for none). False if it can't be read.
pub fn set_close_key(text: &str) -> bool {
    let key = parse_key(text);
    CLOSE_KEY.store(key.unwrap_or(0), Ordering::Relaxed);
    if key.is_some() {
        ensure_hook();
    }
    key.is_some() || text.trim().is_empty()
}

/// "Win+Q" -> the key and its modifiers (see CLOSE_KEY). Needs one key besides modifiers.
fn parse_key(text: &str) -> Option<u32> {
    let (mut mods, mut vk) = (0u32, None);
    for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= CTRL,
            "alt" => mods |= ALT,
            "shift" => mods |= SHIFT,
            "win" | "windows" | "super" | "meta" => mods |= WIN,
            _ if vk.is_some() => return None,
            p => {
                let c: Vec<char> = p.chars().collect();
                vk = Some(match p {
                    _ if c.len() == 1 && c[0].is_ascii_alphanumeric() => c[0].to_ascii_uppercase() as u32,
                    "delete" | "del" => 0x2E,
                    "backspace" => 0x08,
                    "insert" | "ins" => 0x2D,
                    "end" => 0x23,
                    "home" => 0x24,
                    "space" => 0x20,
                    _ if c[0] == 'f' => match p[1..].parse::<u32>() {
                        Ok(n @ 1..=24) => 0x70 + n - 1,
                        _ => return None,
                    },
                    _ => return None,
                });
            }
        }
    }
    vk.map(|v| v | mods)
}

/// Recording a new shortcut: Alt+Tab goes to the recorder (`crate::record_alt_tab`).
pub fn recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
    if on {
        ensure_hook();
    }
}

fn ensure_hook() {
    TEST.store(std::env::var_os("TABSCAPE_ALTTAB_TEST").is_some(), Ordering::Relaxed);
    stop_raw_keyboard();
    STARTED.call_once(start);
}

/// winit signs the app up for raw keyboard input, and while a window of a process that did has
/// focus, Windows skips that process's own low-level keyboard hook. So once the overview had
/// focus, every Tab after the first (and letting go of Alt) went to Windows' own switcher.
/// Slint reads keys from window messages, not raw input, so take the keyboard back out.
fn stop_raw_keyboard() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE};
        let keyboard = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_REMOVE, hwndTarget: Default::default() };
        if let Err(e) = RegisterRawInputDevices(&[keyboard], std::mem::size_of::<RAWINPUTDEVICE>() as u32) {
            crate::win::log_error(&format!("alt+tab: couldn't stop raw keyboard input: {e}"));
        }
    }
}

/// Testing (env TABSCAPE_ALTTAB_TEST=1): write why windows close to error.log.
pub fn trace(msg: &str) {
    if TEST.load(Ordering::Relaxed) {
        crate::win::log_error(&format!("trace: {msg}"));
    }
}

pub fn switcher_active() -> bool {
    ACTIVE.load(Ordering::Acquire) || ALT_DOWN.load(Ordering::Acquire)
}

/// Tab (or Shift+Tab) with Alt held: the first opens the overview as it is (nothing
/// highlighted, so you can search); each more one moves the highlight on.
fn step(app: &Shared, back: bool, session: u64) {
    if session != SESSION.load(Ordering::Acquire) {
        return;
    }
    if !app.borrow().visible {
        crate::overview::show(app);
        return;
    }
    move_highlight(app, back, true); // tile by tile, desktop by desktop, as on screen
}

/// Highlight the next window: `by_screen`: tile by tile, desktop by desktop (Alt+Tab and the
/// shortcut), otherwise most recently used first.
/// Nothing highlighted yet (show() clears it): the current desktop's first tile (by_screen).
fn move_highlight(app: &Shared, back: bool, by_screen: bool) {
    {
        let mut a = app.borrow_mut();
        let list: Vec<isize> = if by_screen { crate::overview::tile_order(&a) } else { a.windows.iter().map(|w| w.hwnd).collect() };
        if list.is_empty() {
            return;
        }
        let pos = |h: isize| list.iter().position(|&x| x == h);
        // nothing highlighted yet: tile order starts at the current desktop's first tile
        let at = a.selected.and_then(pos).or_else(|| if by_screen { None } else { pos(a.previous) });
        a.selected = Some(list[next_index(list.len(), at, back)]);
    }
    crate::overview::update_model(app);
}

/// One step on from `at` in a list of `n` (n > 0), wrapping round.
fn next_index(n: usize, at: Option<usize>, back: bool) -> usize {
    match at {
        Some(i) => (i as i64 + if back { -1 } else { 1 }).rem_euclid(n as i64) as usize,
        None if back => n - 1,
        None => 0,
    }
}

thread_local! {
    /// The shortcut opened the overview and Alt is still held since; .1: the highlight was moved
    static HOLD: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    static WATCH: slint::Timer = slint::Timer::default();
}

/// The shortcut was pressed (UI thread). A press opens or closes the overview, as always. But
/// with Alt held since it opened, each more press moves the highlight to the next tile (through
/// this desktop's, then on to the next desktop), and letting go of Alt opens it. No hook needed: the hotkey reports each press, a timer watches Alt.
pub fn shortcut(app: &Shared) {
    if HOLD.with(Cell::get).0 && app.borrow().visible {
        HOLD.with(|h| h.set((true, true)));
        move_highlight(app, false, true);
        return;
    }
    crate::overview::toggle(app);
    let uses_alt = app.borrow().config.hotkey.split('+').any(|k| k.trim().eq_ignore_ascii_case("alt"));
    if !(uses_alt && app.borrow().visible && alt_held()) {
        return;
    }
    HOLD.with(|h| h.set((true, false)));
    let weak = Rc::downgrade(app);
    WATCH.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(25), move || {
            if alt_held() {
                return;
            }
            WATCH.with(|t| t.stop());
            let (_, moved) = HOLD.with(|h| h.replace((false, false)));
            if let (true, Some(app)) = (moved, weak.upgrade()) {
                open_highlighted(&app);
            }
        })
    });
}

fn alt_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
    unsafe { GetAsyncKeyState(VK_MENU.0 as i32) < 0 }
}

/// Alt let go: open the highlighted window.
fn commit(app: &Shared, session: u64) {
    // nothing highlighted (only opened): the overview stays open for searching
    if session != SESSION.load(Ordering::Acquire) || app.borrow().selected.is_none() {
        return;
    }
    open_highlighted(app);
}

/// Open the highlighted window (or just close the overview if none is).
fn open_highlighted(app: &Shared) {
    let sel = {
        let a = app.borrow();
        if !a.visible {
            return;
        }
        a.selected
    };
    match sel.and_then(|s| crate::overview::find(app, s as i32)) {
        Some(w) => crate::overview::open_window(app, w),
        None => crate::overview::hide(app),
    }
}

#[cfg(windows)]
fn start() {
    let _ = std::thread::Builder::new()
        .name("alttab".into())
        .spawn(|| unsafe {
            use windows::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
            };
            use windows::Win32::UI::WindowsAndMessaging::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), None, 0) {
                Ok(h) => h,
                Err(e) => {
                    crate::win::log_error(&format!("alt+tab: keyboard hook failed: {e}"));
                    return;
                }
            };
            HOOK_RAW.store(hook.0 as isize, Ordering::Release);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            HOOK_RAW.store(0, Ordering::Release);
            let _ = UnhookWindowsHookEx(hook);
        });
}

#[cfg(not(windows))]
fn start() {}

/// A key Windows doesn't use, pressed while Win is held: Windows then takes the Win key as part
/// of a combination and doesn't open Start when it's let go.
fn mask_win_release() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
    };
    unsafe {
        SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn ctrl_held() -> bool {
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
        };
        GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
            || GetAsyncKeyState(VK_LCONTROL.0 as i32) < 0
            || GetAsyncKeyState(VK_RCONTROL.0 as i32) < 0
    }
}

#[cfg(windows)]
unsafe extern "system" fn proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    let raw_hook = HOOK_RAW.load(Ordering::Acquire);
    let next = || {
        let hhk = if raw_hook != 0 {
            HHOOK(raw_hook as *mut _)
        } else {
            HHOOK(std::ptr::null_mut())
        };
        CallNextHookEx(hhk, code, wparam, lparam)
    };

    let close = CLOSE_KEY.load(Ordering::Relaxed);
    if code != HC_ACTION as i32 || !(ENABLED.load(Ordering::Relaxed) || RECORDING.load(Ordering::Relaxed) || close != 0) || lparam.0 == 0 {
        return next();
    }
    let k = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    let test = TEST.load(Ordering::Relaxed);
    let injected = k.flags.0 & LLKHF_INJECTED.0 != 0 && !test;
    let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let vk = k.vkCode as u16;
    let is_alt = matches!(VIRTUAL_KEY(vk), VK_MENU | VK_LMENU | VK_RMENU);

    let async_alt = GetAsyncKeyState(VK_MENU.0 as i32) < 0;
    if !injected && is_alt {
        ALT_DOWN.store(down, Ordering::Release);
    } else if !async_alt && !down {
        ALT_DOWN.store(false, Ordering::Release);
    }

    let flag = k.flags.0 & LLKHF_ALTDOWN.0 != 0;
    let alt = (flag || async_alt || ALT_DOWN.load(Ordering::Acquire)) && !ctrl_held();
    let active = ACTIVE.load(Ordering::Acquire);
    if test {
        // straight from the hook thread (testing only): shows whether the hook is still called
        let late = windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(k.time);
        let real = k.flags.0 & LLKHF_INJECTED.0 == 0;
        crate::win::log_error(&format!("alttab test: vk={vk:#x} down={down} real={real} alt={alt} flag={flag} async={async_alt} active={active} late={late}ms"));
    }

    // recording a shortcut: Alt+Tab is the new shortcut (Windows would keep it from the window)
    if RECORDING.load(Ordering::Relaxed) && !injected && vk == VK_TAB.0 && alt {
        if down {
            crate::post(|app| crate::record_alt_tab(app));
        }
        return windows::Win32::Foundation::LRESULT(1);
    }
    // the close key, while the overview is open: close the highlighted window
    if close != 0 && VISIBLE.load(Ordering::Relaxed) && !injected && vk as u32 == close & 0xFFFF {
        let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
        let mut mods = 0;
        if held(VK_CONTROL) { mods |= CTRL; }
        if held(VK_MENU) { mods |= ALT; }
        if held(VK_SHIFT) { mods |= SHIFT; }
        if held(VK_LWIN) || held(VK_RWIN) { mods |= WIN; }
        if mods == close & !0xFFFF {
            if down {
                crate::post(move |app| {
                    if mods & WIN != 0 {
                        mask_win_release(); // or letting go of Win would open Start
                    }
                    crate::overview::close_selected(app);
                });
            }
            return windows::Win32::Foundation::LRESULT(1);
        }
    }
    if !ENABLED.load(Ordering::Relaxed) {
        return next();
    }
    // a fullscreen game or video in front: Windows' own Alt+Tab, which always shows over it
    if !injected && vk == VK_TAB.0 && alt && !active && crate::win::foreground_is_fullscreen() {
        return next();
    }
    if !injected && vk == VK_TAB.0 && (alt || (active && !ctrl_held())) {
        if down {
            let was_active = ACTIVE.swap(true, Ordering::AcqRel);
            let session = if !was_active {
                SESSION.fetch_add(1, Ordering::AcqRel) + 1
            } else {
                SESSION.load(Ordering::Acquire)
            };
            let back = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
            crate::post(move |app| {
                step(app, back, session);
            });
        }
        return windows::Win32::Foundation::LRESULT(1);
    }
    if active && vk == VK_ESCAPE.0 {
        if down {
            ACTIVE.store(false, Ordering::Release);
            SESSION.fetch_add(1, Ordering::AcqRel);
            crate::post(|app| crate::overview::hide(app));
        }
        return windows::Win32::Foundation::LRESULT(1);
    }
    if active && !down && is_alt {
        let session = SESSION.load(Ordering::Acquire);
        ACTIVE.store(false, Ordering::Release);
        ALT_DOWN.store(false, Ordering::Release);
        crate::post(move |app| {
            commit(app, session);
        });
    }
    next()
}

#[cfg(test)]
mod tests {
    use super::next_index;

    #[test]
    fn alt_tab_spelled_any_way() {
        assert!(super::is_alt_tab("Alt+Tab"));
        assert!(super::is_alt_tab("tab + ALT"));
        assert!(!super::is_alt_tab("Alt+`"));
        assert!(!super::is_alt_tab("Ctrl+Alt+Tab"));
    }

    #[test]
    fn close_keys() {
        use super::{parse_key, CTRL, SHIFT, WIN};
        assert_eq!(parse_key("Win+Q"), Some('Q' as u32 | WIN));
        assert_eq!(parse_key("ctrl + shift + w"), Some('W' as u32 | CTRL | SHIFT));
        assert_eq!(parse_key("Delete"), Some(0x2E));
        assert_eq!(parse_key("F4"), Some(0x73));
        assert_eq!(parse_key("Ctrl+Alt"), None); // no key
        assert_eq!(parse_key("Q+W"), None);
        assert_eq!(parse_key("Win+Banana"), None);
    }

    #[test]
    fn wraps_round() {
        assert_eq!(next_index(3, Some(0), false), 1); // from the window you're in: the previous one
        assert_eq!(next_index(3, Some(2), false), 0);
        assert_eq!(next_index(3, Some(0), true), 2);
        assert_eq!(next_index(3, None, false), 0);
        assert_eq!(next_index(3, None, true), 2);
        assert_eq!(next_index(1, Some(0), false), 0);
    }
}
