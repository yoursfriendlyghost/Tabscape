# Spec: Window switcher — V1 (TODO item 4)

Status: implemented

## Objective
1. **Your shortcut (Alt+` by default)**: hold Alt, and each extra ` moves the highlight through the windows (most recent first). Letting go of Alt switches to it, and Esc cancels.
2. **Alt+Tab** (already built in `src/alttab.rs`): audit it against how switchers are usually built, and fix what's wrong.

## Audit of Alt+Tab (src/alttab.rs)
How such tools work (AutoHotkey's MenuMaskKey, AltSnap, Alt-Tab replacements): a `WH_KEYBOARD_LL` hook on its own thread. The hook only decides "swallow or pass on" and hands everything else to another thread, because Windows drops a hook that is slow to answer and `SendInput` from inside it can stall. Alt alone would open the menu bar in the app, so a no-op key (vk 0xE8) is injected while Alt is held. Elevated windows don't send keys to a non-elevated hook, because of UIPI.

| Check | Finding |
|---|---|
| The hook does no work itself | **No**: leftover debug code `format!`s a log line and posts it on every Tab down/up, and `step`/`commit` append to error.log on every use. **Fix: remove the debug logging and `front_class`.** |
| Nothing sent from inside the hook | OK: it only calls `crate::post` |
| Most recent first | OK: `list_windows` is in z-order (top-most first) |
| Admin windows | OK, as documented: their keys don't reach us, and Windows' own Alt+Tab shows. Fixing it needs elevation or a signed uiAccess build (out of scope) |
| Only the first Tab works; later Tabs and letting go of Alt bring up Windows' switcher (reported) | **Root cause, found with a test log:** winit registers the process for raw keyboard input, and while a window of that process has focus (the overview, after the first Tab), Windows skips the process's own low-level hook. **Fix: `stop_raw_keyboard` removes the raw keyboard registration when Alt+Tab is on.** Verified: 9/9 Tabs and 3/3 Alt releases reached the hook over 3 sessions (was 1 Tab); typing in search still works. Test switch: env `WINOVERVIEW_ALTTAB_TEST=1` accepts simulated keys and logs each key the hook sees |
| Letting go of Alt doesn't open a menu bar | OK: `show()` → `bring_to_front` and `focus_window` press vk 0xE8 while Alt is held |

## Shortcut cycling: the design
Keep today's behaviour for a single press: the shortcut opens the overview, and it stays open when you let go.
- Press while the overview is closed: open it (as today). If the shortcut uses Alt and Alt is held, watch for Alt being released (a 25 ms UI-thread timer, no hook needed).
- Press again **while Alt is still held from that opening**: move the highlight to the next **tile in screen order**: through this desktop's tiles, then on into the next desktop's (changed 2026-12-13 after testing: most-recent-first jumped between desktops). The same app on two desktops counts as two stops. Alt+Tab keeps most-recent-first.
- Alt released: if the highlight was moved, open that window. If not, the overview stays open.
- Press after Alt was released: close it (as today).
- Esc: closes the overview, as today. The release watch then does nothing.
- Shortcuts without Alt (e.g. Win+Shift+W): unchanged.

## Success Criteria
- Alt+` tapped once opens the overview and it stays open; Alt+` again (after releasing Alt) closes it.
- Hold Alt, press ` ` (twice), release: you're on the next tile after your window (screen order), and further presses continue through the desktops and wrap round. Esc while holding: cancelled. (Checked 2026-12-13 with simulated keys and screenshots on one desktop: open → Explorer → wraps to Terminal → Alt up switches.)
- Alt+Tab behaves as before and writes nothing to error.log in normal use.
- Unit test for the wrap-around index (`next_index`).

## Boundaries
No new hook for the shortcut. The registered hotkey already reports each press. Alt+Tab's hook logic is unchanged apart from removing the logging.
