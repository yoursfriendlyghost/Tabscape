//! The overview panel: opening/closing, what's in it, clicks, keyboard, live previews.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::Key;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::layout::{self, Mode, Orient, Rect, Widget};
use crate::thumbs::{self, Px, ThumbSpec};
use crate::win::{self, WinInfo};
use crate::config::Config;
use crate::{free, snap, widget_ui, AppItem, DeskItem, Overview, Shared, WidgetFlags, WidgetSlot};

// ===================== open / close =====================

pub fn toggle(app: &Shared) {
    if app.borrow().visible {
        hide(app);
    } else {
        show(app);
    }
}

pub fn show(app: &Shared) {
    if app.borrow().visible {
        return;
    }
    snap::close(app);
    {
        let mut a = app.borrow_mut();
        let fg = win::foreground();
        if fg != a.hwnd && fg != a.picker_hwnd {
            a.previous = fg;
        }
        a.query.clear();
        a.search.clear();
        a.selected = None;
        a.visible = true;
        crate::alttab::overview_visible(true);
        a.ui.set_renaming(-1);
        crate::apps::refresh(&a.apps);
        crate::files::refresh_recent();
        a.shown_at = Instant::now();
        a.monitor = win::monitor(a.config.open_on_mouse_monitor);
    }
    refresh(app);
    place(app);
    // read browser / Explorer tabs in the background, for search
    crate::tabs::refresh(app.borrow().windows.iter().map(|w| (w.hwnd, w.exe.clone())).collect());

    let ui = app.borrow().ui.clone_strong();
    ui.set_shown(false);
    ui.set_dragging(false);
    ui.set_thumbs_on(false);
    let _ = ui.show();

    let mut h = app.borrow().hwnd;
    if h == 0 {
        h = window_handle(ui.window());
        if h != 0 {
            let (dark, border) = (app.borrow().theme.dark, app.borrow().theme.border_bgr());
            win::style_overlay(h, dark, border);
            app.borrow_mut().hwnd = h;
        }
    }
    if h != 0 {
        win::bring_to_front(h);
    }
    ui.invoke_focus_keys();
    free::show(app);
    if h != 0 {
        win::bring_to_front(h); // the panel keeps the keyboard
    }
    let ui2 = ui.clone_strong();
    Timer::single_shot(Duration::from_millis(16), move || ui2.set_shown(true));
    sync_thumbs_later(app, 210); // once the panel has slid into place
    widget_ui::panel_opened(app);

    // Close when another window takes focus (clicking outside, Alt+Tab, Start menu...)
    let weak = Rc::downgrade(app);
    // only once it has really had focus (if Windows didn't hand it over, don't close it)
    let had = std::cell::Cell::new(false);
    app.borrow().focus_watch.start(TimerMode::Repeated, Duration::from_millis(60), move || {
        let Some(app) = weak.upgrade() else { return };
        let lost = {
            let a = app.borrow();
            let fg = win::foreground();
            if a.hwnd != 0 && (fg == a.hwnd || fg == a.stack_hwnd) {
                had.set(true);
            }
            if !had.get() {
                if a.shown_at.elapsed() < Duration::from_millis(1500) && a.hwnd != 0 {
                    win::bring_to_front(a.hwnd); // keep asking for a moment
                }
                return;
            }
            let fg_now = win::foreground();
            let switcher_on = crate::alttab::switcher_active();
            let shell_blip = switcher_on && fg_now != a.hwnd;
            if shell_blip && a.hwnd != 0 {
                win::bring_to_front(a.hwnd);
            }
            // a stack opening: its window may not be known yet (stack::adopt_window)
            let stack_unknown = a.stack_open.is_some() && a.stack_hwnd == 0;
            a.visible
                && a.hwnd != 0
                && !stack_unknown
                && a.shown_at.elapsed() > Duration::from_millis(350)
                && !a.ui.get_dragging()
                && !a.editing
                && !shell_blip
                && fg_now != a.hwnd
                && fg_now != a.stack_hwnd
                && !free::hwnds(&a).contains(&fg_now)
        };
        if lost {
            let a = app.borrow();
            crate::alttab::trace(&format!("panel lost focus: fg={:#x} panel={:#x} stack={:#x}", win::foreground(), a.hwnd, a.stack_hwnd));
            drop(a);
            hide(&app);
        }
    });
}

pub fn hide(app: &Shared) {
    crate::alttab::trace("hide");
    crate::stack::close(app);
    if app.borrow().editing {
        finish_edit(app);
    }
    widget_ui::panel_closed(app);
    free::hide(app);
    let ui = {
        let mut a = app.borrow_mut();
        a.visible = false;
        crate::alttab::overview_visible(false);
        a.focus_watch.stop();
        a.thumb_timer.stop();
        a.hover_timer.stop();
        a.hover_id = 0;
        a.thumbs.clear();
        if let Some(p) = a.popup.as_mut() {
            p.hide();
        }
        a.ui.clone_strong()
    };
    ui.set_shown(false);
    ui.set_dragging(false);
    ui.set_thumbs_on(false);
    ui.set_stack_open(false);
    // let it fade out (ui/app.slint: 90 ms), then hide the window, unless it was opened again
    let weak = Rc::downgrade(app);
    Timer::single_shot(Duration::from_millis(95), move || {
        if let Some(app) = weak.upgrade() {
            let still_closed = !app.borrow().visible;
            if still_closed {
                let ui = app.borrow().ui.clone_strong();
                let _ = ui.hide();
            }
        }
    });
    // a moment later, if it's still closed: give the memory back
    let weak = Rc::downgrade(app);
    Timer::single_shot(Duration::from_secs(3), move || {
        if weak.upgrade().is_some_and(|app| !app.borrow().visible) {
            win::trim_memory();
        }
    });
}

/// Hide the overview, then do something (switch desktop, focus an app...).
fn hide_then(app: &Shared, then: impl FnOnce() + 'static) {
    hide(app);
    Timer::single_shot(Duration::from_millis(10), then);
}

