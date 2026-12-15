# Tabscape

**Alt+Tab, reimagined.** A small overview of every virtual desktop on Windows 11: see all your desktops and apps at once, switch with Alt+Tab, and search apps, windows and files as you type.
Inspired by Hyprland's quickshell-overview. Written in Rust.

![Tabscape promo](docs/promo.gif)

**[▶ Watch the promo in full quality (MP4)](docs/promo.mp4)** · **[⬇ Download the latest release](../../releases/latest)** · Windows 11 · Free & open source (MIT)

One small `.exe`, nothing else to install.

## Features

| | |
|---|---|
| **Every desktop at a glance.** Alt+Tab opens a panel with all your desktops and their apps. Click to go there, drag apps between desktops, drag desktops to reorder them. | ![Overview](docs/overview.png) |
| **Alt+Tab, tile by tile.** Hold Alt and tap Tab: the highlight moves through the desktop you're on, then on to the next ones. Let go to switch. One Alt+Tab on its own just opens the overview, so you can search. | ![Alt+Tab](docs/alttab.png) |
| **Search everything.** Start typing: apps, open windows (and their browser tabs), files, system actions and Settings pages. A greyed suggestion completes the top app's name; Tab accepts it. Fuzzy matching finds "vsc" → Visual Studio Code. | ![Search](docs/search.png) |
| **Workspaces.** Save the apps on a desktop as a named workspace (`save focus`) and open the whole set on a fresh desktop later (`ws focus`). | ![Workspaces](docs/workspaces.png) |
| **7 themes, 6 accents.** Basalt, Moss, Dusk, Ember, Abyss (true black for OLED), Glacier and Linen, with Azure, Jade, Saffron, Coral, Orchid or Volt as the accent, in both builds. | ![Glacier theme](docs/theme-glacier.png) |

Also: live previews, snap layouts, widgets (notes, now playing, timer, weather, calendar, battery, system), a privacy mode, and a **minimal build** that keeps just the overview, Alt+Tab, search, workspaces and themes.

## Tabscape 1.0

The first release under the Tabscape name (it grew out of WinOverview 2.4).

