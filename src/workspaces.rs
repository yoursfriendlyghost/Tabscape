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
        None => list.push(Workspace { name: name.to_string(), apps }),
    }
}

/// Is there one with this name already (case ignored)?
pub fn exists(list: &[Workspace], name: &str) -> bool {
    list.iter().any(|w| w.name.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(name: &str) -> Workspace {
        Workspace { name: name.into(), apps: Vec::new() }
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