pub fn window_handle(window: &slint::Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Size the window to the panel and put it where it belongs: the spot picked in edit mode,
/// or centred near the top of the screen.
fn place(app: &Shared) {
    let a = app.borrow();
    let m = &a.monitor;
    let (w, h) = (a.layout.width, a.layout.height);
    let pw = (w * m.scale) as i32;
    let ph = (h * m.scale) as i32;
    let c = &a.config;
    let (x, y) = if c.panel_x >= 0.0 && c.panel_y >= 0.0 {
        // Fractions of the free space, so it stays on screen whatever the panel's size
        let x = m.left + ((m.width - pw).max(0) as f64 * c.panel_x).round() as i32;
        let y = m.top + ((m.height - ph).max(0) as f64 * c.panel_y).round() as i32;
        (x, y)
    } else {
        let x = m.left + (m.width - pw) / 2;
        let mut y = m.top + (m.height as f64 * c.top_margin_percent / 100.0) as i32;
        if y + ph > m.top + m.height {
            y = (m.top + m.height - ph).max(m.top);
        }
        (x, y)
    };
    a.ui.window().set_position(slint::PhysicalPosition::new(x, y));
    a.ui.window().set_size(slint::LogicalSize::new(w, h));
    drop(a);
    let mut a = app.borrow_mut();
    a.panel_rect = (x, y, pw, ph);
    a.search_placed = false;
}

/// Resize to the panel without moving it (edit mode), but keep it on screen.
/// Search results (the desktops stepped aside) are centred on the screen instead.
fn resize_in_place(app: &Shared) {
    {
        let a = app.borrow();
        let search_mode = !a.query.is_empty() && !a.editing;
        let was_search = a.search_placed;
        drop(a);
        if search_mode {
            place_search(app);
            return;
        }
        if was_search && !app.borrow().editing {
            app.borrow_mut().search_placed = false;
            place(app); // back to the overview's own spot
            return;
        }
    }
    let a = app.borrow();
    let win = a.ui.window();
    let scale = win.scale_factor();
    let (w, h) = (a.layout.width, a.layout.height);
    let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
    let pos = win.position();
    let (work, _) = win::monitor_at(pos.x + pw / 2, pos.y + 10);
    let x = pos.x.clamp(work.left, (work.left + work.width - pw).max(work.left));
    let y = pos.y.clamp(work.top, (work.top + work.height - ph).max(work.top));
    if (x, y) != (pos.x, pos.y) {
        win.set_position(slint::PhysicalPosition::new(x, y));
    }
    win.set_size(slint::LogicalSize::new(w, h));
}

/// Search mode: centred across the screen, the search bar staying at the height it was.
fn place_search(app: &Shared) {
    let a = app.borrow();
    let m = &a.monitor;
    let (w, h) = (a.layout.width, a.layout.height);
    let (pw, ph) = ((w * m.scale) as i32, (h * m.scale) as i32);
    let x = m.left + (m.width - pw) / 2;
    let y = a.ui.window().position().y.clamp(m.top, (m.top + m.height - ph).max(m.top));
    a.ui.window().set_position(slint::PhysicalPosition::new(x, y));
    a.ui.window().set_size(slint::LogicalSize::new(w, h));
    drop(a);
    let mut a = app.borrow_mut();
    a.panel_rect = (x, y, pw, ph);
    a.search_placed = true;
}

/// Relayout and resize after a change (keeps the spot in edit mode).
fn relayout(app: &Shared) {
    refresh(app);
    if app.borrow().editing {
        resize_in_place(app);
    } else {
        place(app);
    }
    sync_thumbs_later(app, 200);
}

// ===================== contents =====================

fn mode(app: &crate::App) -> Mode {
    if app.config.previews() {
        Mode::Previews
    } else {
        Mode::Icons
    }
}

/// Re-read desktops and windows and rebuild what's shown.
pub fn refresh(app: &Shared) {
    {
        let mut a = app.borrow_mut();
        let count = win::desktop_count();
        let current = win::current_desktop();
        let exclude = [a.hwnd, a.picker_hwnd];
        let mut windows = win::list_windows(&exclude, current);
        windows.retain(|w| w.desktop < count);

        let open: Vec<isize> = windows.iter().map(|w| w.hwnd).collect();
        a.icons.prune(&open);
        if a.selected.is_some_and(|s| !open.contains(&s)) {
            a.selected = None;
        }
        a.windows = windows;
        a.current = current;
        a.desk_count = count;
        a.desk_names = win::desktop_names();
    }
    rebuild(app);
}

/// One grid of every window, instead of a tile per desktop.
pub fn one_grid(a: &crate::App) -> bool {
    a.config.one_desktop
}

/// Group the windows into cells and work out the layout (no re-reading from Windows).
///
/// Same-app windows on a desktop share one cell (a stack). Windows come top-most (most recently
/// used) first, so each stack's top card is its most recent window, and stacks are in
/// most-recent order too. While searching, matching windows get a cell of their own, and the
/// others are dimmed, hidden, or put after the matches (Settings > Search).
fn rebuild(app: &Shared) {
    let mut a = app.borrow_mut();
    // Searching: just the search bar and the results (the desktops and widgets step aside)
    if !a.query.is_empty() && !a.editing {
        a.stacks = Vec::new();
        let max_w = a.monitor.width as f32 / a.monitor.scale - 24.0;
        let w = a.overview_w;
        a.layout = layout::search_only(w, max_w);
        drop(a);
        update_model(app);
        return;
    }
    let single = one_grid(&a);
    let count = if single { 1 } else { a.desk_count.max(1) };
    let query = win_query(&a);
    let searching = !query.is_empty();
    let (hide, sort) = (searching && a.config.search_hides(), searching && a.config.search_sorts());

    let mut stacks: Vec<Vec<Stack>> = Vec::with_capacity(count as usize);
    let mut room: Vec<usize> = Vec::with_capacity(count as usize);
    for d in 0..count {
        let here = a.windows.iter().filter(|w| single || w.desktop == d);
        let mut list: Vec<Stack> = Vec::new();
        let mut plain = 0; // cells there'd be without a search (keeps the tile's size while hiding)
        let mut seen = std::collections::HashSet::new();
        for w in here {
            let app_key = w.exe.as_deref().map(str::to_lowercase).unwrap_or_else(|| format!("#{}", w.hwnd));
            if seen.insert(app_key.clone()) {
                plain += 1;
            }
            let hit = searching && matches(&a.config, w, &query);
            if hide && !hit {
                continue;
            }
            let key = if hit { format!("#{}", w.hwnd) } else { app_key.clone() };
            match list.iter_mut().find(|s| s.key == key) {
                Some(s) => s.members.push(w.hwnd),
                None => list.push(Stack { top: w.clone(), members: vec![w.hwnd], key }),
            }
        }
        let mut list = split_small(list, a.config.stack_after, &a.windows);
        if sort {
            // matches first, otherwise in the same order
            list.sort_by_key(|s| !matches(&a.config, &s.top, &query));
        }
        room.push(if hide { plain } else { 0 });
        stacks.push(list);
    }
    let counts: Vec<usize> = stacks.iter().map(|s| s.len()).collect();
    a.stacks = stacks;
    let max_w = a.monitor.width as f32 / a.monitor.scale - 24.0;
    let max_h = a.monitor.height as f32 / a.monitor.scale - 24.0;
    // Free layout: the widgets are their own windows (src/free.rs), not in the panel
    let widgets = if a.config.free() { Vec::new() } else { a.config.widget_list() };
    let opts = layout::Options {
        apps: &counts,
        room: &room,
        single,
        per_row: a.config.desktops_per_row as usize,
        mode: mode(&a),
        orient: if a.config.desktops_vertical() { Orient::Vertical } else { Orient::Horizontal },
        widgets: &widgets,
        widgets_first: a.config.widgets_first,
        max_w,
        max_h,
        top: if a.editing {
            layout::EDIT_BAR
        } else if searching {
            layout::SEARCH_BAR
        } else {
            0.0
        },
        widget_w: a.config.widget_size_px().0,
        widget_h: a.config.widget_size_px().1,
        results: searching,
    };
    a.layout = layout::compute(&opts);
    a.overview_w = a.layout.width;
    drop(a);
    update_model(app);
}

/// The open windows that match the search, top-most first, with the matching tab if a tab
/// matched (for the left list of results).
fn window_hits(a: &crate::App) -> Vec<(WinInfo, Option<String>)> {
    let q = win_query(a);
    if q.is_empty() {
        return Vec::new();
    }
    a.windows.iter().filter(|w| matches(&a.config, w, &q)).map(|w| (w.clone(), tab_hit(&a.config, w, &q))).collect()
}

/// Windows of the same app on one desktop, shown as one cell. `top` is the most recent one.
#[derive(Clone)]
pub struct Stack {
    pub top: WinInfo,
    pub members: Vec<isize>,
    /// The app (its .exe path, lower case)
    pub key: String,
}

/// An app with only a few windows on a desktop (`limit` or fewer): each its own tile. More
/// than that stay one stack (Settings: "Stack an app's windows"; 1 = always stack).
fn split_small(list: Vec<Stack>, limit: u32, windows: &[WinInfo]) -> Vec<Stack> {
    let limit = limit.max(1) as usize;
    list.into_iter()
        .flat_map(|s| {
            if s.members.len() > 1 && s.members.len() <= limit {
                s.members
                    .iter()
                    .filter_map(|h| windows.iter().find(|w| w.hwnd == *h))
                    .map(|w| Stack { top: w.clone(), members: vec![w.hwnd], key: format!("#{}", w.hwnd) })
                    .collect()
            } else {
                vec![s]
            }
        })
        .collect()
}

#[cfg(test)]
mod stack_tests {
    use super::{split_small, Stack};
    use crate::win::WinInfo;

    fn app(n: usize) -> (Vec<WinInfo>, Stack) {
        let ws: Vec<WinInfo> = (1..=n as isize).map(|h| WinInfo { hwnd: h, title: String::new(), exe: Some("a.exe".into()), desktop: 0 }).collect();
        let s = Stack { top: ws[0].clone(), members: ws.iter().map(|w| w.hwnd).collect(), key: "a.exe".into() };
        (ws, s)
    }

    #[test]
    fn stack_limit() {
        let (ws, s) = app(3);
        assert_eq!(split_small(vec![s.clone()], 1, &ws).len(), 1); // 1: always stack
        assert_eq!(split_small(vec![s.clone()], 2, &ws).len(), 1); // 3 > 2: stacked
        assert_eq!(split_small(vec![s.clone()], 3, &ws).len(), 3); // 3 <= 3: own tiles
        assert_eq!(split_small(vec![s], 10, &ws).len(), 3);
        let (ws, s) = app(4);
        assert_eq!(split_small(vec![s], 3, &ws).len(), 1);
    }
}

/// Every tile's window in screen order, starting with the current desktop's: desktop by
/// desktop (wrapping round), each desktop's tiles in order.
pub fn tile_order(a: &crate::App) -> Vec<isize> {
    let n = a.stacks.len();
    (0..n).flat_map(|i| on_desk(a, (a.current as usize + i) % n)).map(|w| w.hwnd).collect()
}

/// The cells on desktop `d` (one per stack), top-most first: each stack's top window.
fn on_desk(a: &crate::App, d: usize) -> Vec<&WinInfo> {
    let cells = a.layout.desks.get(d).map_or(0, |k| k.cells.len());
    a.stacks.get(d).map_or(Vec::new(), |s| s.iter().take(cells).map(|s| &s.top).collect())
}

/// How many windows are in the stack whose top window is `hwnd`.
fn stack_size(a: &crate::App, hwnd: isize) -> usize {
    a.stacks.iter().flatten().find(|s| s.top.hwnd == hwnd).map_or(1, |s| s.members.len())
}

/// Push the current windows/search/selection into the UI (no re-reading from Windows).
pub fn update_model(app: &Shared) {
    {
        let mut a = app.borrow_mut();
        let query = win_query(&a);

        // When searching, keep the selection on something that matches
        if !query.is_empty() {
            let sel_hits = a.selected.is_some_and(|s| a.windows.iter().any(|w| w.hwnd == s && matches(&a.config, w, &query)));
            if !sel_hits {
                a.selected = ordered(&a, &query).first().copied();
            }
        }

        let previews = mode(&a) == Mode::Previews;
        let mut desks = Vec::new();
        let plan: Vec<(layout::Desk, Vec<WinInfo>)> = (0..a.layout.desks.len())
            .map(|i| {
                let d = &a.layout.desks[i];
                let desk = layout::Desk { rect: d.rect, cells: d.cells.clone(), more: d.more, more_cell: d.more_cell };
                (desk, on_desk(&a, i).into_iter().cloned().collect())
            })
            .collect();
        for (i, (d, apps_here)) in plan.iter().enumerate() {
            let mut apps = Vec::new();
            for (w, cell) in apps_here.iter().zip(&d.cells) {
                let icon = a.icons.get(w);
                apps.push(AppItem {
                    id: w.hwnd as i32,
                    title: if private(&a.config, w) {
                        win::exe_name(&w.exe).into()
                    } else if let Some(tab) = tab_hit(&a.config, w, &query) {
                        format!("⧉ {tab}").into() // the matching tab, not the one showing
                    } else {
                        w.title.as_str().into()
                    },
                    icon,
                    hit: query.is_empty() || matches(&a.config, w, &query),
                    live: previews && !win::is_minimized(w.hwnd) && !private(&a.config, w),
                    private: private(&a.config, w),
                    count: stack_size(&a, w.hwnd) as i32,
                    x: cell.x,
                    y: cell.y,
                    w: cell.w,
                    h: cell.h,
                });
            }
            desks.push(DeskItem {
                index: i as i32,
                name: a.desk_names.get(i).cloned().unwrap_or_default().into(),
                x: d.rect.x,
                y: d.rect.y,
                w: d.rect.w,
                h: d.rect.h,
                current: !one_grid(&a) && i as u32 == a.current,
                apps: ModelRc::new(VecModel::from(apps)),
                more: d.more as i32,
                more_x: d.more_cell.x,
                more_y: d.more_cell.y,
                more_w: d.more_cell.w,
                more_h: d.more_cell.h,
            });
        }
        let ui = &a.ui;
        ui.set_previews(previews);
        ui.set_single(one_grid(&a));
        ui.set_desks(ModelRc::new(VecModel::from(desks)));
        ui.set_plus_x(a.layout.plus.x);
        ui.set_plus_y(a.layout.plus.y);
        ui.set_plus_w(a.layout.plus.w);
        ui.set_plus_h(a.layout.plus.h);
        ui.set_panel_w(a.layout.width);
        ui.set_panel_h(a.layout.height);
        ui.set_can_close_desk(a.layout.desks.len() > 1);
        let slots: Vec<WidgetSlot> = a
            .layout
            .widgets
            .iter()
            .map(|(k, r)| WidgetSlot { kind: *k as i32, x: r.x, y: r.y, w: r.w, h: r.h })
            .collect();
        ui.set_widget_slots(ModelRc::new(VecModel::from(slots)));
        ui.set_edit_mode(a.editing);
        // edit mode's ✎ checklist: every widget, ticked when it's shown
        let choices: Vec<crate::WidgetChoice> = Widget::ALL
            .into_iter()
            .map(|w| crate::WidgetChoice { name: w.label().into(), on: a.config.has_widget(w) })
            .collect();
        ui.set_widget_choices(ModelRc::new(VecModel::from(choices)));
        ui.set_custom_position(a.config.panel_x >= 0.0 || a.config.widget_groups.iter().any(|g| g.x >= 0.0));
        if ui.get_query() != a.query.as_str() {
            ui.set_query(a.query.as_str().into());
        }
        ui.set_matches(if query.is_empty() { 0 } else { ordered(&a, &query).len() as i32 });
        let _ = &ui;
        let on_windows = a.search.section == crate::search::Section::Windows;
        ui.set_selected_id(if on_windows { a.selected.map_or(0, |s| s as i32) } else { 0 });
        // where the ring goes: the highlighted window's cell, in panel coordinates
        if let Some(sel) = a.selected {
            let spot = (0..a.layout.desks.len()).find_map(|d| {
                let i = on_desk(&a, d).iter().position(|w| w.hwnd == sel)?;
                let desk = &a.layout.desks[d];
                desk.cells.get(i).map(|c| (desk.rect.x + c.x, desk.rect.y + c.y, c.w, c.h))
            });
            if let Some((x, y, w, h)) = spot {
                ui.set_sel_x(x);
                ui.set_sel_y(y);
                ui.set_sel_w(w);
                ui.set_sel_h(h);
            }
        }
        let windows_hit = if query.is_empty() { 0 } else { ordered(&a, &query).len() };
        push_results(&a, windows_hit);
    }
    sync_thumbs(app);
}

/// Does a window match the search? Private apps only by their app name, never their title.
fn matches(c: &Config, w: &WinInfo, query: &str) -> bool {
    let name = win::exe_name(&w.exe).to_lowercase();
    // the app's name, give or take a typo ("dicsord")
    if name.contains(query) || crate::apps::near_name(&name, query) {
        return true;
    }
    if c.is_private(&name) {
        return false;
    }
    // the title, or one of its tabs
    w.title.to_lowercase().contains(query) || crate::tabs::find(w.hwnd, query).is_some()
}

/// While searching: a tab of this window that matches, when its own title doesn't
fn tab_hit(c: &Config, w: &WinInfo, query: &str) -> Option<String> {
    if query.is_empty() || private(c, w) || w.title.to_lowercase().contains(query) || win::exe_name(&w.exe).to_lowercase().contains(query) {
        return None;
    }
    crate::tabs::find(w.hwnd, query)
}

/// Tabs were read (src/tabs.rs): light up the windows whose tabs match the search.
pub fn refresh_matches(app: &Shared) {
    if !app.borrow().visible {
        return;
    }
    rebuild(app);
    resize_in_place(app);
    sync_thumbs_later(app, 200);
}

/// The search text windows are matched against: none of them for ">apps" or "/files".
fn win_query(a: &crate::App) -> String {
    match crate::search::parse(&a.query).0 {
        crate::search::Only::All => a.query.to_lowercase(),
        _ => "\u{1}".into(),
    }
}

pub fn private(c: &Config, w: &WinInfo) -> bool {
    c.is_private(&win::exe_name(&w.exe))
}

/// Shown apps in on-screen order (desktop by desktop), only search matches when searching.
fn ordered(a: &crate::App, query: &str) -> Vec<isize> {
    (0..a.layout.desks.len())
        .flat_map(|d| on_desk(a, d))
        .filter(|w| query.is_empty() || matches(&a.config, w, query))
        .map(|w| w.hwnd)
        .collect()
}

/// Close the highlighted window (Delete, or the close key from Settings).
pub fn close_selected(app: &Shared) {
    if let Some(s) = app.borrow().selected {
        win::close_window(s);
    }
    refresh_soon(app, 300); // the app may ask "save changes?" first
}

pub fn find(app: &Shared, id: i32) -> Option<WinInfo> {
    app.borrow().windows.iter().find(|w| w.hwnd as i32 == id).cloned()
}

pub fn refresh_soon(app: &Shared, ms: u64) {
    let weak = Rc::downgrade(app);
    Timer::single_shot(Duration::from_millis(ms), move || {
        if let Some(app) = weak.upgrade() {
            if app.borrow().visible {
                relayout(&app);
            }
        }
    });
}

// ===================== live previews =====================

fn sync_thumbs_later(app: &Shared, ms: u64) {
    let weak = Rc::downgrade(app);
    app.borrow().thumb_timer.start(TimerMode::SingleShot, Duration::from_millis(ms), move || {
        if let Some(app) = weak.upgrade() {
            sync_thumbs(&app);
        }
    });
}

/// Put a live preview over each app cell ("Live previews" view), or remove them.
fn sync_thumbs(app: &Shared) {
    let mut a = app.borrow_mut();
    let ready = a.visible
        && a.hwnd != 0
        && mode(&a) == Mode::Previews
        && a.shown_at.elapsed() > Duration::from_millis(200)
        && !a.ui.get_dragging();
    if !ready {
        a.thumbs.clear();
        a.ui.set_thumbs_on(false);
        return;
    }

    let scale = a.ui.window().scale_factor();
    let px = |v: f32| (v * scale).round() as i32;
    let query = win_query(&a);
    let mut specs = Vec::new();
    for (i, d) in a.layout.desks.iter().enumerate() {
        for (w, cell) in on_desk(&a, i).into_iter().zip(&d.cells) {
            if win::is_minimized(w.hwnd) || private(&a.config, w) {
                continue;
            }
            let Some((frame, source)) = thumbs::frame_of(w.hwnd) else { continue };
            // The part of the cell under its title strip, in pixels inside our window
            let body = Rect {
                x: d.rect.x + cell.x + 5.0,
                y: d.rect.y + cell.y + layout::PREVIEW_HEADER,
                w: cell.w - 10.0,
                h: cell.h - layout::PREVIEW_HEADER - 5.0,
            };
            let area = Px { left: px(body.x), top: px(body.y), right: px(body.x + body.w), bottom: px(body.y + body.h) };
            let dest = thumbs::fit(area, frame.width(), frame.height());
            let hit = query.is_empty() || matches(&a.config, w, &query);
            specs.push(ThumbSpec { target: w.hwnd, dest, source, opacity: if hit { 255 } else { 55 } });
        }
    }
    let hwnd = a.hwnd;
    a.thumbs.set(hwnd, &specs);
    let on = !a.thumbs.is_empty();
    a.ui.set_thumbs_on(on);
}

// ===================== hover preview (icons view) =====================

fn on_hover(app: &Shared, id: i32, entered: bool, cell: Rect) {
    let mut a = app.borrow_mut();
    let Some(w) = a.windows.iter().find(|w| w.hwnd as i32 == id).cloned() else { return };
    if !entered {
        if a.hover_id == w.hwnd {
            a.hover_id = 0;
            a.hover_timer.stop();
            if let Some(p) = a.popup.as_mut() {
                p.hide();
            }
        }
        return;
    }
    if mode(&a) != Mode::Icons
        || !a.config.hover_preview
        || a.ui.get_dragging()
        || win::is_minimized(w.hwnd)
        || private(&a.config, &w)
    {
        return;
    }
    a.hover_id = w.hwnd;
    let delay = a.config.hover_preview_delay_ms.clamp(0, 3000);
    let weak = Rc::downgrade(app);
    a.hover_timer.start(TimerMode::SingleShot, Duration::from_millis(delay), move || {
        let Some(app) = weak.upgrade() else { return };
        let mut a = app.borrow_mut();
        if !a.visible || a.hover_id != w.hwnd || a.ui.get_dragging() {
            return;
        }
        if a.popup.is_none() {
            let t = a.theme;
            let text = if t.dark { 0x00EAE6E6 } else { 0x00211C1C };
            a.popup = thumbs::HoverPopup::new(a.hwnd, t.panel_bgr(), text, t.dark, t.border_bgr());
        }
        let pos = a.ui.window().position();
        let scale = a.ui.window().scale_factor();
        let anchor = Px {
            left: pos.x + (cell.x * scale) as i32,
            top: pos.y + (cell.y * scale) as i32,
            right: pos.x + ((cell.x + cell.w) * scale) as i32,
            bottom: pos.y + ((cell.y + cell.h) * scale) as i32,
        };
        let (_, screen) = win::monitor_at(anchor.left, anchor.top);
        let screen = Px { left: screen.left, top: screen.top, right: screen.left + screen.width, bottom: screen.top + screen.height };
        if let Some(p) = a.popup.as_mut() {
            p.show(w.hwnd, &w.title, anchor, screen, scale);
        }
    });
}

fn stop_hover(app: &Shared) {
    let mut a = app.borrow_mut();
    a.hover_id = 0;
    a.hover_timer.stop();
    if let Some(p) = a.popup.as_mut() {
        p.hide();
    }
}

// ===================== actions =====================

pub fn open_window(app: &Shared, w: WinInfo) {
    crate::alttab::trace(&format!("open_window {:#x} '{}'", w.hwnd, w.title));
    // found by one of its tabs: switch to that tab too
    let tab = {
        let a = app.borrow();
        let q = win_query(&a);
        tab_hit(&a.config, &w, &q)
    };
    // Switch first, while the panel still has focus (see win::switch_desktop)
    if w.desktop != win::current_desktop() {
        win::switch_desktop(w.desktop);
    }
    hide_then(app, move || {
        win::focus_window(w.hwnd);
        if let Some(tab) = tab {
            crate::tabs::select(w.hwnd, tab);
        }
    });
}

fn switch_to(app: &Shared, desktop: u32) {
    if desktop >= win::desktop_count() {
        return;
    }
    // Switch first, while the panel still has focus, then hand focus to that desktop's top app
    win::switch_desktop(desktop);
    let top = win::top_window_on(&app.borrow().windows, desktop);
    hide_then(app, move || {
        if let Some(h) = top {
            win::focus_window(h);
        }
    });
}

/// Moves the desktop's apps to desktop 1 (or 2, if closing desktop 1), then removes it.
fn close_desktop(app: &Shared, index: u32) {
    let count = win::desktop_count();
    if count <= 1 || index >= count {
        return;
    }
    let fallback = if index == 0 { 1 } else { 0 };
    let on_it: Vec<isize> = app.borrow().windows.iter().filter(|w| w.desktop == index).map(|w| w.hwnd).collect();
    for h in on_it {
        if !win::is_pinned(h) {
            win::move_to_desktop(h, fallback);
        }
    }
    win::remove_desktop(index, fallback);
    refresh_soon(app, 150);
}

fn add_desktop(app: &Shared) -> Option<u32> {
    let d = win::create_desktop();
    refresh_soon(app, 120);
    d
}

fn dropped(app: &Shared, id: i32, x: f32, y: f32) {
    let Some(w) = find(app, id) else { return };
    let (target, on_plus, outside) = {
        let a = app.borrow();
        let l = &a.layout;
        (
            l.desks.iter().position(|d| d.rect.contains(x, y)),
            l.plus.contains(x, y),
            x < 0.0 || y < 0.0 || x >= l.width || y >= l.height,
        )
    };
    let single = one_grid(&app.borrow());
    if let Some(d) = target {
        if !single && d as u32 != w.desktop {
            win::move_to_desktop(w.hwnd, d as u32);
            refresh_soon(app, 60);
            return;
        }
    } else if on_plus {
        if let Some(d) = add_desktop(app) {
            win::move_to_desktop(w.hwnd, d);
            refresh_soon(app, 150);
            return;
        }
    } else if outside {
        snap::open(app, w, x, y);
        return;
    }
    sync_thumbs_later(app, 30); // nothing moved: bring the previews back
}

// ===================== edit mode =====================

pub fn flags(c: &Config) -> WidgetFlags {
    WidgetFlags {
        notes: c.has_widget(Widget::Notes),
        music: c.has_widget(Widget::Music),
        timer: c.has_widget(Widget::Timer),
        weather: c.has_widget(Widget::Weather),
        calendar: c.has_widget(Widget::Calendar),
        battery: c.has_widget(Widget::Battery),
        system: c.has_widget(Widget::System),
    }
}

/// Open the panel (if needed) with the edit toolbar: move it, pick row/column and widgets.
pub fn edit_start(app: &Shared) {
    if !app.borrow().visible {
        show(app);
    }
    app.borrow_mut().editing = true;
    free::set_edit(app, true);
    stop_hover(app);
    relayout(app);
}

/// Save where the panel is now, and leave edit mode.
fn finish_edit(app: &Shared) {
    app.borrow().ui.set_widget_drag(-1);
    let mut a = app.borrow_mut();
    a.editing = false;
    if a.hwnd != 0 {
        if let Some(r) = win::window_rect(a.hwnd) {
            // The toolbar goes away, so measure from just under it
            let scale = a.ui.window().scale_factor();
            let bar = (layout::EDIT_BAR * scale) as i32;
            let (x, y, w, h) = (r.0, r.1 + bar, r.2 - r.0, r.3 - r.1 - bar);
            let (work, _) = win::monitor_at(x + w / 2, y + h / 2);
            let fx = if work.width > w { (x - work.left) as f64 / (work.width - w) as f64 } else { 0.5 };
            let fy = if work.height > h { (y - work.top) as f64 / (work.height - h) as f64 } else { 0.0 };
            a.config.panel_x = fx.clamp(0.0, 1.0);
            a.config.panel_y = fy.clamp(0.0, 1.0);
            // Within a few pixels of the middle: snap to the middle
            let centre = work.left + (work.width - w) / 2;
            if (x - centre).abs() <= (12.0 * scale) as i32 {
                a.config.panel_x = 0.5;
            }
            // the minimal build keeps it centred: only the height moves
            #[cfg(feature = "minimal")]
            {
                a.config.panel_x = 0.5;
            }
        }
    }
    free::save_positions(&mut a);
    let _ = a.config.save();
    drop(a);
    free::set_edit(app, false);
}

fn edit_done(app: &Shared) {
    finish_edit(app);
    {
        let mut a = app.borrow_mut();
        a.monitor = {
            let r = win::window_rect(a.hwnd).unwrap_or_default();
            win::monitor_at((r.0 + r.2) / 2, (r.1 + r.3) / 2).0
        };
    }
    relayout(app);
}

/// Back to the default spots: panel centred near the top, widgets next to it.
pub fn reset_position(app: &Shared) {
    {
        let mut a = app.borrow_mut();
        a.config.panel_x = -1.0;
        a.config.panel_y = -1.0;
        free::reset_positions(&mut a);
        let _ = a.config.save();
    }
    if app.borrow().visible {
        relayout(app);
        free::show(app);
        update_model(app);
    }
}

/// Move the panel (`which` = None) or a capsule (`which` = Some(i)) with the mouse, in edit mode.
/// step: 0 = button pressed, 1 = mouse moved, 2 = button released.
pub fn drag_window(app: &Shared, which: Option<usize>, step: i32) {
    let mut a = app.borrow_mut();
    let position = |a: &crate::App| match which {
        None => Some(a.ui.window().position()),
        Some(i) => a.widget_windows.get(i).map(|c| c.window.window().position()),
    };
    match step {
        0 => {
            if let Some(p) = position(&a) {
                a.moving = Some((which, win::cursor_pos(), (p.x, p.y)));
            }
        }
        1 => {
            let Some((w, (cx, cy), (wx, wy))) = a.moving else { return };
            if w != which {
                return;
            }
            let (nx, ny) = win::cursor_pos();
            let to = slint::PhysicalPosition::new(wx + nx - cx, wy + ny - cy);
            match which {
                None => a.ui.window().set_position(to),
                Some(i) => {
                    if let Some(c) = a.widget_windows.get(i) {
                        c.window.window().set_position(to);
                    }
                }
            }
        }
        _ => a.moving = None,
    }
}

/// Edit mode's ✎ checklist and a widget's ×: add or remove it, save, and show the change.
fn set_widget_now(app: &Shared, w: Widget, on: bool) {
    {
        let mut a = app.borrow_mut();
        a.config.set_widget(w, on);
        if let Err(e) = a.config.save() {
            crate::config::log(&format!("couldn't save the settings: {e}"));
        }
    }
    crate::widget_ui::settings_changed(app);
    if app.borrow().config.free() {
        free::show(app);
        free::set_edit(app, app.borrow().editing);
    }
    relayout(app);
}

/// Edit mode, widgets in the panel: a widget was dropped at (x, y). Dropped on another widget,
/// it takes that one's place (the ones in between move along).
fn widget_moved(app: &Shared, from: usize, x: f32, y: f32) {
    let changed = {
        let mut a = app.borrow_mut();
        let slots = &a.layout.widgets;
        let to = slots.iter().position(|(_, r)| r.contains(x, y));
        match (slots.get(from).map(|(k, _)| *k), to) {
            (Some(kind), Some(to)) if to != from => {
                let mut list = a.config.widget_list();
                if let Some(i) = list.iter().position(|w| *w == kind) {
                    list.remove(i);
                    list.insert(to.min(list.len()), kind);
                    a.config.widgets = list.iter().map(|w| w.key().to_string()).collect();
                    let _ = a.config.save();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    };
    if changed {
        refresh(app);
        resize_in_place(app);
    }
}

/// A desktop was dragged onto another one: move it to that position.
fn desk_dropped(app: &Shared, from: i32, x: f32, y: f32) {
    let target = app.borrow().layout.desks.iter().position(|d| d.rect.contains(x, y));
    if let Some(to) = target {
        if to as i32 != from && from >= 0 {
            win::move_desktop(from as u32, to as u32);
            refresh_soon(app, 80);
        }
    }
}

/// Right-click on an app: hide / show its preview (privacy mode).
fn toggle_private(app: &Shared, id: i32) {
    let Some(w) = find(app, id) else { return };
    let name = win::exe_name(&w.exe);
    if name.is_empty() {
        return;
    }
    {
        let mut a = app.borrow_mut();
        let now_private = !a.config.is_private(&name);
        if now_private {
            a.config.privacy_mode = true;
        }
        a.config.set_private(&name, now_private);
        let _ = a.config.save();
    }
    stop_hover(app);
    update_model(app);
}

// ===================== keyboard =====================

/// Keys that move around the panel. Called before the search box sees a key: true = handled
/// here; false = the search box gets it (typing, Home/End, Ctrl+arrows, Shift-select...).
fn on_key(app: &Shared, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    let k = |key: Key| SharedString::from(key);
    let t = SharedString::from(text);

    if app.borrow().editing {
        if t == k(Key::Escape) || t == k(Key::Return) {
            edit_done(app);
        }
        return true;
    }

    let searching = !app.borrow().query.is_empty();
    if searching {
        if let Some(handled) = search_key(app, text, ctrl, shift, alt) {
            return handled;
        }
    }
    if t == k(Key::Escape) {
        if searching {
            app.borrow_mut().query.clear();
            search_changed(app);
        } else {
            hide(app);
        }
    } else if t == k(Key::Return) {
        let sel = app.borrow().selected;
        // a stack (several windows of one app): open it, like clicking it
        let stack = sel.and_then(|s| app.borrow().stacks.iter().flatten().find(|st| st.top.hwnd == s as isize && st.members.len() > 1).cloned());
        if let Some(s) = stack {
            stop_hover(app);
            crate::stack::open(app, &s);
        } else if let Some(w) = sel.and_then(|s| find(app, s as i32)) {
            open_window(app, w);
        }
    } else if t == k(Key::Tab) || t == k(Key::Backtab) {
        move_selection(app, if shift || t == k(Key::Backtab) { Dir::Left } else { Dir::Right });
    } else if t == k(Key::UpArrow) {
        move_selection(app, Dir::Up);
    } else if t == k(Key::DownArrow) {
        move_selection(app, Dir::Down);
    } else if searching {
        return false; // ←/→, Delete, typing... edit the search text
    } else if t == k(Key::LeftArrow) {
        move_selection(app, Dir::Left);
    } else if t == k(Key::RightArrow) {
        move_selection(app, Dir::Right);
    } else if t == k(Key::Delete) {
        close_selected(app);
    } else if text == " " {
        // nothing (a space doesn't start a search)
    } else if let Some(d) = text.chars().next().filter(|c| ('1'..='9').contains(c) && text.len() == 1) {
        if one_grid(&app.borrow()) {
            return false; // no desktops to jump to: it starts a search
        }
        switch_to(app, d as u32 - '1' as u32);
    } else {
        return false;
    }
    true
}

/// Text typed into the search box.
fn search_edited(app: &Shared, text: &str) {
    app.borrow_mut().query = text.to_string();
    search_changed(app);
}

/// `ws` / `save`: their rows need the workspaces, this desktop's windows and the app list.
fn workspace_rows(a: &mut crate::App) {
    use crate::commands::{Do, Kind, Row};
    let Some((kind, rest)) = crate::commands::detect(&a.query) else { return };
    let row = |name: String, detail: String, act: Do| Row { name, detail, glyph: None, icon: None, act };
    let rows = match kind {
        Kind::Workspace => {
            let found = crate::workspaces::matches(&a.config.workspaces, &rest.to_lowercase());
            if found.is_empty() {
                let none = if a.config.workspaces.is_empty() { "No workspaces yet" } else { "No workspace by that name" };
                vec![row(none.into(), "type save <name> to keep this desktop's apps, or make one in Settings".into(), Do::Nothing)]
            } else {
                let n = |w: &crate::config::Workspace| if w.apps.len() == 1 { "1 app".to_string() } else { format!("{} apps", w.apps.len()) };
                found.into_iter().map(|w| row(w.name.clone(), n(w), Do::OpenWorkspace(w.name.clone(), w.apps.clone()))).collect()
            }
        }
        Kind::Save if !rest.is_empty() => {
            let here = win::current_desktop();
            let exes: Vec<String> = a.windows.iter().filter(|w| w.desktop == here).filter_map(|w| w.exe.clone()).collect();
            let ids = {
                let list = a.apps.lock().unwrap_or_else(|e| e.into_inner());
                crate::workspaces::ids_for(&exes, &list.list)
            };
            let apps = if ids.len() == 1 { "1 app".to_string() } else { format!("{} apps", ids.len()) };
            let name = if crate::workspaces::exists(&a.config.workspaces, &rest) {
                format!("Replace '{rest}' ({apps})")
            } else {
                format!("Save {apps} on this desktop as '{rest}'")
            };
            let act = if ids.is_empty() { Do::Nothing } else { Do::SaveWorkspace { name: rest.clone(), apps: ids } };
            vec![row(name, if matches!(act, Do::Nothing) { "no apps open on this desktop".into() } else { "Enter saves it".into() }, act)]
        }
        _ => return,
    };
    if let Some(c) = a.search.cmd.as_mut() {
        c.rows = rows;
    }
}

/// The search text changed. When the search capsule appears or goes, the panel grows or shrinks
/// (its top edge stays put).
fn search_changed(app: &Shared) {
    rebuild(app);
    {
        let mut a = app.borrow_mut();
        if a.query.is_empty() {
            a.search.clear();
        } else {
            let rows = ((a.layout.results.h - crate::search::HEADER - 6.0) / crate::search::ROW).floor().max(1.0) as usize;
            let query = a.query.clone();
            let (apps, files) = (a.apps.clone(), a.files.clone());
            let (pinned, hidden, uses) = (a.config.pinned_apps.clone(), a.config.hidden_apps.clone(), a.config.app_uses.clone());
            let pinned_files = a.config.pinned_files.clone();
            a.search.update(&query, &apps, &files, rows, &pinned, &pinned_files, &hidden, &uses);
            workspace_rows(&mut a);
            let wins = window_hits(&a);
            let icons: Vec<slint::Image> = {
                let a = &mut *a;
                wins.iter().map(|(w, _)| a.icons.get(w)).collect()
            };
            a.search.set_windows(wins, icons);
            a.search.settle(false);
        }
    }
    update_model(app);
    resize_in_place(app);
    sync_thumbs_later(app, 200);
}

enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Returns whether the selection moved.
fn move_selection(app: &Shared, dir: Dir) -> bool {
    let before = app.borrow().selected;
    {
        let mut a = app.borrow_mut();
        let query = win_query(&a);
        let list = ordered(&a, &query);
        if list.is_empty() {
            return false;
        }
        // Where each listed app sits: (desktop, cell)
        let spot = |h: isize| -> Option<(usize, Rect)> {
            (0..a.layout.desks.len()).find_map(|d| {
                on_desk(&a, d).iter().position(|w| w.hwnd == h).map(|i| (d, a.layout.desks[d].cells[i]))
            })
        };
        let pos = a.selected.and_then(|s| list.iter().position(|&h| h == s));
        let next = match pos {
            None => {
                // Start on the current desktop's first app
                let cur = if one_grid(&a) { 0 } else { a.current as usize };
                list.iter().copied().find(|&h| spot(h).is_some_and(|(d, _)| d == cur)).unwrap_or(list[0])
            }
            Some(p) => {
                let n = list.len() as isize;
                match dir {
                    Dir::Left => list[(p as isize - 1).rem_euclid(n) as usize],
                    Dir::Right => list[(p as isize + 1).rem_euclid(n) as usize],
                    Dir::Up | Dir::Down => {
                        // The app straight above/below in the same desktop, if there is one
                        let (desk, here) = spot(list[p]).unwrap_or_default();
                        let down = matches!(dir, Dir::Down);
                        list.iter()
                            .copied()
                            .filter_map(|h| spot(h).map(|(d, r)| (h, d, r)))
                            .filter(|&(_, d, r)| d == desk && (r.x - here.x).abs() < 1.0 && if down { r.y > here.y } else { r.y < here.y })
                            .min_by(|a, b| (a.2.y - here.y).abs().total_cmp(&(b.2.y - here.y).abs()))
                            .map_or(list[p], |(h, _, _)| h)
                    }
                }
            }
        };
        a.selected = Some(next);
    }
    update_model(app);
    app.borrow().selected != before
}

// ===================== wiring =====================

pub fn wire(app: &Shared) {
    let ui: Overview = app.borrow().ui.clone_strong();
    let w = Rc::downgrade(app);

    macro_rules! with {
        (|$app:ident $(, $arg:ident)*| $body:expr) => {{
            let w = w.clone();
            move |$($arg),*| {
                if let Some($app) = w.upgrade() {
                    let $app = &$app;
                    $body
                }
            }
        }};
    }

    ui.on_desk_clicked(with!(|app, i| {
        if !one_grid(&app.borrow()) {
            switch_to(app, i as u32);
        }
    }));
    ui.on_desk_close(with!(|app, i| close_desktop(app, i as u32)));
    ui.on_desk_renamed(with!(|app, i, name| {
        if !win::rename_desktop(i as u32, &name) {
            crate::config::log("renaming a desktop: Windows said no");
        }
        refresh(app);
    }));
    ui.on_app_clicked(with!(|app, id| {
        // A stack opens in its own window over the panel; a single window opens
        let stack = app.borrow().stacks.iter().flatten().find(|s| s.top.hwnd as i32 == id && s.members.len() > 1).cloned();
        if let Some(s) = stack {
            stop_hover(app);
            crate::stack::open(app, &s);
        } else if let Some(win) = find(app, id) {
            open_window(app, win);
        }
    }));
    ui.on_app_close(with!(|app, id| {
        stop_hover(app);
        // a stack's × closes all of its windows
        let stack = app.borrow().stacks.iter().flatten().find(|s| s.top.hwnd as i32 == id).map(|s| s.members.clone());
        match stack {
            Some(members) => members.into_iter().for_each(win::close_window),
            None => {
                if let Some(win) = find(app, id) {
                    win::close_window(win.hwnd);
                }
            }
        }
        refresh_soon(app, 300); // the app may ask "save changes?" first
    }));
    ui.on_app_hover(with!(|app, id, entered, x, y, cw, ch| on_hover(app, id, entered, Rect { x, y, w: cw, h: ch })));
    ui.on_drag_started(with!(|app, _id| {
        stop_hover(app);
        app.borrow().thumb_timer.stop();
        sync_thumbs(app); // dragging: previews step aside so the dragged icon shows
    }));
    ui.on_app_dropped(with!(|app, id, x, y| dropped(app, id, x, y)));
    ui.on_add_clicked(with!(|app| {
        add_desktop(app);
    }));

    ui.on_edit_start(with!(|app| edit_start(app)));
    ui.on_edit_drag(with!(|app, step| drag_window(app, None, step)));
    ui.on_app_private(with!(|app, id| toggle_private(app, id)));
    ui.on_desk_dropped(with!(|app, from, x, y| desk_dropped(app, from, x, y)));
    ui.on_edit_reset(with!(|app| {
        reset_position(app);
        relayout(app);
    }));
    ui.on_edit_done(with!(|app| edit_done(app)));
    ui.on_widget_moved(with!(|app, from, x, y| widget_moved(app, from as usize, x, y)));
    ui.on_widget_toggle(with!(|app, name, on| {
        if let Some(w) = Widget::ALL.into_iter().find(|w| w.label() == name.as_str()) {
            set_widget_now(app, w, on);
        }
    }));
    ui.on_widget_remove(with!(|app, kind| {
        if let Some(w) = Widget::ALL.into_iter().find(|w| *w as i32 == kind) {
            set_widget_now(app, w, false);
        }
    }));

    ui.on_search_edited(with!(|app, text| search_edited(app, &text)));
    ui.on_result_clicked(with!(|app, section, row| result_clicked(app, section, row as usize, false)));
    ui.on_result_menu(with!(|app, section, row| result_clicked(app, section, row as usize, true)));
    ui.on_menu_clicked(with!(|app, i| menu_clicked(app, i as usize)));
    ui.on_result_drag(with!(|app, section, row| result_drag(app, section, row as usize)));
    ui.on_result_hover(with!(|app, section, row| {
        {
            let mut a = app.borrow_mut();
            if a.search.menu.is_some() || !a.search.browse.is_empty() {
                return; // a menu is open: the mouse doesn't move the highlight under it
            }
            let list = if section == 1 { 0 } else { 1 };
            a.search.section = if section == 1 { Section::Apps } else { Section::Files };
            a.search.index = a.search.scroll[list] + row as usize;
        }
        update_model(app);
    }));
    ui.on_result_scroll(with!(|app, section, delta| {
        // the wheel: about one row per notch (delta > 0 is up)
        let lines = -((delta / crate::search::ROW).round() as i32).clamp(-10, 10);
        let lines = if lines == 0 { -(delta.signum() as i32) } else { lines };
        {
            let mut a = app.borrow_mut();
            let files = a.files.clone();
            a.search.wheel(if section == 1 { 0 } else { 1 }, lines, &files);
        }
        update_model(app);
    }));
    let w1 = w.clone();
    ui.on_key_pressed(move |text, ctrl, shift, alt| match w1.upgrade() {
        Some(app) => on_key(&app, &text, ctrl, shift, alt),
        None => false,
    });
    ui.window().on_close_requested(move || {
        if let Some(app) = w.upgrade() {
            hide(&app);
        }
        slint::CloseRequestResponse::HideWindow
    });
}

// ===================== search: apps and files =====================

use crate::search::{self, Act, Item, Section};

/// Ghost text: the rest of the top app's name, when it starts with what was typed (shown greyed
/// after the text; Tab or → fills it in).
fn ghost(query: &str, st: &search::State) -> String {
    match st.apps.first() {
        Some(top) if st.cmd.is_none() && !query.is_empty() && top.lower.starts_with(&query.to_lowercase()) => {
            top.name.chars().skip(query.chars().count()).collect()
        }
        _ => String::new(),
    }
}

/// Push the apps/files results, the actions menu and the hint line into the UI.
fn push_results(a: &crate::App, windows_hit: usize) {
    let ui = &a.ui;
    let st = &a.search;
    ui.set_ghost(ghost(&a.query, st).into());
    let r = a.layout.results;
    ui.set_results_x(r.x);
    ui.set_results_y(r.y);
    ui.set_results_w(r.w);
    ui.set_results_h(r.h);
    // one list empty (and done looking): the other one takes the whole width
    let left_empty = st.len(Section::Apps) == 0;
    let files_empty = st.cmd.is_none() && st.files.is_empty() && !st.pending;
    let all = st.only == search::Only::All;
    ui.set_show_apps((all || st.only == search::Only::Apps) && !(all && left_empty && !files_empty));
    ui.set_show_files(st.only != search::Only::Apps && !(all && files_empty && !left_empty));
    // only the rows on screen go to the UI (the lists scroll)
    let (a_first, a_n) = st.window(0);
    let (f_first, f_n) = st.window(1);
    // a few rows past each end too, so the list can glide when it scrolls (they're clipped)
    const EXTRA: usize = 4;
    let around = |first: usize, n: usize, len: usize| (first.saturating_sub(EXTRA), (first + n + EXTRA).min(len));
    let (a_from, a_to) = around(a_first, a_n, st.len(Section::Apps));
    let (f_from, f_to) = around(f_first, f_n, st.len(Section::Files));
    // the left list: system actions / Settings pages, open windows, then apps
    let apps: Vec<crate::ResultItem> = (a_from..a_to)
        .filter_map(|i| {
            let selected = st.section == Section::Apps && st.index == i;
            let item = |name: &str, detail: String, icon: slint::Image, glyph: &str| {
                let (pre, hit, post) = search::split_hit(name, &st.text);
                crate::ResultItem { pre: pre.into(), hit: hit.into(), post: post.into(), detail: detail.into(), icon, glyph: glyph.into(), selected, pos: i as i32 }
            };
            Some(match st.left(i)? {
                Item::Cmd(row) => {
                    let detail = if st.armed == Some(i) { format!("Press Enter again: {}", row.name.to_lowercase()) } else { row.detail.clone() };
                    item(&row.name, detail, Default::default(), row.glyph.unwrap_or("\u{E713}"))
                }
                Item::Win(w, tab) => {
                    let icon = st.win_icons.get(st.win_at(i)).cloned().unwrap_or_default();
                    let app_name = win::exe_name(&w.exe);
                    let desk = format!("Desktop {}", w.desktop + 1);
                    match tab {
                        Some(t) => item(&t, format!("Tab in {app_name} · {desk}"), icon, ""),
                        None if private(&a.config, &w) => item(&app_name, format!("Window · {desk}"), icon, ""),
                        None => item(&w.title, format!("Window · {app_name} · {desk}"), icon, ""),
                    }
                }
                Item::App(app) => item(
                    &app.name,
                    match (app.pinned, app.path.is_some()) {
                        (true, true) => "📌 Pinned · App".into(),
                        (true, false) => "📌 Pinned · Store app".into(),
                        (false, true) => "App".into(),
                        (false, false) => "Store app".into(),
                    },
                    app_image(&app),
                    "",
                ),
                Item::File(_) => return None,
            })
        })
        .collect();
    let files: Vec<crate::ResultItem> = st
        .files
        .iter()
        .enumerate()
        .skip(f_from)
        .take(f_to - f_from)
        .map(|(i, f)| {
            let (pre, hit, post) = search::split_hit(&f.name, &st.text);
            crate::ResultItem {
                pre: pre.into(),
                hit: hit.into(),
                post: post.into(),
                detail: {
                    let d = if f.dir { format!("{} · folder", search::short_folder(&f.path)) } else { search::short_folder(&f.path) };
                    if f.pinned { format!("📌 Pinned · {d}").into() } else { d.into() }
                },
                icon: win::file_icon(&f.path, f.dir),
                glyph: "".into(),
                selected: st.section == Section::Files && st.index == i,
                pos: i as i32,
            }
        })
        .collect();
    // a keyword command's rows take the files list's place
    let files = match &st.cmd {
        Some(c) => c
            .rows
            .iter()
            .enumerate()
            .skip(f_from)
            .take(f_to - f_from)
            .map(|(i, row)| crate::ResultItem {
                pre: row.name.as_str().into(),
                hit: "".into(),
                post: "".into(),
                detail: if st.armed == Some(i) { format!("Press Enter again: {}", row.name.to_lowercase()).into() } else { row.detail.as_str().into() },
                icon: row.icon.as_deref().map(|p| win::file_icon(p, false)).unwrap_or_default(),
                // its own icon (an app for kill...), else one for its keyword
                glyph: if row.icon.is_some() { "".into() } else { row.glyph.unwrap_or(crate::commands::kind_glyph(c.kind)).into() },
                selected: st.index == i && st.section == Section::Files,
                pos: i as i32,
            })
            .collect(),
        None => files,
    };
    ui.set_apps_heading(if !st.sys.is_empty() || !st.wins.is_empty() { "TOP RESULTS".into() } else { "APPS".into() });
    ui.set_apps_empty(if st.only == search::Only::Apps && st.text.is_empty() {
        "Pin apps (→ on an app) and the ones you use will show here".into()
    } else {
        "No apps".into()
    });
    ui.set_files_heading(st.cmd.as_ref().map_or("FILES".into(), |c| c.heading.as_str().into()));
    ui.set_files_empty(if st.cmd.is_some() {
        "Nothing matches".into()
    } else if st.only == search::Only::Files && st.text.is_empty() {
        "Pin files and folders (→ on one) and they'll show here".into()
    } else {
        "No files".into()
    });
    ui.set_apps_first(a_first as i32);
    ui.set_files_first(f_first as i32);
    ui.set_apps_sel(if st.section == Section::Apps { st.index as i32 } else { -1 });
    ui.set_files_sel(if st.section == Section::Files { st.index as i32 } else { -1 });
    ui.set_app_results(ModelRc::new(VecModel::from(apps)));
    ui.set_file_results(ModelRc::new(VecModel::from(files)));
    // scroll bars: where the shown rows are, as parts of the whole list (0..1)
    let bar = |first: usize, n: usize, len: usize| -> (f32, f32) {
        if len == 0 || n >= len { (0.0, 1.0) } else { (first as f32 / len as f32, n as f32 / len as f32) }
    };
    let (p, s) = bar(a_first, a_n, st.len(Section::Apps));
    ui.set_apps_bar_pos(p);
    ui.set_apps_bar_size(s);
    let files_len = if st.cmd.is_some() { st.len(Section::Files) } else { st.files_total.max(st.files.len()) };
    let (p, s) = bar(f_first, f_n, files_len);
    ui.set_files_bar_pos(p);
    ui.set_files_bar_size(s);
    let indexed = a.files.read().map(|i| i.len()).unwrap_or(0);
    ui.set_files_note(if st.cmd.is_some() {
        "".into()
    } else if st.pending && st.files.is_empty() {
        "searching…".into()
    } else if indexed == 0 && !st.everything {
        "indexing…".into()
    } else if st.files_total > st.rows {
        format!("{}-{} of {}", f_first + 1, f_first + f_n, st.files_total).into()
    } else {
        "".into()
    });

    // what was found (not shown any more; only "nothing found" uses it)
    let mut parts = Vec::new();
    let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let _ = windows_hit;
    if !st.wins.is_empty() {
        parts.push(plural(st.wins.len(), "window"));
    }
    if !st.apps.is_empty() {
        parts.push(plural(st.apps.len(), "app"));
    }
    if !st.files.is_empty() {
        parts.push(plural(st.files_total, "file"));
    }
    if let Some(c) = &st.cmd {
        parts = vec![match c.kind {
            crate::commands::Kind::Kill => plural(c.rows.len(), "app"),
            crate::commands::Kind::Calc => "calculator".into(),
            crate::commands::Kind::Google | crate::commands::Kind::YouTube => "web search".into(),
            crate::commands::Kind::Run => "run".into(),
            crate::commands::Kind::Set => "settings".into(),
            crate::commands::Kind::Note => "note".into(),
            crate::commands::Kind::Timer => "timer".into(),
            crate::commands::Kind::Index => "file index".into(),
            crate::commands::Kind::Unhide => plural(c.rows.len(), "hidden app"),
            crate::commands::Kind::Tabs => plural(c.rows.len(), "tab"),
            crate::commands::Kind::Workspace => plural(c.rows.len(), "workspace"),
            crate::commands::Kind::Save => "save".into(),
        }];
    }
    // no window, app, file or command row: say so (once the file search has answered)
    ui.set_nothing_found(parts.is_empty() && !st.pending && !st.text.is_empty() && st.cmd.is_none());

    // the menu: a folder's contents, or the actions
    let (open, title, lines, section, row) = if let Some(l) = st.browse.last() {
        let n = l.items.len();
        let start = l.sel.saturating_sub(search::MENU_ROWS / 2).min(n.saturating_sub(search::MENU_ROWS));
        let lines: Vec<crate::ActionLine> = l
            .items
            .iter()
            .enumerate()
            .skip(start)
            .take(search::MENU_ROWS)
            .map(|(i, h)| crate::ActionLine {
                label: h.name.as_str().into(),
                key: if h.dir { "›".into() } else { "".into() },
                icon: win::file_icon(&h.path, h.dir),
                has_icon: true,
                on: i == l.sel,
            })
            .collect();
        let name = l.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| l.dir.display().to_string());
        let title = if n == 0 { format!("{name} · empty") } else { format!("{name} · {}/{n}", l.sel + 1) };
        (true, title, lines, st.section, st.index)
    } else if let Some(m) = st.menu {
        let item = st.current();
        let name = match &item {
            Some(Item::App(a)) => a.name.clone(),
            Some(Item::File(f)) => f.name.clone(),
            Some(Item::Cmd(c)) => c.name.clone(),
            Some(Item::Win(w, tab)) => tab.clone().unwrap_or_else(|| w.title.clone()),
            None => String::new(),
        };
        let lines = search::actions(&item)
            .into_iter()
            .enumerate()
            .map(|(i, act)| crate::ActionLine {
                label: act.label().into(),
                key: format!("Alt+{}", i + 1).into(),
                icon: Default::default(),
                has_icon: false,
                on: i == m,
            })
            .collect();
        (true, name, lines, st.section, st.index)
    } else {
        (false, String::new(), Vec::new(), st.section, st.index)
    };
    ui.set_menu_open(open);
    ui.set_menu_title(title.into());
    ui.set_menu_items(ModelRc::new(VecModel::from(lines)));
    ui.set_menu_section(match section {
        Section::Apps => 1,
        _ => 2,
    });
    let first = if section == Section::Apps { a_first } else { f_first };
    ui.set_menu_row(row.saturating_sub(first) as i32);

    let hint = if let Some((note, at)) = &st.note {
        if at.elapsed() < Duration::from_millis(1500) { note.clone() } else { String::new() }
    } else {
        String::new()
    };
    ui.set_hint(hint.into());
}

/// An app's icon as an image (made once per app).
pub fn app_image(app: &crate::apps::App) -> slint::Image {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, slint::Image>> = Default::default();
    }
    if let Some(img) = CACHE.with(|c| c.borrow().get(&app.parsing).cloned()) {
        return img;
    }
    let img = match &app.icon {
        Some(px) if px.len() == (crate::apps::ICON * crate::apps::ICON * 4) as usize => {
            let n = crate::apps::ICON as u32;
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(px, n, n);
            slint::Image::from_rgba8(buf)
        }
        // a program the file search found: its file's icon
        _ => app.path.as_ref().map(|p| win::file_icon(p, false)).unwrap_or_default(),
    };
    CACHE.with(|c| c.borrow_mut().insert(app.parsing.clone(), img.clone()));
    img
}

/// Do something with a result: things that open close the overview; copying doesn't.
fn act_on(app: &Shared, item: Item, act: Act) {
    if let Item::Cmd(row) = item {
        run_command(app, row, act == Act::Admin);
        return;
    }
    // an open window: switch to it (and its tab), or close it
    if let Item::Win(w, _) = &item {
        if act == Act::CloseWindow {
            win::close_window(w.hwnd);
            refresh_soon(app, 350);
            let weak = Rc::downgrade(app);
            Timer::single_shot(Duration::from_millis(400), move || {
                if let Some(app) = weak.upgrade() {
                    search_changed(&app);
                }
            });
        } else {
            open_window(app, w.clone());
        }
        return;
    }
    // pin / unpin a file or folder: remembered in the settings
    if let (Item::File(f), Act::Pin | Act::Unpin) = (&item, act) {
        let path = f.path.display().to_string();
        {
            let mut s = app.borrow_mut();
            s.config.pinned_files.retain(|p| !p.eq_ignore_ascii_case(&path));
            if act == Act::Pin {
                s.config.pinned_files.push(path);
            }
            let saved = s.config.save();
            if let Err(e) = &saved {
                crate::config::log(&format!("pin file: couldn't save the settings: {e}"));
            }
            s.search.menu = None;
            s.search.note = Some((
                match (act, saved.is_ok()) {
                    (_, false) => "Couldn't save that - see error.log in %AppData%\\Tabscape".to_string(),
                    (Act::Pin, _) => format!("{} pinned - type / to see your pinned files", f.name),
                    _ => format!("{} unpinned", f.name),
                },
                Instant::now(),
            ));
        }
        search_changed(app);
        return;
    }
    // pin / unpin / hide an app: remembered in the settings
    if let (Item::App(a), Act::Pin | Act::Unpin | Act::Hide) = (&item, act) {
        let id = a.parsing.clone();
        {
            let mut s = app.borrow_mut();
            s.config.pinned_apps.retain(|p| *p != id);
            match act {
                Act::Pin => s.config.pinned_apps.push(id),
                Act::Hide => {
                    if !s.config.hidden_apps.contains(&id) {
                        s.config.hidden_apps.push(id);
                    }
                }
                _ => {}
            }
            // saved straight away; if that fails, say so (and in error.log)
            let saved = s.config.save();
            if let Err(e) = &saved {
                crate::config::log(&format!("pin/hide: couldn't save the settings: {e}"));
            }
            s.search.menu = None;
            s.search.note = Some((
                match (act, saved.is_ok()) {
                    (_, false) => format!("Couldn't save that - see error.log in %AppData%\\Tabscape"),
                    (Act::Pin, _) => format!("{} pinned to the top", a.name),
                    (Act::Unpin, _) => format!("{} unpinned", a.name),
                    _ => format!("{} hidden - type \"unhide\" to bring it back", a.name),
                },
                Instant::now(),
            ));
        }
        search_changed(app);
        return;
    }
    if matches!(act, Act::CopyPath | Act::CopyFile) {
        search::run(&item, act);
        {
            let mut a = app.borrow_mut();
            a.search.back();
            a.search.note = Some((if act == Act::CopyPath { "Path copied".into() } else { "File copied - paste it anywhere".into() }, Instant::now()));
        }
        update_model(app);
        let weak = Rc::downgrade(app);
        Timer::single_shot(Duration::from_millis(1600), move || {
            if let Some(app) = weak.upgrade() {
                update_model(&app);
            }
        });
        return;
    }
    // count it, so the apps you use come first next time
    if let (Item::App(a), Act::Open | Act::Admin) = (&item, act) {
        let mut s = app.borrow_mut();
        *s.config.app_uses.entry(a.parsing.clone()).or_insert(0) += 1;
        let _ = s.config.save();
    }
    hide_then(app, move || {
        search::run(&item, act);
    });
}

/// Keys while searching. None = not a search key (the window grid / text box get it).
fn search_key(app: &Shared, text: &str, ctrl: bool, shift: bool, alt: bool) -> Option<bool> {
    let k = |key: Key| SharedString::from(key);
    let t = SharedString::from(text);
    let (section, menu, browse) = {
        let a = app.borrow();
        (a.search.section, a.search.menu.is_some(), !a.search.browse.is_empty())
    };
    let windows_hit = false; // (no window grid while searching: windows are in the left list)
    // after moving: keep the highlighted row in view (loading more files near the end)
    let done = |app: &Shared| {
        {
            let mut a = app.borrow_mut();
            let files = a.files.clone();
            a.search.keep_visible();
            a.search.fill(&files);
        }
        update_model(app);
        Some(true)
    };

    // Alt+1..9: an action of the highlighted app/file, menu open or not
    if alt && section != Section::Windows && !browse {
        if let Some(d) = text.chars().next().and_then(|c| c.to_digit(10)).filter(|d| *d >= 1 && text.chars().count() == 1) {
            let item = app.borrow().search.current();
            let acts = search::actions(&item);
            if let (Some(item), Some(&act)) = (item, acts.get(d as usize - 1)) {
                act_on(app, item, act);
            }
            return Some(true);
        }
    }

    if browse {
        if t == k(Key::UpArrow) || t == k(Key::DownArrow) {
            app.borrow_mut().search.step(if t == k(Key::UpArrow) { -1 } else { 1 });
            return done(app);
        }
        if t == k(Key::Return) {
            let current = app.borrow().search.current();
            if let Some(item) = current {
                let act = if ctrl { Act::Location } else { Act::Open };
                let app2 = app.clone();
                Timer::single_shot(Duration::from_millis(0), move || act_on(&app2, item, act));
            }
            return Some(true);
        }
        if t == k(Key::RightArrow) {
            let current = app.borrow().search.current();
            if let Some(Item::File(f)) = current {
                if f.dir {
                    app.borrow_mut().search.browse_into(&f.path);
                }
            }
            return done(app);
        }
        if t == k(Key::LeftArrow) || t == k(Key::Escape) {
            app.borrow_mut().search.back();
            return done(app);
        }
        // anything else: close it and carry on (typing edits the search)
        app.borrow_mut().search.browse.clear();
        update_model(app);
        return None;
    }

    if menu {
        if t == k(Key::UpArrow) || t == k(Key::DownArrow) {
            app.borrow_mut().search.step(if t == k(Key::UpArrow) { -1 } else { 1 });
            return done(app);
        }
        if t == k(Key::Return) {
            let (item, act) = {
                let a = app.borrow();
                let acts = a.search.menu_actions();
                (a.search.current(), a.search.menu.and_then(|m| acts.get(m).copied()))
            };
            if let (Some(item), Some(act)) = (item, act) {
                act_on(app, item, act);
            }
            return Some(true);
        }
        if t == k(Key::LeftArrow) || t == k(Key::Escape) {
            app.borrow_mut().search.back();
            return done(app);
        }
        if t == k(Key::RightArrow) {
            return Some(true);
        }
        app.borrow_mut().search.menu = None;
        update_model(app);
        return None;
    }

    // Ctrl+C on an app or file copies the file itself
    if ctrl && section != Section::Windows && (text.eq_ignore_ascii_case("c") || text == "\u{3}") {
        if copy_current_file(app) {
            return Some(true);
        }
    }
    // ghost text showing: Tab or → fills in the rest of the name first, then they work as before
    if !ctrl && !shift && (t == k(Key::Tab) || t == k(Key::RightArrow)) {
        let full = {
            let a = app.borrow();
            let g = ghost(&a.query, &a.search);
            // → in the middle of the text moves the cursor as usual
            let at_end = a.ui.get_search_cursor() as usize >= a.query.len();
            (!g.is_empty() && (at_end || t == k(Key::Tab))).then(|| a.query.clone() + &g)
        };
        if let Some(full) = full {
            search_edited(app, &full);
            app.borrow().ui.invoke_cursor_to(full.len() as i32);
            return Some(true);
        }
    }
    if t == k(Key::Tab) || t == k(Key::Backtab) {
        app.borrow_mut().search.next_section(windows_hit);
        return done(app);
    }
    if t == k(Key::DownArrow) {
        if section == Section::Windows && windows_hit && move_selection(app, Dir::Down) {
            return Some(true);
        }
        app.borrow_mut().search.step(1);
        return done(app);
    }
    if t == k(Key::UpArrow) {
        if section == Section::Windows {
            if windows_hit {
                move_selection(app, Dir::Up);
            }
            return Some(true);
        }
        let mut a = app.borrow_mut();
        if !a.search.step(-1) && windows_hit {
            a.search.section = Section::Windows;
        }
        drop(a);
        return done(app);
    }
    if section == Section::Windows {
        // ←/→ move between the matching windows (Ctrl+←/→ still moves in the text)
        if !ctrl && windows_hit && (t == k(Key::LeftArrow) || t == k(Key::RightArrow)) {
            move_selection(app, if t == k(Key::LeftArrow) { Dir::Left } else { Dir::Right });
            return Some(true);
        }
        return None; // Enter, Esc... as before
    }
    if t == k(Key::RightArrow) {
        app.borrow_mut().search.open_menu();
        return done(app);
    }
    if t == k(Key::LeftArrow) {
        // from the files back to the left list; in the left list ← moves in the search text
        let mut a = app.borrow_mut();
        if a.search.section == Section::Files && a.search.cmd.is_none() && a.search.len(Section::Apps) > 0 {
            a.search.section = Section::Apps;
            a.search.index = a.search.scroll[0];
            drop(a);
            return done(app);
        }
        return None;
    }
    if t == k(Key::Return) {
        // (the borrow must end before acting: commands change the app)
        let current = app.borrow().search.current();
        if let Some(item) = current {
            let act = match (&item, ctrl, shift) {
                (Item::Cmd(_), _, true) => Act::Admin,
                (Item::Cmd(_), _, _) => Act::Open,
                (_, true, _) => Act::Location,
                (Item::App(_), _, true) => Act::Admin,
                (Item::File(_), _, true) => Act::Admin, // programs only (checked below)
                _ => Act::Open,
            };
            let acts = search::actions(&Some(item.clone()));
            let act = if acts.contains(&act) || matches!(item, Item::Cmd(_)) { act } else { Act::Open };
            act_on(app, item, act);
        }
        return Some(true);
    }
    None
}

/// A click (or right-click) on an app or file.
fn result_clicked(app: &Shared, section: i32, row: usize, right: bool) {
    let item = {
        let mut a = app.borrow_mut();
        a.search.section = if section == 1 { Section::Apps } else { Section::Files };
        a.search.index = a.search.scroll[if section == 1 { 0 } else { 1 }] + row;
        a.search.menu = None;
        a.search.browse.clear();
        a.search.current()
    };
    let Some(item) = item else { return };
    if !right {
        act_on(app, item, Act::Open);
        return;
    }
    {
        let mut a = app.borrow_mut();
        match &item {
            Item::File(f) if f.dir => a.search.browse_into(&f.path),
            _ => {
                a.search.open_menu();
            }
        }
    }
    update_model(app);
    app.borrow().ui.invoke_focus_keys();
}

/// A line of the menu clicked: an action, or an item in a folder's contents.
fn menu_clicked(app: &Shared, line: usize) {
    let (item, act) = {
        let mut a = app.borrow_mut();
        if let Some(l) = a.search.browse.last_mut() {
            let n = l.items.len();
            let start = l.sel.saturating_sub(search::MENU_ROWS / 2).min(n.saturating_sub(search::MENU_ROWS));
            l.sel = (start + line).min(n.saturating_sub(1));
            (a.search.current(), Some(Act::Open))
        } else {
            let acts = a.search.menu_actions();
            (a.search.current(), acts.get(line).copied())
        }
    };
    if let (Some(item), Some(act)) = (item, act) {
        act_on(app, item, act);
    }
}

/// Enter on a keyword command's row.
fn run_command(app: &Shared, row: crate::commands::Row, admin: bool) {
    use crate::commands::Do;
    let set_note = |app: &Shared, text: String| {
        app.borrow_mut().search.note = Some((text, Instant::now()));
        update_model(app);
        let weak = Rc::downgrade(app);
        Timer::single_shot(Duration::from_millis(1600), move || {
            if let Some(app) = weak.upgrade() {
                update_model(&app);
            }
        });
    };
    let clear_search = |app: &Shared| {
        app.borrow_mut().query.clear();
        search_changed(app);
    };
    match row.act {
        Do::Nothing => {}
        Do::Copy(text) => {
            win::copy_text(&text);
            set_note(app, format!("Copied {text}"));
        }
        Do::Open(target) => hide_then(app, move || win::open_detached(&target)),
        Do::Run { exe, args } => hide_then(app, move || {
            let args = (!args.is_empty()).then_some(args);
            if admin {
                win::shell_open(&exe, "runas", args.as_deref());
            } else {
                win::start_detached(&exe, args.as_deref().unwrap_or(""));
            }
        }),
        Do::Kill { name, pids } => {
            let ended = crate::procs::kill(&pids);
            // read the processes again (and the windows, once they've gone)
            search_changed(app);
            refresh_soon(app, 500);
            set_note(
                app,
                if ended == pids.len() {
                    format!("Ended {name}")
                } else {
                    format!("Ended {ended} of {} {name} processes (the rest need admin)", pids.len())
                },
            );
        }
        Do::Sys(what) => {
            let index = app.borrow().search.index;
            if what.risky() && app.borrow().search.armed != Some(index) {
                app.borrow_mut().search.armed = Some(index);
                update_model(app);
                return;
            }
            hide_then(app, move || win::system(what));
        }
        Do::Note(text) => {
            widget_ui::add_note(app, &text);
            clear_search(app);
        }
        Do::Unhide(id) => {
            {
                let mut a = app.borrow_mut();
                a.config.hidden_apps.retain(|h| *h != id);
                let _ = a.config.save();
            }
            search_changed(app);
            set_note(app, format!("{} shows in search again", row.name));
        }
        Do::OpenSettings => {
            let app2 = app.clone();
            hide_then(app, move || crate::open_settings(&app2));
        }
        Do::OpenWorkspace(name, ids) => open_workspace(app, &name, &ids),
        Do::SaveWorkspace { name, apps } => {
            {
                let mut a = app.borrow_mut();
                crate::workspaces::put(&mut a.config.workspaces, &name, apps);
                if let Err(e) = a.config.save() {
                    crate::config::log(&format!("Couldn't save workspace {name}: {e}"));
                }
            }
            clear_search(app);
            set_note(app, format!("Saved workspace '{name}' - type ws {name} to open it"));
        }
        Do::RebuildIndex => {
            app.borrow().files.write().unwrap_or_else(|e| e.into_inner()).rebuild = true;
            set_note(app, "Rebuilding the file index - type \"index\" again in a bit to see it".into());
        }
        Do::Timer(secs) => {
            widget_ui::start_timer(app, secs);
            clear_search(app);
        }
    }
}

/// Files found on the background thread (src/search.rs) arrived.
pub fn files_found(app: &Shared, job: search::Job, hits: Vec<crate::files::Hit>, total: usize, everything: bool) {
    {
        let mut a = app.borrow_mut();
        if !a.search.files_found(&job, hits, total, everything) {
            return; // an older search
        }
        if !job.append {
            a.search.settle(false);
        }
    }
    update_model(app);
}

/// A file (or an app's program) dragged out of the results: hand it to Windows' drag and drop,
/// so it can be dropped on Explorer, a chat, a browser upload...
fn result_drag(app: &Shared, section: i32, row: usize) {
    let (path, from) = {
        let a = app.borrow();
        let st = &a.search;
        let list = if section == 1 { 0 } else { 1 };
        let i = st.scroll[list] + row;
        let path = if section == 1 {
            match st.left(i) {
                Some(Item::App(x)) => x.path.clone(),
                _ => None,
            }
        } else if st.cmd.is_none() {
            st.files.get(i).map(|f| f.path.clone())
        } else {
            None
        };
        (path, window_handle(a.ui.window()))
    };
    let Some(path) = path else { return };
    // (after the drag Windows may hand focus to where it was dropped; the panel then closes)
    win::drag_file(from, &path.display().to_string());
}

/// Ctrl+C on an app or file: copy the file itself (paste it in Explorer, a chat...).
fn copy_current_file(app: &Shared) -> bool {
    let item = app.borrow().search.current();
    let path = match item {
        Some(Item::File(f)) => f.path,
        Some(Item::App(a)) => match a.path {
            Some(p) => p,
            None => return false,
        },
        _ => return false,
    };
    win::copy_files(&[path.display().to_string()]);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    app.borrow_mut().search.note = Some((format!("Copied {name} - paste it anywhere"), Instant::now()));
    update_model(app);
    let weak = Rc::downgrade(app);
    Timer::single_shot(Duration::from_millis(1700), move || {
        if let Some(app) = weak.upgrade() {
            update_model(&app);
        }
    });
    true
}

/// Open a workspace on its own desktop, named after it: the one it opened on before if it's
/// still there (only the apps that aren't open there yet are started; opening it every
/// morning mustn't pile up desktops), otherwise a new one.
pub fn open_workspace(app: &Shared, name: &str, ids: &[String]) {
    let existing = crate::workspaces::desktop_named(&win::desktop_names(), name);
    // apps already open there (read now: at startup the panel hasn't listed windows yet)
    let running: Vec<String> = match existing {
        Some(d) => {
            let exes: Vec<String> = win::list_windows(&[], d).into_iter().filter(|w| w.desktop == d).filter_map(|w| w.exe).collect();
            let a = app.borrow();
            let list = a.apps.lock().unwrap_or_else(|e| e.into_inner());
            crate::workspaces::ids_for(&exes, &list.list)
        }
        None => Vec::new(),
    };
    let found = crate::apps::by_ids(&app.borrow().apps, ids);
    let to_start: Vec<crate::apps::App> = ids
        .iter()
        .filter(|id| !running.contains(id))
        .filter_map(|id| {
            if let Some(a) = found.iter().find(|a| &a.parsing == id) {
                return Some(a.clone());
            }
            // an exe path (an app not in the Start menu): run the file
            let p = std::path::PathBuf::from(id);
            if p.is_absolute() && p.exists() {
                let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                return Some(crate::apps::App { lower: name.to_lowercase(), name, parsing: id.clone(), path: Some(p), icon: None, pinned: false });
            }
            crate::config::log(&format!("Workspace: couldn't find {id}, skipped"));
            None
        })
        .collect();
    // switch while our window still has focus (see win::switch_desktop), then start them there
    let desk = existing.or_else(|| {
        let d = win::create_desktop()?;
        if !win::rename_desktop(d, name) {
            crate::config::log("Workspace: couldn't name its desktop");
        }
        Some(d)
    });
    match desk {
        Some(d) => {
            win::switch_desktop(d);
        }
        None => crate::config::log("Workspace: couldn't make a new desktop, opening here"),
    }
    hide_then(app, move || {
        for a in &to_start {
            crate::apps::launch(a, false);
        }
    });
}