- **New name:** WinOverview is now **Tabscape**. Your settings and "Start with Windows" move over by themselves the first time it runs.
- **Alt+Tab is the default shortcut**, and only one shortcut works at a time: pick another one in Settings → General and Alt+Tab goes back to Windows. Settings can record Alt+Tab as a shortcut.
- **Alt+Tab moves tile by tile**, starting with the desktop you're on. The first press just opens the overview.
- **Workspaces**, **ghost-text suggestions** and **fuzzy app search**.
- **Name your desktops:** right-click a desktop's card ("Work", "Games"). Task View shows the names too.
- **Recent files:** type **/** on its own to see the files you opened lately (after your pinned ones).
- **Typo-proof search:** "dicsord" still finds Discord.
- **Your own close key:** set one in Settings → General (e.g. Win+Q; Ctrl+W by default) to close the highlighted window, even while searching.
- **Stack limit:** Settings → Layout → "Stack an app's windows" decides how many windows of one app a desktop shows before they stack.
- **Workspaces open every morning** if you want: switch on "Open every morning" in Settings → Workspaces.
- **What's new:** a short card the first time a new version runs.
- **7 new themes** and 6 new accent colours, now in the minimal build too, plus rounder corners everywhere.
- **Install Everything** for instant whole-PC file search, from Settings or the first-run window.

## Use it

Press **Alt+Tab**. (To use another shortcut, such as Alt+`, change it in Settings → General; Alt+Tab then goes back to Windows' own switcher.)

- **Click** a desktop to go there, or an app to open it
- **Drag** an app onto another desktop, or onto **+** to make a new desktop
- **Drag a desktop** onto another one to reorder your desktops
- **×** closes an app, or a whole desktop (its apps move to desktop 1)
- **Type** to search, **arrows** to move, **Enter** to open, **Delete** to close the selected app
- **1–9** jumps to that desktop, **Esc** closes the overview
- **Hold Alt and tap Tab** (or your shortcut) to move the highlight tile by tile, starting on the desktop you're on and then on to the next ones; let go of Alt to switch, **Esc** cancels. **Shift+Tab** goes back
- **Drag an app out of the panel** to snap it: pick a layout, and the app you were using fills the other side

![Snap picker](docs/snap.png)

**Search apps and files** — just start typing. Matching windows light up as before — now also by their **tabs**: a browser (Chrome, Edge, Brave, Firefox…) or File Explorer window lights up when one of its tabs matches, shows that tab's title, and opening it switches to that tab. The widgets fade out to make room for:
- **Apps** — everything in the Start menu (Store apps too). Opens a *new* copy, even if one is already running. The ones you start most come first
- **Files** — if [Everything](https://www.voidtools.com) is running (not installed? Settings → General → Install, or the button on the first-run window), straight from it (instant, whole PC, Everything's search syntax like `ext:pdf` works). Otherwise files and folders anywhere on your PC (your user folder, OneDrive and every drive; not Windows, Program Files or AppData), from Tabscape's own index (kept in `%AppData%\Tabscape`, updated in the background as files change; nothing to install)

| Key | Does |
|---|---|
| **Tab** / **→** with a greyed name after your text | fills in the rest of the top app's name (press again: as below) |
| **↓** / **Tab** | from the windows into apps and files (Tab: next section) |
| **Enter** | open (a folder opens in Explorer) · **Ctrl+Enter** opens its folder · **Shift+Enter** runs an app as admin |
| **→** | actions: Open, Run as administrator, Open with…, Open containing folder, Open in Terminal, Copy path, Copy file, Properties; for apps also **Pin to the top** and **Hide from search** |
| **← / →** on the windows | move between the matching windows (Ctrl+←/→ moves in the text) |
| **Alt+1…9** | that action straight away |
| **Ctrl+C** | copies the file itself (paste it in Explorer, WhatsApp, Discord…) |
| **Drag** a file or app | drop it anywhere: a folder, a chat, a browser upload |
| **Right-click** a folder | see what's inside (→ goes deeper, Enter opens) |
| **←** | back (closes the menu / goes up a folder) |
| **>** at the start | apps only (**>** alone: your pinned and most-used apps) · **/** at the start: files only |

**System and Settings, without a keyword** — type "res", "shut", "lock", "sleep", "sign out", "recycle"… and Restart, Shut down, Lock, Sleep, Sign out, Empty Recycle Bin or Task Manager show up at the top (the risky ones need Enter twice); "wifi", "blue", "display", "sound", "update"… show that page of Windows Settings. Each with Windows' own icon.

**While you search** the desktops and widgets step aside: the panel is just the search bar with the results rising in below — matching windows (and browser / Explorer tabs), system actions and apps on the left, files on the right.

**Keywords** — start the search with one of these words:

| Type | Does |
|---|---|
| `kill discord` | ends an app — every one of its processes at once (Discord's 6 show as one line, with the memory they use) |
| `= 12*(3+4)` | calculator: + − × ÷ ^ %, brackets, `sqrt`, `sin`, `log`, `pi`, `15% of 80`… Enter copies the answer |
| `g …` / `yt …` | search Google / YouTube |
| `run cmd` | runs a command (Shift+Enter: as administrator) |
| `set wifi` | opens that page of Windows Settings (display, bluetooth, sound, update, wallpaper…) |
| `note buy milk` | adds it to the Notes widget |
| `timer 10` | starts the Timer widget: `10` minutes, `90s`, `1h30`, `1:30` |
| `unhide` | apps you hid from search; Enter shows one again |
| `ws work` | opens the workspace "work": a new desktop with its apps started on it |
| `save work` | saves the apps open on this desktop as the workspace "work" (same name: replaces it) |
| `index` | what the file index covers, how many files, when it was built, and **Rebuild now** |

**Two views** (Settings → Show apps as):
- **Icons** — compact; hover an app to see a live preview of it
- **Live previews** — every desktop shows its windows live; tiles grow with the number of apps

![Live previews](docs/previews.png)

**Widgets** (Settings → Widgets, or the ✎ button): pick any of
- **Notes** — a quick checklist: add items, click one to strike it through
- **Now playing** — whatever's playing (Spotify, YouTube in a browser…) on a spinning record with its album art; click it to jump to the player
- **Timer** — 5 / 15 / 25 / 45 minutes, with a sound and a message when it's done
- **Weather** — for the city you set in Settings (from open-meteo.com, no account needed)
- **Calendar** — the month at a glance, today highlighted
- **Battery** — headphones, controllers, mice, keyboards and phones connected to the PC
- **System** — CPU, memory and disk use, live, and how long the PC has been on

![Widgets](docs/widgets.png)

**Layout** — two separate settings:
- **Placement:** *Fixed* (widgets sit inside the panel) or *Free* (widgets float in capsules anywhere on screen). In edit mode, **Join** puts widgets in one capsule so they move together (**Split** separates them, **Stack** turns them)
- **Arrangement:** *Row* (desktops side by side) or *Column* (desktops stacked) — works with either placement

![Capsule](docs/capsule.png)

**Widget size:** Small, Medium or Large (Settings), the same for every widget.

![Column layout](docs/vertical.png)

**Put it anywhere:** click ✎ (bottom-right of the panel) or *Edit layout…* in the tray menu, drag the panel (and, in Free layout, each widget) where you want it, then *Done*. It opens there from then on.

![A workspace opened on a new desktop](docs/workspace-desktop.png)

**Workspaces** (Settings → Workspaces): named lists of apps. Make one there (New workspace, Add app) or with `save <name>`, open it with `ws <name>`. Apps that run only once (Spotify, Teams, Discord…) just come forward on the desktop they're already open on.

**Privacy mode:** right-click an app in the overview (or pick apps in Settings → Privacy) and it shows only its icon: no live preview, no hover preview, no window title.

![Edit mode](docs/edit.png)

**Themes** (both builds): **Basalt** (warm stone), **Moss** (green-grey), **Dusk** (indigo-plum), **Ember** (amber-brown), **Abyss** (true black for OLED, teal edges), and two light ones, **Glacier** (icy blue) and **Linen** (warm paper); plus an accent colour: Azure, Jade, Saffron, Coral, Orchid or Volt (neon lime).

![Dusk theme](docs/theme-dusk.png)

Right-click the tray icon for **Settings**, **Start with Windows**, Restart and Quit.

Windows SmartScreen may warn you the first time because the app isn't signed: **More info → Run anyway**.

## Build it yourself

Needs [Rust](https://rustup.rs) and the *Desktop development with C++* part of Visual Studio Build Tools.

```
build.bat
```

The exe ends up in `dist\Tabscape.exe`. `run.bat` builds and starts it in one go.

**Minimal build:** `build-minimal.bat` makes `dist\Tabscape-Minimal.exe`: the overview, Alt+Tab, search, workspaces and themes, without widgets, floating capsules, hover previews or the updater.

## Windows key

Settings → **Windows key opens it**: tap the Windows key on its own and Tabscape opens instead of the Start menu (handy for search). Win+E, Win+D, Win+Shift+S and the rest work as always, and the Start button still opens Start. (In apps running as administrator Windows doesn't let Tabscape see the key, so Start opens there.)

## Update

Got a zip of new files? Put it in Downloads (or drop it on **update.bat**) and double-click **update.bat**. It lists what changes, saves the old files in `backup\`, closes Tabscape, builds and starts the new one. Your settings are kept.

## Uninstall

Run `uninstall.bat` (it's next to the exe in every release). It removes the settings, the "Start with Windows" entry and the exe.

## Credits

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

- UI: [Slint](https://slint.dev) (Royalty-free license)
- Virtual desktops: [winvd](https://github.com/Ciantic/VirtualDesktopAccessor) by Jari Pennanen (MIT), with Windows 11 22H2/23H2 support added by [Dxian998](https://github.com/Dxian998)
- Weather data: [Open-Meteo](https://open-meteo.com) (CC BY 4.0)
- Built with help from Claude (Anthropic)

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License

MIT — see [LICENSE](LICENSE).
