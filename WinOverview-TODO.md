# WinOverview – to do (not built)

1. ✅ (built, see SPEC.md) **Workspaces section in Settings**: create a workspace, give it a name, add or remove apps from your app list. `ws <name>` opens it on a new desktop. Workspaces made with `save <name>` show up here too.
2. ✅ (built, see spec/SPEC-clean-search.md) **Cleaner search**: remove the "from Everything" label above FILES and the match count ("1 window · 157 files") in the search box.
3. ✅ (built as a new "Pure Black" theme; AMOLED kept, see spec/SPEC-pure-black.md) **Pure black theme**: a true #000 AMOLED theme next to Midnight.
4. ✅ (built, see spec/SPEC-switcher.md) **Window switcher**:
   - Your shortcut (Alt+`): hold Alt, each ` moves the highlight through windows (most recent first), letting go of Alt switches, Esc cancels.
   - The same switcher on Alt+Tab, built properly: research how existing switchers do it, then double-check the code (the hook does no work itself, nothing is sent from inside it, recent-first order, admin windows, letting go of Alt doesn't open an app's menu bar).
5. ✅ (built, see spec/SPEC-ghost-fuzzy.md) **Typing half a name**:
   - Ghost text: the rest of the top app's name shows greyed after the cursor; Tab or → accepts it.
   - Better ranking: fuzzy matching (e.g. "vsc" → Visual Studio Code) plus how often you open each app.
6. ✅ (built, see spec/SPEC-everything-install.md) **Everything**:
   - A button in Settings that installs it for you (winget install voidtools.Everything).
   - On first launch, if Everything isn't installed, a prompt offering to install it.
