//! Everything that talks to Windows: listing app windows, icons, focusing/closing,
//! virtual desktops (via the winvd crate), monitors, window styling, autostart.

use std::collections::HashMap;
use std::ffi::c_void;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

// ===================== app windows =====================

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub exe: Option<String>,
    pub desktop: u32,
}

/// App windows on all virtual desktops (like Alt+Tab), top-most first.
pub fn list_windows(exclude: &[isize], current: u32) -> Vec<WinInfo> {
    let mut handles: Vec<isize> = Vec::new();
    unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<isize>);
        v.push(h.0 as isize);
        TRUE
    }
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut handles as *mut _ as isize));
    }

    let me = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    for h in handles {
        if exclude.contains(&h) {
            continue;
        }
        // Never list our own windows (panel, widgets, settings, snap picker)
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd(h), Some(&mut pid));
        }
        if pid == me {
            continue;
        }
        let w = hwnd(h);
        unsafe {
            if !IsWindowVisible(w).as_bool() {
                continue;
            }
            if GetWindow(w, GW_OWNER).map_or(false, |o| !o.is_invalid()) {
                continue; // dialogs / popups
            }
            let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 {
                continue;
            }
            if is_overlay(w, ex) {
                continue;
            }
        }

        let desktop = winvd::get_desktop_by_window(w).and_then(|d| d.get_index()).ok();
        let pinned = winvd::is_pinned_window(w).unwrap_or(false);

        // Cloaked by the shell = on another virtual desktop (keep). Any other cloak = hidden app (skip).
        let mut cloaked: u32 = 0;
        unsafe {
            let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
        }
        if cloaked != 0 && (cloaked != DWM_CLOAKED_SHELL || desktop.is_none()) {
            continue;
        }

        let title = window_text(w);
        if title.is_empty() || class_name(w) == "Progman" {
            continue;
        }
        let desktop = if pinned { current } else { desktop.unwrap_or(current) };
        out.push(WinInfo { hwnd: h, title, exe: exe_path(w), desktop });
    }
    out
}

/// Overlays (FPS / hardware meters like Clean Meter, game and chat overlays, on-screen
/// keyboards...) aren't apps you switch to: Alt+Tab leaves most of them out too.
unsafe fn is_overlay(w: HWND, ex: u32) -> bool {
    const TRANSPARENT: u32 = 0x0000_0020; // clicks go through it
    const NOACTIVATE: u32 = 0x0800_0000; // never takes focus
    const APPWINDOW: u32 = 0x0004_0000; // asks for a taskbar button
    const TOPMOST: u32 = 0x0000_0008;
    const LAYERED: u32 = 0x0008_0000;
    const CAPTION: u32 = 0x00C0_0000;
    let style = GetWindowLongPtrW(w, GWL_STYLE) as u32;
    if ex & TRANSPARENT != 0 {
        return true;
    }
    if ex & NOACTIVATE != 0 && ex & APPWINDOW == 0 {
        return true;
    }
    // always on top, see-through and without a title bar
    ex & TOPMOST != 0 && ex & LAYERED != 0 && style & CAPTION != CAPTION && ex & APPWINDOW == 0
}

