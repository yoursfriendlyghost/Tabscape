# Spec: Workspaces — V1

Status: implemented (TODO item 1) — manual checklist in CHECKLIST-2.4.txt not yet run

## Objective

A **workspace** is a named list of apps. Opening one gives you a fresh virtual desktop with those apps started on it. It's for people who set up the same desktop again and again (e.g. "work" = VS Code + Edge + Teams).

Three ways in, all using the same saved list:

| Where | What it does |
|---|---|
| Settings → **Workspaces** (new page) | Create a workspace, name or rename it, add apps from the Start-menu app list, remove apps, delete the workspace |
| Search: `ws <name>` | Shows matching workspaces; Enter makes a new desktop, switches to it, starts each app there |
| Search: `save <name>` | Saves the apps open on the current desktop as a workspace (shows up in Settings at once) |

Neither keyword exists today; both are part of this item.

### Acceptance criteria

1. Settings has a "Workspaces" section in the sidebar (between Privacy and About).
2. On that page I can: add a workspace (a default name like "Workspace 1", which I can edit), rename it, delete it, remove an app (×), and add an app from a searchable list of Start-menu apps. Changes are saved to `config.json` on the same Save as every other setting.
3. Typing `ws` lists every workspace (name · app count). `ws wo` narrows it with the same matching the app search uses (`apps::rank`).
4. Pressing Enter on a workspace calls `win::create_desktop()`, switches to the new desktop, closes the overview and starts each app with `apps::launch` (a new copy, as search already does).
5. Typing `save work` shows one row: "Save N apps on this desktop as 'work'". If the name already exists, the row says "Replace 'work' (N apps)". Enter saves it.
6. `save` stores Start-menu app ids when a window's exe matches an app in the list. Otherwise it stores the exe path, which `apps::launch` already runs. It skips WinOverview itself and lists each app only once.
7. A workspace whose app is gone (uninstalled) still opens the others. The missing one is logged with `config::log` and doesn't block anything.
8. `config.json` written by older versions still loads (a missing `Workspaces` field means none). Older versions keep the field, since unknown settings are already preserved.

## Tech Stack

Same as now: Rust 2021, Slint 1.18 (`ui/app.slint`), `windows` 0.58, `winvd` (path crate), serde. **No new dependencies.**

## Commands

```
Test:          cargo test
Build:         cargo build --release
Build minimal: cargo build --release --features minimal
Ship build:    build.bat   (→ dist\WinOverview.exe)
Run:           run.bat
```

## Project Structure (what this touches)

```
src/config.rs    → Workspace { name, apps: Vec<String> } + Config.workspaces
src/commands.rs  → Kind::Workspace ("ws"), Kind::Save ("save"), Do::OpenWorkspace / Do::SaveWorkspace
src/search.rs    → fill the ws/save rows (needs the app list + open windows, like Unhide/Tabs)
src/main.rs      → Settings wiring: workspace model in, edits back into config on save
src/win.rs       → reuse create_desktop / switch_desktop / list_windows (no new code expected)
src/apps.rs      → reuse launch / rank / by_ids
ui/app.slint     → new sidebar entry + page 5 (About moves to 6)
CHECKLIST-2.4.txt (or a new CHECKLIST) → manual test lines
```

## Code Style

Match the existing code: short doc comments that say *why*, plain structs, no new modules unless a file grows past reason. Example of the target shape:

```rust
/// A named list of apps; `ws <name>` opens them on a new desktop.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase", default)]
pub struct Workspace {
    pub name: String,
    /// App ids (`App::parsing`), or an exe path for apps not in the Start menu
    pub apps: Vec<String>,
}
```

## Testing Strategy

- **Unit (`cargo test`)**: `detect("ws work")` / `detect("save work")`. A config with `Workspaces` round-trips, and an old config without it still loads. The pure "windows → app ids" mapping used by `save` (dedupe, path fallback, skips WinOverview).
- **Manual (real desktops, can't be unit-tested)**: added as lines in the checklist. Create in Settings → `ws` opens it on a new desktop. `save` → shows in Settings. Missing app. Same name replaced. The minimal build behaves as decided below.
- Both `cargo build --release` and `--features minimal` must compile.

## Boundaries

- **Always**: keep `config.json` backward compatible; build both feature sets; reuse `apps::launch` and `win::create_desktop` instead of new launch/desktop code.
- **Ask first**: adding any crate; changing existing keywords; changing the config file location or format beyond the new field; touching `crates/winvd`.
- **Never**: close or move windows the user already has open (opening a workspace only *adds*); delete a workspace without the user clicking delete; start apps as admin.

## Success Criteria

- All 8 acceptance criteria pass on the manual checklist.
- `cargo test` is green, with the new tests included.
- Both builds compile with no new warnings.

## Out of Scope (Deferred)

- Window positions/sizes/snap layouts in a workspace — much harder (apps restore their own positions); V2.
- Re-using an existing desktop or apps that are already running — V1 always makes a new desktop and starts new copies.
- Browser tabs / files / folders as workspace items — apps only for now.
- A hotkey per workspace, or opening one at startup.
- Reordering apps inside a workspace (order = the order they were added).

## Decisions (approved 2026-12-13)

1. **Single-instance apps** (Spotify, Teams, Discord…) only bring their existing window forward, and it stays on its old desktop. That's accepted for V1, and the README and the Settings page note say so.
2. **Minimal build** includes Workspaces: the keywords and the Settings page are not `#[cfg]`-gated.
3. **`ws` ranking**: an exact name match (ignoring case) comes first, so Enter opens it.
4. **`save` with no name** shows a "Type a name" row (`Do::Nothing`), like the calc, run and note keywords.
