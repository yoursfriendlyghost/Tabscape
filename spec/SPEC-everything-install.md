# Spec: Install Everything from WinOverview — V1 (TODO item 6)

Status: implemented

## Objective
Make the fast file search one click away: offer to install Everything (voidtools) with winget, from Settings and on first launch.

## Behaviour
- `everything::installed()`: Everything is running, or `Everything\Everything.exe` exists under Program Files / Program Files (x86) (where the winget package installs it; checked on this PC).
- `everything::install()`: opens a visible console running `winget install --id voidtools.Everything -e` (package id checked with `winget show`). You see progress and approve the admin prompt there. Nothing installs without a click.
- **Settings → General**: an "Everything (file search)" row. When it's not installed, it has an **Install** button. When it is, the note says search uses it while it's running.
- **First launch**: the existing Welcome window shows "Install Everything" under the shortcut, only when it isn't installed. No separate dialog.
- In both the normal and minimal builds (file search is in both).

## Success Criteria
- Without Everything: Settings shows Install; Welcome shows the offer; clicking opens the winget console.
- With Everything: neither offer shows.
- Both builds compile; existing tests pass.

## Out of Scope
Starting Everything after the install, and a fallback when winget is missing: the console shows winget's own message.