fn window_text(w: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(w);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(w, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// The window in front covers its whole monitor: a fullscreen game or video (not the desktop,
/// not a maximized window). Alt+Tab is then left to Windows, which can always show over it.
pub fn foreground_is_fullscreen() -> bool {
    unsafe {
        let w = GetForegroundWindow();
        if w.0.is_null() || IsZoomed(w).as_bool() || matches!(class_name(w).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(w, &mut r).is_err() {
            return false;
        }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

fn class_name(w: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(w, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn exe_path(w: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

pub fn exe_name(path: &Option<String>) -> String {
    path.as_deref()
        .and_then(|p| p.rsplit('\\').next())
        .map(|n| n.trim_end_matches(".exe").trim_end_matches(".EXE").to_string())
        .unwrap_or_default()
}

// ===================== icons =====================

/// App icons as images, cached per .exe (or per window for UWP apps).
#[derive(Default)]
pub struct IconCache {
    by_exe: HashMap<String, Option<slint::Image>>,
    by_window: HashMap<isize, Option<slint::Image>>,
}

impl IconCache {
    pub fn get(&mut self, info: &WinInfo) -> slint::Image {
        let frame_host = info
            .exe
            .as_deref()
            .map_or(false, |e| e.to_ascii_lowercase().ends_with("applicationframehost.exe"));

        if let (Some(exe), false) = (&info.exe, frame_host) {
            let img = self.by_exe.entry(exe.clone()).or_insert_with(|| icon_from_file(exe)).clone();
            if let Some(img) = img {
                return img;
            }
        }
        self.by_window
            .entry(info.hwnd)
            .or_insert_with(|| icon_from_window(hwnd(info.hwnd)))
            .clone()
            .unwrap_or_default()
    }

    /// Forget windows that have closed.
    pub fn prune(&mut self, open: &[isize]) {
        self.by_window.retain(|h, _| open.contains(h));
    }
}

fn icon_from_file(path: &str) -> Option<slint::Image> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let mut large = HICON::default();
    let mut small = HICON::default();
    unsafe {
        let size = 64u32 | (16u32 << 16);
        SHDefExtractIconW(PCWSTR(wide.as_ptr()), 0, 0, Some(&mut large), Some(&mut small), size).ok().ok()?;
        let img = hicon_to_image(large);
        if !large.is_invalid() {
            let _ = DestroyIcon(large);
        }
        if !small.is_invalid() {
            let _ = DestroyIcon(small);
        }
        img
    }
}

/// A file's or folder's icon as Explorer shows it. By file type (no disk access) and cached,
/// except programs, shortcuts and icon files, which have their own.
pub fn file_icon(path: &std::path::Path, dir: bool) -> slint::Image {
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    thread_local! {
        static CACHE: std::cell::RefCell<HashMap<String, slint::Image>> = Default::default();
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let own = !dir && matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "msc" | "appref-ms");
    let key = if dir { "<dir>".to_string() } else if own { path.to_string_lossy().to_lowercase() } else { format!(".{ext}") };
    if let Some(img) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return img;
    }
    let target = if own { path.to_string_lossy().into_owned() } else if dir { "folder".into() } else { format!("file.{ext}") };
    let wide: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut info = SHFILEINFOW::default();
    // The 48-pixel version from Windows' extra-large icon list (sharp on high-DPI screens,
    // where the 32-pixel one was drawn blurry), else the usual 32-pixel icon.
    let base = if own { SHGFI_SYSICONINDEX } else { SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES };
    let attr = if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let img = unsafe {
        let big = (|| {
            let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), attr, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, base);
            if ok == 0 {
                return None;
            }
            let list: windows::Win32::UI::Controls::IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
            let icon = list.GetIcon(info.iIcon, windows::Win32::UI::Controls::ILD_TRANSPARENT.0).ok()?;
            let img = hicon_to_image(icon);
            let _ = DestroyIcon(icon);
            img
        })();
        big.or_else(|| {
            let flags = if own { SHGFI_ICON | SHGFI_LARGEICON } else { SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES };
            let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), attr, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, flags);
            if ok != 0 && !info.hIcon.is_invalid() {
                let img = hicon_to_image(info.hIcon);
                let _ = DestroyIcon(info.hIcon);
                img
            } else {
                None
            }
        })
    }
    .unwrap_or_default();
    CACHE.with(|c| c.borrow_mut().insert(key, img.clone()));
    img
}

fn icon_from_window(w: HWND) -> Option<slint::Image> {
    unsafe {
        let mut result: usize = 0;
        SendMessageTimeoutW(w, WM_GETICON, WPARAM(ICON_BIG as usize), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut result));
        if result == 0 {
            result = GetClassLongPtrW(w, GCLP_HICON);
        }
        if result == 0 {
            return None;
        }
        hicon_to_image(HICON(result as *mut c_void)) // not ours to destroy
    }
}

unsafe fn hicon_to_image(icon: HICON) -> Option<slint::Image> {
    if icon.is_invalid() {
        return None;
    }
    let mut info = ICONINFO::default();
    GetIconInfo(icon, &mut info).ok()?;
    let color = info.hbmColor;
    let mask = info.hbmMask;

    let result = (|| {
        if color.is_invalid() {
            return None;
        }
        let mut bm = BITMAP::default();
        if GetObjectW(color, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if w <= 0 || h <= 0 {
            return None;
        }
        let pixels = read_bitmap(color, w, h)?;
        let mut rgba = Vec::with_capacity(pixels.len());
        let mut any_alpha = false;
        for px in pixels.chunks_exact(4) {
            any_alpha |= px[3] != 0;
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        // Old-style icon without alpha: use the mask instead
        if !any_alpha {
            let m = read_bitmap(mask, w, h);
            for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
                let transparent = m.as_ref().map_or(false, |m| m[i * 4] != 0);
                px[3] = if transparent { 0 } else { 255 };
            }
        }
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, w as u32, h as u32);
        Some(slint::Image::from_rgba8(buf))
    })();

    if !color.is_invalid() {
        let _ = DeleteObject(color);
    }
    if !mask.is_invalid() {
        let _ = DeleteObject(mask);
    }
    result
}

pub unsafe fn read_bitmap(bmp: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let lines = GetDIBits(dc, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    (lines > 0).then_some(buf)
}

// ===================== actions =====================

pub fn focus_window(h: isize) {
    let w = hwnd(h);
    unsafe {
        if IsIconic(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        // Windows only lets the app that had the last input hand over focus, so press a key
        // first: an unused key code (0xE8), not Alt. A tap of Alt put whichever window was in
        // front into menu mode, and the next letter typed there made the Windows error sound.
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
        };
        SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(w);
    }
}

pub fn close_window(h: isize) {
    unsafe {
        let _ = PostMessageW(hwnd(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Make one of our windows the active one. Opened by the Windows key (no hotkey), Windows
/// won't hand us focus for a plain SetForegroundWindow: the panel then stayed inactive (black
/// where it's see-through) and closed itself a moment later for "losing" focus.
pub fn bring_to_front(h: isize) {
    let w = hwnd(h);
    unsafe {
        if GetForegroundWindow() == w {
            return;
        }
        // an unused key (0xE8) first: the app with the last input may move focus
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
        };
        SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(w);
        if GetForegroundWindow() == w {
            return;
        }
        // still not: borrow the front window's input queue for a moment
        let fg = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(fg, None);
        let ours = windows::Win32::System::Threading::GetCurrentThreadId();
        if theirs != 0 && theirs != ours {
            let _ = AttachThreadInput(ours, theirs, true);
            let _ = BringWindowToTop(w);
            let _ = SetForegroundWindow(w);
            let _ = SetFocus(w);
            let _ = AttachThreadInput(ours, theirs, false);
        }
    }
}

// ===================== virtual desktops =====================

pub fn desktop_count() -> u32 {
    winvd::get_desktop_count().unwrap_or(1).max(1)
}

/// Each desktop's name ("" when it has none), as Windows keeps them (Task View shows them too).
pub fn desktop_names() -> Vec<String> {
    winvd::get_desktops().map(|v| v.iter().map(|d| d.get_name().unwrap_or_default()).collect()).unwrap_or_default()
}

/// Name desktop `i` ("" takes the name away).
pub fn rename_desktop(i: u32, name: &str) -> bool {
    winvd::get_desktop(i).set_name(name.trim()).is_ok()
}

pub fn current_desktop() -> u32 {
    winvd::get_current_desktop().and_then(|d| d.get_index()).unwrap_or(0)
}

/// Switch to desktop `i`. Call it while one of our windows still has focus: if an app on the
/// old desktop has focus, Windows can pull you straight back to it.
pub fn switch_desktop(i: u32) -> bool {
    if current_desktop() == i {
        return true;
    }
    let first = winvd::switch_desktop(i);
    if current_desktop() == i {
        return true;
    }
    // Second try with the taskbar focused, so no app window can hold us on the old desktop
    unsafe {
        if let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), None) {
            let _ = SetForegroundWindow(taskbar);
        }
    }
    let second = winvd::switch_desktop(i);
    let ok = current_desktop() == i;
    if !ok {
        crate::config::log(&format!("Couldn't switch to desktop {}: {first:?} / {second:?}", i + 1));
    }
    ok
}

/// The top-most app window on a desktop (from a list in top-most-first order).
pub fn top_window_on(windows: &[WinInfo], desktop: u32) -> Option<isize> {
    windows.iter().find(|w| w.desktop == desktop && !is_minimized(w.hwnd)).map(|w| w.hwnd)
}

pub fn move_to_desktop(h: isize, i: u32) {
    let _ = winvd::move_window_to_desktop(i, &hwnd(h));
}

pub fn is_pinned(h: isize) -> bool {
    winvd::is_pinned_window(hwnd(h)).unwrap_or(false)
}

pub fn pin(h: isize) {
    let _ = winvd::pin_window(hwnd(h));
}

/// Move desktop `from` to position `to` (both 0-based).
pub fn move_desktop(from: u32, to: u32) {
    if let Err(e) = winvd::move_desktop(from, to) {
        crate::config::log(&format!("Couldn't move desktop {} to {}: {e:?}", from + 1, to + 1));
    }
}

/// Returns the new desktop's number.
pub fn create_desktop() -> Option<u32> {
    winvd::create_desktop().ok().and_then(|d| d.get_index().ok())
}

pub fn remove_desktop(i: u32, fallback: u32) {
    let _ = winvd::remove_desktop(i, fallback);
}

// ===================== monitors =====================

/// Work area (screen minus taskbar) in physical pixels, and its scale (1.0 = 100%).
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
}

pub fn monitor(under_mouse: bool) -> Monitor {
    unsafe {
        let mut pt = POINT::default();
        if under_mouse {
            let _ = GetCursorPos(&mut pt);
        }
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = mi.rcWork;
        Monitor { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top, scale: dx as f32 / 96.0 }
    }
}

/// The monitor containing a point (physical pixels): its work area, full bounds and scale.
pub fn monitor_at(x: i32, y: i32) -> (Monitor, Monitor) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx as f32 / 96.0;
        let m = |r: RECT| Monitor { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top, scale };
        (m(mi.rcWork), m(mi.rcMonitor))
    }
}

