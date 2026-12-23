# Wisp

A tiny Windows browser where only the tab you're looking at is alive.

Wisp uses the Microsoft Edge WebView2 Runtime that Windows already has, so the program itself is one 1.3 MB file. When you leave a tab, Wisp saves a picture of it, its address, its history, the scroll position and what you typed, and then closes the page completely. Click the tab and you see the picture at once while the page loads again underneath.

## Download

Get `wisp.exe` from the [newest release](https://github.com/splx222/Wisp-browser/releases/latest), put it in a folder of your own, such as Documents, and start it. There's no installer.

The file isn't signed, so Windows may say "Windows protected your PC" the first time. If you trust this project, choose More info, then Run anyway.

## Updates

Settings (Ctrl+comma), **Check for updates**, or right-click an empty part of the frame. If there is a newer release here, Wisp downloads it, checks it against the hash GitHub gives for it, and puts it in its own place. **Restart Wisp** then starts the new version and brings your tabs back. If there is nothing newer, it says so.

Wisp never looks by itself, only when you click.

## Your tabs next time

Wisp saves your tabs when you close it and brings them back at the next start, all of them unloaded except the one you were looking at. Settings, When Wisp starts, **Start with an empty tab** switches that off; then no tabs are kept on the disk. Closing the last tab with Ctrl+W or its cross closes Wisp too, and that tab doesn't come back.

## Tab states

| Badge | State | Meaning |
|---|---|---|
| Solid dot | **Live** | Running. The tab you see, a tab playing sound, or one set to "Keep alive". |
| Two bars | **Paused** | You just left it. Going back is instant. It unloads after a while (1 minute unless you change it). |
| Dashed ring | **Unloaded** | Uses no memory. Click to load it again. |
| Exclamation mark | **Crashed** | The page's process died. Click to reload. |

Hover over a tab to see its state in words.

## Limits

- One heavy live tab (YouTube, Discord, Figma) still takes roughly 200–300 MB. Wisp saves memory on all the *other* tabs.
- WebView2's browser and GPU processes stay as long as any tab is live. Wisp can't go below that.
- Edge's shared processes keep some caches after pages are gone, tens of MB in a long session. Restarting Wisp clears them.
- An unloaded tab **reloads** when you come back. Video position and unsent text in rich editors (Discord, Google Docs) are lost unless the site saves them. Text in ordinary fields and the scroll position come back. Password, card and one-time-code fields are never saved.
- Pages that were the result of sending a form are not sent again by themselves. Wisp shows a Reload button instead.
- The RAM budget never touches the tab you see, tabs with sound, "Keep alive" tabs or running downloads. If those alone are over the budget, the total stays over it.
- When the total is over budget and no tab is left to unload, Wisp stops the background workers of all sites. Sites start them again when they need them.
- Extensions load only as unpacked folders and have no toolbar icon, badge or popup.
- The WebView2 Runtime is needed. Windows 11 has it, and nearly every Windows 10 PC. If it's missing, Wisp shows a button to Microsoft's download page.

## Shortcuts

| Keys | |
|---|---|
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close it, reopen the last closed one |
| Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+1 to 9 | Next, previous, or a certain tab (9 is the last) |
| Ctrl+K | Find an open tab |
| Ctrl+L | Address field |
| Alt+Left, Alt+Right, F5 | Back, forward, reload |
| Ctrl+wheel, Ctrl+0 | Zoom, reset zoom |
| Ctrl+Shift+S | Tabs across the top or down the side |
| Ctrl+B | Hide the sidebar, or bring it back |
| Ctrl+Shift+L | Lite mode (scripts, fonts and media off) for this site |
| Ctrl+H, Ctrl+J, Ctrl+comma | History, downloads, settings |
| Ctrl+Shift+M | What uses how much memory |
| F12 | Developer tools |
| Esc | Close a panel |

Right-click a tab for Pin, Keep alive, Unload now, Lite mode and Close. Right-click an empty part of the frame for the rest.

## The sidebar

With tabs down the side (Ctrl+Shift+S):

- **Wider or narrower:** drag its edge, from 160 to 480 px. Double-click the edge for the usual width. Pull it in very far and only the icons stay.
- **Hide it:** Ctrl+B, or the button at its top left that shows when you point at the sidebar. The page then fills the window.
- **While it's hidden:** point at the window's left edge and it slides out over the page. Move away and it goes back. It stays while you type an address or have a menu open. Ctrl+B while it's out keeps it there.

While it's hidden, the window has no visible title bar: to move the window, let the sidebar slide out and drag its empty top row. In this layout the window's top edge can only be dragged to resize where the sidebar is.

## Light and dark

Settings, Theme: like Windows, light or dark. Pages that have a dark version follow. Site icons that would be lost on the background, such as a black one in the dark theme, get a small tile behind them. If animation effects are off in Windows, Wisp doesn't animate either.

## Blocking

Two things block ads and trackers:

1. A bundled list of 49,425 domains ([source and licence](assets/blocklists/LICENSES.md)). Every match gets a 403, and the shield in the address field counts it.
2. Edge's own tracking prevention, set to Strict. It acts first, and what it stops isn't in the shield's count.

Click the shield to allow a site; that switches off both while you're on it. The shield also shows when you hover over the address field.

Nothing plays by itself, with or without sound, until you click or press a key on the page.

Effect on load time, median of four loads each, with Edge's tracking prevention on in both cases:

| Page | List on | List off |
|---|---|---|
| theguardian.com/international | 340 ms, 10 requests blocked | 336 ms |
| arstechnica.com | 360 ms | 434 ms |
| Wikipedia, World War II | 388 ms | 400 ms |

Single loads varied by up to 330 ms, so these differences mean little. What they do show is that checking every request doesn't slow pages down noticeably. On arstechnica.com the shield counted nothing: Edge had already stopped the ads.

## Build

You need Rust (the right version is picked up from `rust-toolchain.toml`) and the Visual Studio Build Tools with the C++ workload.

```powershell
cargo build --release
```

The result is `target\release\wisp.exe`. It needs no installer and no extra files.

### Publish a new version

1. Raise `version` in `Cargo.toml` and build once, so `Cargo.lock` follows.
2. Commit, tag it with the same number, and push both:

```powershell
git push origin main v0.3.0
```

GitHub then builds, tests and publishes `wisp.exe` (`.github/workflows/release.yml`). A few minutes later "Check for updates" finds it.

## Files

Everything is in `%LOCALAPPDATA%\Wisp`:

| | |
|---|---|
| `Profile` | WebView2's cookies, logins and cache |
| `Snapshots` | Pictures of unloaded tabs, at most 300 MB, deleted with their tab |
| `Extensions` | Put unpacked extension folders here |
| `blocklist.txt` | Your own list of domains to block, one per line |
| `session.json`, `history.json`, `settings.json`, `sites.json` | Open tabs, history, settings, and Lite and allowed sites |

Wisp's own code sends nothing anywhere by itself: no telemetry, no search suggestions. Only a click on Check for updates asks GitHub for the newest release, with nothing about you or your PC in the request. The Edge engine underneath still has its Microsoft services, such as SmartScreen, which checks sites and downloads for known threats. Wisp leaves that on.

`--data-dir=PATH` uses another folder. `--automation` is for the test scripts.

## Measured

On one Windows 11 laptop (build 26300, WebView2 159.0.4402.78) on 22 December 2026, with the scripts in `tests/acceptance`. Memory is private memory of Wisp and all its WebView2 processes together.

| | |
|---|---|
| Program size | 1.3 MB |
| One tab (freshly started) | 225 MB |
| The same tab + 29 unloaded, after opening all 30 sites | 321 MB (**+42.7 %, the goal was within 15 %**; an earlier run gave 250 and 327 MB, +30.8 %) |
| The same session after closing those 29 tabs | 316 MB, so the 29 tabs cost 5 MB |
| Wisp restarted with all 30 tabs | 229 MB |
| 20 heavy sites opened quickly, budget 600 MB | Peaks of 756, 893 and 764 MB in three runs while opening; back under 600 MB at most 2.1 s after the last one |
| Wisp's own process with 50 tabs | 15 MB |
| Snapshot on screen after clicking an unloaded tab | 13–71 ms |
| Back to a paused tab | 25–40 ms, no reload |
| Animations with 40 tabs, 144 Hz screen | One frame every 7 ms (median) for each of 15 movements, worst single gap 17.5 ms |
| Processor use while nothing moves | None measurable |
| CNN front page, full and Lite | 154 MB and 70 MB for the page's process |

Totals for the same pages vary by some tens of MB from run to run, because the live sites change.

Run the checks yourself with Python 3 and Pillow. They open their own Wisp with its own data folder:

```powershell
python tests/acceptance/checks.py C:\some\folder revive switch audio blocking lite crash tabs update
```

```powershell
python tests/acceptance/memory.py C:\some\folder flat
```

`motion.py` (peek, resize, themes, field, rapid, smooth) covers the sidebar, the themes and the animations.

Not tested: Windows 10, a clean Windows account, Narrator by ear, and a real hand on the mouse. The scripts send Wisp's windows the same messages a mouse and keyboard would.
