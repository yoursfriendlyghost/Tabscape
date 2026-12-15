//! Workspaces: named lists of apps. `ws <name>` opens one on a new desktop, `save <name>` makes
//! one from the apps on this desktop, Settings > Workspaces edits them. The data is in config.rs.

use crate::apps::{rank, App};
use crate::config::Workspace;

/// Workspaces matching `text` (lower case), best first: an exact name, then as app search ranks.
pub fn matches<'a>(list: &'a [Workspace], text: &str) -> Vec<&'a Workspace> {
    let mut hits: Vec<((u8, i32), &Workspace)> = list
        .iter()
        .filter_map(|w| {
            let lower = w.name.to_lowercase();
            if text.is_empty() {
                Some(((1, 0), w))
            } else if lower == text {
                Some(((0, 0), w))
            } else {
                rank(&lower, text).map(|(r, s)| ((r + 1, s), w))
            }
        })
        .collect();
    hits.sort_by_key(|(r, _)| *r); // stable: same rank keeps the saved order
    hits.into_iter().map(|(_, w)| w).collect()
}

/// What to store for these windows' exes: the Start-menu app's id when one runs that exe, else
/// the exe path. Once each; Tabscape itself left out.
// shortcut: Store apps hosted by ApplicationFrameHost can't be told apart, so they're skipped;
// look up their AppUserModelID if people miss them.
pub fn ids_for(exes: &[String], apps: &[App]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for exe in exes {
        let name = exe.rsplit('\\').next().unwrap_or(exe).to_lowercase();
        if name == "tabscape.exe" || name == "applicationframehost.exe" {
            continue;
        }
        let id = apps
            .iter()
            .find(|a| a.path.as_ref().is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(exe)))
            .map_or_else(|| exe.clone(), |a| a.parsing.clone());
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Add a workspace, or replace the apps of the one with this name (case ignored).
pub fn put(list: &mut Vec<Workspace>, name: &str, apps: Vec<String>) {
    match list.iter_mut().find(|w| w.name.eq_ignore_ascii_case(name)) {
        Some(w) => w.apps = apps,
        None => list.push(Workspace { name: name.to_string(), apps, daily: false }),
    }
}

/// Is there one with this name already (case ignored)?
pub fn exists(list: &[Workspace], name: &str) -> bool {
    list.iter().any(|w| w.name.eq_ignore_ascii_case(name))
}

/// The desktop with this name (ignoring case and spaces around it), if there is one.
pub fn desktop_named(names: &[String], name: &str) -> Option<u32> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    names.iter().position(|n| n.trim().eq_ignore_ascii_case(name)).map(|i| i as u32)
}

/// Today, as "2026-12-14" (local time).
fn today() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// The workspaces due this morning: those set to open every morning, if they haven't today.
/// Marks today as done.
pub fn due_today(list: &[Workspace], opened: &mut String, today: &str) -> Vec<(String, Vec<String>)> {
    if opened == today {
        return Vec::new();
    }
    let due: Vec<(String, Vec<String>)> = list.iter().filter(|w| w.daily && !w.apps.is_empty()).map(|w| (w.name.clone(), w.apps.clone())).collect();
    if !due.is_empty() {
        *opened = today.to_string();
    }
    due
}

/// At startup: open the "every morning" workspaces the first time Tabscape starts each day,
/// once the Start menu's apps are read (they're read in the background), a few seconds apart.
pub fn open_daily(app: &crate::Shared) {
    let due = {
        let mut a = app.borrow_mut();
        let a = &mut *a;
        let due = due_today(&a.config.workspaces, &mut a.config.daily_opened, &today());
        if !due.is_empty() {
            let _ = a.config.save();
        }
        due
    };
    if due.is_empty() {
        return;
    }
    crate::apps::refresh(&app.borrow().apps);
    wait_for_apps(std::rc::Rc::downgrade(app), due, 0);
}

fn wait_for_apps(app: std::rc::Weak<std::cell::RefCell<crate::App>>, mut due: Vec<(String, Vec<String>)>, tries: u32) {
    let Some(a) = app.upgrade() else { return };
    let ready = !a.borrow().apps.lock().unwrap_or_else(|e| e.into_inner()).list.is_empty();
    if !ready && tries < 30 {
        slint::Timer::single_shot(std::time::Duration::from_secs(1), move || wait_for_apps(app, due, tries + 1));
        return;
    }
    let (name, ids) = due.remove(0);
    crate::overview::open_workspace(&a, &name, &ids);
    if !due.is_empty() {
        // the next one after this one's apps have started on their desktop
        slint::Timer::single_shot(std::time::Duration::from_secs(4), move || wait_for_apps(app, due, tries));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_once_a_day() {
        let mut list = vec![ws("work"), ws("play")];
        list[0].daily = true;
        list[0].apps = vec!["a".into()];
        let mut opened = "2026-12-13".to_string();
        assert_eq!(super::due_today(&list, &mut opened, "2026-12-14"), vec![("work".to_string(), vec!["a".to_string()])]);
        assert_eq!(opened, "2026-12-14");
        assert!(super::due_today(&list, &mut opened, "2026-12-14").is_empty()); // not twice
    }

    #[test]
    fn finds_its_desktop() {
        let names = vec!["".to_string(), "Work ".to_string(), "Games".to_string()];
        assert_eq!(super::desktop_named(&names, "work"), Some(1));
        assert_eq!(super::desktop_named(&names, "play"), None);
        assert_eq!(super::desktop_named(&names, " "), None); // unnamed desktops aren't a workspace's
    }

    fn ws(name: &str) -> Workspace {
        Workspace { name: name.into(), apps: Vec::new(), daily: false }
    }

    fn app(id: &str, path: Option<&str>) -> App {
        App { name: id.into(), lower: id.to_lowercase(), parsing: id.into(), path: path.map(Into::into), icon: None, pinned: false }
    }

    #[test]
    fn exact_name_first() {
        let list = [ws("Working"), ws("Work stuff"), ws("Work"), ws("Games")];
        let names: Vec<&str> = matches(&list, "work").iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Work", "Working", "Work stuff"]);
        assert_eq!(matches(&list, "").len(), 4);
        assert!(matches(&list, "zzz").is_empty());
    }

    #[test]
    fn ids_from_windows() {
        let apps = [app("code-id", Some(r"C:\Code\Code.exe"))];
        let exes = [
            r"c:\code\code.exe".to_string(),
            r"C:\Code\Code.exe".to_string(),
            r"C:\Tools\x.exe".to_string(),
            r"C:\Apps\Tabscape.exe".to_string(),
            r"C:\Windows\System32\ApplicationFrameHost.exe".to_string(),
        ];
        assert_eq!(ids_for(&exes, &apps), ["code-id", r"C:\Tools\x.exe"]);
    }

    #[test]
    fn put_adds_or_replaces() {
        let mut list = vec![ws("Work")];
        put(&mut list, "work", vec!["a".into()]);
        put(&mut list, "Games", vec!["b".into()]);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Work");
        assert_eq!(list[0].apps, ["a"]);
        assert!(exists(&list, "GAMES"));
    }
}