// ===================== our own window =====================

/// Rounded corners, a border to match the theme, no taskbar button, and visible on every desktop.
pub fn style_overlay(h: isize, dark: bool, border_bgr: u32) {
    let w = hwnd(h);
    unsafe {
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(w, GWL_EXSTYLE, ex);
        drop_taskbar_button(w);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const c_void, 4);
    }
    set_border(h, dark, border_bgr);
    pin(h);
}

/// Outline colour (0x00BBGGRR) and light/dark window frame, and the current theme's material.
pub fn set_border(h: isize, dark: bool, border_bgr: u32) {
    let w = hwnd(h);
    unsafe {
        let _ = DwmSetWindowAttribute(w, DWMWA_BORDER_COLOR, &border_bgr as *const _ as *const c_void, 4);
        let d: i32 = dark.into();
        let _ = DwmSetWindowAttribute(w, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const _ as *const c_void, 4);
    }
    apply_backdrop(h, BACKDROP.load(std::sync::atomic::Ordering::Relaxed));
}

/// The material behind the panel windows (the theme's): 0 none, 1 Mica, 2 Acrylic, 3 Blur
static BACKDROP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Set the material for windows styled from now on (set_border / style_overlay).
pub fn set_backdrop_kind(kind: u8) {
    BACKDROP.store(kind, std::sync::atomic::Ordering::Relaxed);
}

