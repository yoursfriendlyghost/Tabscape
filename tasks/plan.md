# Plan: Workspaces (SPEC.md, TODO item 1)

## Approach

One new small module, `src/workspaces.rs`, holds the pure logic, so it can be unit-tested. Everything else is thin wiring into code that already exists:

| Piece | Where | Reuses |
|---|---|---|
| Data: `Workspace`, `Config.workspaces` | `src/config.rs` | serde `default` (old configs load) |
| Keywords `ws`, `save` + `Do::OpenWorkspace(name)`, `Do::SaveWorkspace(name)` | `src/commands.rs` | `WORDS`, `detect`, the `build_with` placeholder rows |
| Pure logic: `matches(list, text)` (exact first, then `apps::rank`), `ids_for(exes, apps)` (dedupe, path fallback, skip WinOverview), `put(list, name, ids)` (add or replace, ignoring case) | `src/workspaces.rs` | `apps::rank` |
| Filling the rows | `src/overview.rs` right after `a.search.update(...)` (~line 1094) | `a.config`, `a.windows`, `a.apps`: everything is in hand there, so `search::State::update` keeps its signature |
| Running the action | `src/overview.rs` `match row.act` (~line 1900) | `hide_then`, `win::create_desktop`, `win::switch_desktop`, `apps::launch`, `config.save()` |
| Settings page | `ui/app.slint` (sidebar entry + `page == 5`, About → 6) and `src/main.rs` (model in, read back in `save_settings`) | the Privacy page's list pattern (`privacy-apps` / `PrivacyApp`) |

## Order and why

1. **Data + pure logic first.** Everything else depends on it, and it's the only part `cargo test` can cover.
2. **Keywords + rows + actions.** This is the first slice you can see in the real app: `save work`, then `ws work`. It doesn't need the Settings UI, because `save` creates the data.
3. **Settings page.** This is the biggest and riskiest part (Slint nested lists, an app picker), and it's built on data that already works by then.
4. **Docs + checklist + both builds.**

## Risks

- **Opening a workspace: the new desktop and the focus.** `switch_desktop` notes that Windows can pull you back if an app on the old desktop has focus. Mitigation: switch while our window still has focus (the existing pattern), and launch the apps inside `hide_then` *after* switching.
- **Apps launched too fast** may land before the switch finishes. Mitigation: switch first and check `current_desktop()`. If it's still wrong, log it and launch anyway (they open on the current desktop; nothing is lost).
- **Nested lists in Slint** (workspaces → apps). Mitigation: send a flat model to the UI (one row per workspace, with apps as `[AppChip]` inside a struct). Slint supports arrays in structs, so edits come back as callbacks with indices, not a two-way binding.
- **The app picker on the Settings page** needs the Start-menu list (`apps::Shared`, filled in the background). If it's still empty, show "Loading apps…" and call `apps::refresh`.

## Checkpoints

- After task 2: `cargo test` is green.
- After task 4: I run it by hand. `save work` → close → `ws work` opens a new desktop with those apps.
- After task 6: both builds compile and the full manual checklist passes.
