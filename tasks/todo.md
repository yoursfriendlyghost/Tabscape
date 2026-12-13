# Tasks: Workspaces (SPEC.md)

- [x] 1. Data model
  - Acceptance: `Workspace { name, apps }` + `Config.workspaces: Vec<Workspace>` (PascalCase, `default`). An old config.json without `Workspaces` loads with an empty list, and a config with it round-trips.
  - Verify: `cargo test` (new tests in config.rs)
  - Files: src/config.rs

- [x] 2. Pure logic: `src/workspaces.rs`
  - Acceptance: `matches()` puts an exact match (ignoring case) first, then follows `apps::rank`. `ids_for()` maps window exes to Start-menu ids, falls back to the exe path, skips duplicates and WinOverview. `put()` adds or replaces by name (ignoring case).
  - Verify: `cargo test` (tests in the module)
  - Files: src/workspaces.rs (new), src/main.rs (`mod workspaces;`)

- [x] 3. Keywords `ws` / `save` (not cfg-gated)
  - Acceptance: `detect("ws work")` → `Kind::Workspace`, `detect("save work")` → `Kind::Save`, `detect("wsx")` → None. `build_with` gives the heading, and `save` with no name gives a "Type a name" row. Glyphs are added to `kind_glyph`, and plural labels to the overview's count.
  - Verify: `cargo test` (extend `keywords()`)
  - Files: src/commands.rs, src/overview.rs (~1466 count labels)

- [x] 4. Rows + actions in the overview
  - Acceptance: `ws` lists workspaces (name · N apps), or "No workspaces yet: type save <name>". `save x` shows "Save N apps on this desktop as 'x'" or "Replace 'x' (N apps)". Enter on `ws` makes a desktop, switches to it, hides, and launches the apps (a missing one is logged and skipped). Enter on `save` writes the config and shows a note.
  - Verify: run it by hand: `save work` → `ws work` on a new desktop
  - Files: src/overview.rs

- [x] 5. Settings → Workspaces page
  - Acceptance: a sidebar entry between Privacy and About (About moves to page 6). It lists workspaces with an editable name, app chips with ×, and "Add app" (a searchable Start-menu list), plus "New workspace" and "Delete". The note line mentions single-instance apps. Saved by the existing `save_settings`. The page shows in the minimal build too.
  - Verify: manual: create → `ws` finds it, `save` → appears here, delete → gone after Save
  - Files: ui/app.slint, src/main.rs

- [x] 6. Docs, checklist, both builds
  - Acceptance: the README "Use it" section has `ws` / `save` and the single-instance note. Manual checklist lines are added. The `commands.rs` header comment lists both keywords. TODO item 1 is marked done.
  - Verify: `cargo test`, `cargo build --release`, `cargo build --release --features minimal`, and the checklist passes
  - Files: README.md, CHECKLIST-2.4.txt, src/commands.rs, WinOverview-TODO.md