/// Put Windows' Mica / Acrylic / Blur behind a window (its see-through parts show it), or take
/// it away. Windows 11 22H2+ has Mica and Acrylic built in; on older versions (Windows 10,
/// Windows 11 21H2) Mica falls back to its first version or to Acrylic, and Acrylic / Blur use the
/// older blur-behind effect.
pub fn apply_backdrop(h: isize, kind: u8) {
    use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
    use windows::Win32::UI::Controls::MARGINS;
    const SYSTEMBACKDROP_TYPE: u32 = 38; // DWMWA_SYSTEMBACKDROP_TYPE (22H2+)
    const MICA_EFFECT: u32 = 1029; // Windows 11 21H2
    let w = hwnd(h);
    let set = |attr: u32, v: i32| unsafe {
        DwmSetWindowAttribute(w, DWMWINDOWATTRIBUTE(attr as i32), &v as *const _ as *const c_void, 4).is_ok()
    };
    // the glass shows through the whole window, not just the frame
    let margins = if kind == 0 { MARGINS::default() } else { MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 } };
    unsafe {
        // With the frame pulled over the whole window, Windows would draw the title bar's
        // minimise / maximise / close buttons on it: these windows have none of those.
        let style = GetWindowLongPtrW(w, GWL_STYLE);
        let bare = style & !((WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_CAPTION.0) as isize);
        if bare != style {
            SetWindowLongPtrW(w, GWL_STYLE, bare);
            let _ = SetWindowPos(w, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        let _ = DwmExtendFrameIntoClientArea(w, &margins);
    }
    match kind {
        1 => {
            accent(h, 0, 0);
            if !set(SYSTEMBACKDROP_TYPE, 2) && !set(MICA_EFFECT, 1) {
                accent(h, 4, 0x99_20_1E_1E); // Windows 10: Acrylic instead
            }
        }
        2 => {
            accent(h, 0, 0);
            if !set(SYSTEMBACKDROP_TYPE, 3) {
                accent(h, 4, 0x99_20_1E_1E);
            }
        }
        3 => {
            set(SYSTEMBACKDROP_TYPE, 1);
            accent(h, 3, 0);
        }
        _ => {
            set(SYSTEMBACKDROP_TYPE, 1); // none
            set(MICA_EFFECT, 0);
            accent(h, 0, 0);
        }
    }
}

/// SetWindowCompositionAttribute's accent (undocumented but used everywhere): state 0 off,
/// 3 blur behind, 4 acrylic; `tint` is 0xAABBGGRR.
fn accent(h: isize, state: u32, tint: u32) {
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        tint: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Data {
        attrib: u32,
        data: *mut c_void,
        size: usize,
    }
    type SetWca = unsafe extern "system" fn(HWND, *mut Data) -> BOOL;
    unsafe {
        let Ok(user32) = windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else { return };
        let f: SetWca = std::mem::transmute(f);
        let mut policy = AccentPolicy { state, flags: if state == 4 { 2 } else { 0 }, tint, animation: 0 };
        let mut data = Data { attrib: 19, data: &mut policy as *mut _ as *mut c_void, size: std::mem::size_of::<AccentPolicy>() };
        let _ = f(hwnd(h), &mut data);
    }
}

pub fn is_minimized(h: isize) -> bool {
    unsafe { IsIconic(hwnd(h)).as_bool() }
}

/// Move/resize a window to a zone (fractions of `area`, physical pixels).
pub fn place_window(h: isize, zone: (f32, f32, f32, f32), area: &Monitor) {
    let w = hwnd(h);
    let (zx, zy, zw, zh) = zone;
    unsafe {
        if zw >= 1.0 && zh >= 1.0 {
            let _ = ShowWindow(w, SW_MAXIMIZE);
            return;
        }
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        let x = area.left + (zx * area.width as f32).round() as i32;
        let y = area.top + (zy * area.height as f32).round() as i32;
        let cw = (zw * area.width as f32).round() as i32;
        let ch = (zh * area.height as f32).round() as i32;

        // Windows have invisible resize borders; grow the rect so the visible edges line up
        let (mut l, mut t, mut r, mut b) = (0, 0, 0, 0);
        let mut wr = RECT::default();
        let mut fr = RECT::default();
        if GetWindowRect(w, &mut wr).is_ok()
            && DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut fr as *mut RECT as *mut c_void,
                std::mem::size_of::<RECT>() as u32).is_ok()
        {
            l = fr.left - wr.left;
            t = fr.top - wr.top;
            r = wr.right - fr.right;
            b = wr.bottom - fr.bottom;
        }
        let _ = SetWindowPos(w, None, x - l, y - t, cw + l + r, ch + t + b, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Take a window's button off the taskbar now (the tool-window style alone only counts the next
/// time it's shown; hiding and re-showing it instead takes the keyboard away from it).
unsafe fn drop_taskbar_button(w: HWND) {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    if let Ok(tb) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
        if tb.HrInit().is_ok() {
            let _ = tb.DeleteTab(w);
        }
    }
}

// ===================== start with Windows =====================

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("Tabscape");

/// "Start with Windows" from before the rename (WinOverview): point it at this exe instead.
pub fn move_old_startup() {
    let old = w!("WinOverview");
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, old, RRF_RT_REG_SZ, None, None, None).is_ok() {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, old);
            set_startup(true);
        }
    }
}

