# Tasks: Tabscape 1.0 review fixes

- [x] T1. Daily workspaces don't pile up desktops
  - Acceptance: opening a workspace names its new desktop after the workspace. The daily open switches to a desktop that already has that name (and starts only the workspace's apps that aren't running) instead of making a new one.
  - Verify: unit test for picking the desktop by name (a pure fn over the list of names). Manual: restart twice on "the same morning" by setting `DailyOpened` back, and the desktop count stays the same.
  - Files: src/overview.rs (open_workspace), src/workspaces.rs, src/win.rs

- [x] T2. Recent files read off the UI thread
  - Acceptance: `files::recent` runs on a background thread when the overview opens. "/" reads the cached list. Opening the overview never waits on the Recent folder.
  - Verify: `cargo test`. Manual: "/" shows recent files, and there's no pause on open.
  - Files: src/files.rs, src/search.rs, src/overview.rs (show)

- [x] T3. Window search: typos only from 5 letters
  - Acceptance: "code" doesn't match node.exe windows. "dicsord" still matches Discord windows and the app.
  - Verify: test `near_word("node", "code") == false` for the window threshold. The existing fuzzy test still passes.
  - Files: src/apps.rs, src/overview.rs

- [x] T4. Stack limit as a tested function
  - Acceptance: `split_small(stacks, limit)` is used by `rebuild`. Tests cover limit 1 (same as before), 3 (2–3 windows split, 4 stack) and 10.
  - Verify: `cargo test`. Changing `<=` to `<` makes a test fail.
  - Files: src/overview.rs

- [x] T5. On-screen verification (needs the user's go-ahead; check VALORANT first)
  - Acceptance: no Tabscape taskbar button while it's open. A stack opens on the first click and leaves no taskbar icon. Right-click renames a desktop and Task View shows the name. "/" shows recent files. "dicsord" finds Discord. Win+Q as the close key closes the highlighted window without opening Start. The stack-limit slider works. The new × buttons are centred. What's new shows once.
  - Verify: screenshots of each.
  - Files: none (fixes found here go back into T1–T4 style tasks)

- [ ] T6. Release (only when the user says)
  - Acceptance: commit to main, push, tag `v1.0.0`. The GitHub Actions build attaches Tabscape.exe and Tabscape-small.exe to the release.
  - Verify: `gh release view v1.0.0` lists both exes.
  - Files: none