pub fn startup_enabled() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn set_startup(on: bool) {
    unsafe {
        if on {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            let value: Vec<u16> = format!("\"{exe}\"").encode_utf16().chain(Some(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_NAME,
                REG_SZ.0,
                Some(value.as_ptr() as *const c_void),
                (value.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
        }
    }
}

// ===================== app lifetime =====================

/// True if this is the only copy running. Waits a bit first when restarting.
pub fn single_instance(wait: bool) -> bool {
    for _ in 0..if wait { 30 } else { 1 } {
        unsafe {
            if let Ok(handle) = CreateMutexW(None, true, w!("Tabscape.SingleInstance")) {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    // Not closed: the mutex is held until the process exits
                    return true;
                }
                let _ = CloseHandle(handle);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// A window's rectangle on screen: (left, top, right, bottom).
pub fn window_rect(h: isize) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(h), &mut r).ok()? };
    Some((r.left, r.top, r.right, r.bottom))
}

/// The mouse position on screen (physical pixels).
pub fn cursor_pos() -> (i32, i32) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (pt.x, pt.y)
}

/// Make `owner` own window `h`: no taskbar button of its own, always in front of its owner,
/// and it goes wherever the owner goes.
pub fn set_owner(h: isize, owner: isize) {
    if h == 0 || owner == 0 {
        return;
    }
    unsafe {
        SetWindowLongPtrW(hwnd(h), GWLP_HWNDPARENT, owner);
    }
}

/// Start an app from its Windows app id (e.g. "Spotify.exe" or "SpotifyAB.SpotifyMusic_...!Spotify").
pub fn open_app(app_id: &str) {
    open_detached(&format!("shell:AppsFolder\\{app_id}"));
}

/// ShellExecute with a verb ("open", "runas", "openas", "properties"...).
pub fn shell_open(target: &str, verb: &str, args: Option<&str>) {
    let t: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let v: Vec<u16> = verb.encode_utf16().chain(Some(0)).collect();
    let a: Option<Vec<u16>> = args.map(|a| a.encode_utf16().chain(Some(0)).collect());
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(v.as_ptr()),
            PCWSTR(t.as_ptr()),
            a.as_ref().map(|a| PCWSTR(a.as_ptr())).unwrap_or(PCWSTR::null()),
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// Open something (an app, file, folder, web page, Settings page) through Explorer, so it
/// isn't a child of Tabscape: Task Manager then shows it as its own app, not under ours.
pub fn open_detached(target: &str) {
    if !run("explorer.exe", &format!("\"{target}\"")) {
        shell_open(target, "open", None);
    }
}

/// Start a program with arguments without it being a child of Tabscape (see above).
pub fn start_detached(exe: &str, args: &str) {
    let line = format!("/c start \"\" \"{exe}\" {args}");
    let t: Vec<u16> = "cmd.exe".encode_utf16().chain(Some(0)).collect();
    let a: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR(a.as_ptr()), None, SW_HIDE) };
    if (r.0 as isize) <= 32 {
        shell_open(exe, "open", (!args.is_empty()).then_some(args));
    }
}

/// Start a program file found by search, the way double-clicking it in Explorer does: from its
/// own folder (many programs look for their settings and files next to themselves and quit
/// without them), and not as a child of Tabscape. `admin`: through the admin prompt.
pub fn run_program(path: &str, admin: bool) {
    let dir = std::path::Path::new(path).parent().map(|d| d.display().to_string()).unwrap_or_default();
    if admin {
        let t: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let d: Vec<u16> = dir.encode_utf16().chain(Some(0)).collect();
        unsafe {
            ShellExecuteW(None, w!("runas"), PCWSTR(t.as_ptr()), None, PCWSTR(d.as_ptr()), SW_SHOWNORMAL);
        }
        return;
    }
    let line = format!("/c start \"\" /D \"{dir}\" \"{path}\"");
    let t: Vec<u16> = "cmd.exe".encode_utf16().chain(Some(0)).collect();
    let a: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let d: Vec<u16> = dir.encode_utf16().chain(Some(0)).collect();
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR(a.as_ptr()), PCWSTR(d.as_ptr()), SW_HIDE) };
    if (r.0 as isize) <= 32 {
        // no command prompt? start it directly (still from its own folder)
        let p: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), None, PCWSTR(d.as_ptr()), SW_SHOWNORMAL);
        }
    }
}

/// Is this a program file (started rather than opened)?
pub fn is_program(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com")
}

/// Hand memory Tabscape isn't using right now back to Windows (while the panel is hidden).
/// It comes back by itself, as needed, when the panel opens.
pub fn trim_memory() {
    unsafe {
        let _ = windows::Win32::System::ProcessStatus::EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Drag a file or folder out of Tabscape (drop it on Explorer, a chat app, a browser...).
/// Returns once it's dropped or the drag is cancelled.
pub fn drag_file(from: isize, path: &str) {
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{IDropSource, OleInitialize, DROPEFFECT_COPY, DROPEFFECT_LINK};
    let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = OleInitialize(None);
        let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(w.as_ptr()), None) else { return };
        let Ok(data) = item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) else { return };
        let _ = SHDoDragDrop(hwnd(from), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_LINK);
    }
}

/// Explorer with the file selected.
pub fn show_in_folder(path: &str) {
    shell_open("explorer.exe", "open", Some(&format!("/select,\"{path}\"")));
}

/// The Properties window of a file or folder.
pub fn properties(path: &str) {
    let t: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SHObjectProperties(None, SHOP_FILEPATH, PCWSTR(t.as_ptr()), PCWSTR::null());
    }
}

/// Put text on the clipboard.
pub fn copy_text(text: &str) {
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    put_clipboard(13 /* CF_UNICODETEXT */, &bytes_of(&w));
}

/// Put files on the clipboard (paste in Explorer copies them).
pub fn copy_files(paths: &[String]) {
    // DROPFILES header, then the paths (UTF-16, each ends in 0, the list ends in another 0)
    let mut list: Vec<u16> = Vec::new();
    for p in paths {
        list.extend(p.encode_utf16());
        list.push(0);
    }
    list.push(0);
    let mut data = Vec::new();
    data.extend_from_slice(&20u32.to_le_bytes()); // pFiles: header size
    data.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    data.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    data.extend_from_slice(&0u32.to_le_bytes()); // fNC
    data.extend_from_slice(&1u32.to_le_bytes()); // fWide
    data.extend_from_slice(&bytes_of(&list));
    put_clipboard(15 /* CF_HDROP */, &data);
}

fn bytes_of(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|c| c.to_le_bytes()).collect()
}

fn put_clipboard(format: u32, data: &[u8]) {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, data.len()) {
            let p = GlobalLock(mem);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
                let _ = GlobalUnlock(mem);
                if SetClipboardData(format, HANDLE(mem.0)).is_err() {
                    let _ = GlobalFree(mem);
                }
            }
        }
        let _ = CloseClipboard();
    }
}

/// Start a program with arguments. False if Windows couldn't.
pub fn run(exe: &str, args: &str) -> bool {
    let t: Vec<u16> = exe.encode_utf16().chain(Some(0)).collect();
    let a: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR(a.as_ptr()), None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// Put the PC to sleep. Windows only allows it with the shutdown privilege turned on. PCs with
/// Modern Standby can't sleep that way: turning the screen off is how they go to standby.
fn sleep() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_ok() {
            let mut luid = LUID::default();
            if LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).is_ok() {
                let tp = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
                };
                if let Err(e) = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None) {
                    log_error(&format!("sleep: shutdown privilege: {e}"));
                }
            }
            let _ = CloseHandle(token);
        }
        if windows::Win32::System::Power::SetSuspendState(false, false, false).as_bool() {
            return;
        }
        let e = windows::core::Error::from_win32();
        log_error(&format!("sleep: SetSuspendState failed ({e}); turning the screen off instead"));
        // SC_MONITORPOWER, 2 = off
        let _ = PostMessageW(HWND(0xffff as _), WM_SYSCOMMAND, WPARAM(0xF170), LPARAM(2));
    }
}

/// Add a line to error.log in %AppData%\Tabscape.
pub fn log_error(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::config::folder().join("error.log")) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Press and let go of one key (media keys...).
pub fn press_key(vk: u16) {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: flags, ..Default::default() } },
    };
    unsafe {
        SendInput(&[key(KEYEVENTF_EXTENDEDKEY), key(KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
    }
}

/// Lock, sleep, restart... (the "sys" search keyword)
pub fn system(what: crate::commands::Sys) {
    use crate::commands::Sys;
    match what {
        Sys::Lock => {
            run("rundll32.exe", "user32.dll,LockWorkStation");
        }
        Sys::Sleep => sleep(),
        Sys::Restart => {
            run("shutdown.exe", "/r /t 0");
        }
        Sys::Shutdown => {
            run("shutdown.exe", "/s /t 0");
        }
        Sys::SignOut => {
            run("shutdown.exe", "/l");
        }
        Sys::EmptyBin => unsafe {
            let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOSOUND);
        },
        Sys::TaskManager => {
            run("taskmgr.exe", "");
        }
    }
}

/// Windows' "Open with" chooser for a file.
pub fn open_with(path: &str) {
    run("rundll32.exe", &format!("shell32.dll,OpenAs_RunDLL {path}"));
}

/// A terminal in that folder: Windows Terminal, or the command prompt without it.
pub fn open_terminal(dir: &str) {
    if !run("wt.exe", &format!("-d \"{dir}\"")) {
        run("cmd.exe", &format!("/K cd /d \"{dir}\""));
    }
}

/// Open a web page in the default browser.
pub fn open_url(url: &str) {
    let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

/// A sound and a small message that doesn't hold anything up (timer finished).
pub fn alert(text: &str) {
    unsafe {
        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONINFORMATION);
    }
    let text = text.to_string();
    std::thread::spawn(move || {
        let t: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        unsafe {
            MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Tabscape"), MB_OK | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND);
        }
    });
}

pub fn message_box(text: &str) {
    let t: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Tabscape"), MB_OK | MB_ICONWARNING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vdesktop_create_and_remove() {
        let initial_count = desktop_count();
        println!("Initial desktop count: {}", initial_count);
        let new_idx = create_desktop();
        println!("Created desktop index: {:?}", new_idx);
        assert!(new_idx.is_some(), "create_desktop failed");
        let count_after_create = desktop_count();
        println!("Count after create: {}", count_after_create);
        assert_eq!(count_after_create, initial_count + 1);

        let created = new_idx.unwrap();
        remove_desktop(created, 0);
        let count_after_remove = desktop_count();
        println!("Count after remove: {}", count_after_remove);
        assert_eq!(count_after_remove, initial_count);
    }
}
