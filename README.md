<picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg"><img src="assets/logo-light.svg" width="96" alt="Wisp logo"></picture>

# Wisp

A tiny Windows browser where only the tab you're looking at is alive.

Wisp uses the Microsoft Edge WebView2 Runtime that Windows already has, so the program itself is one 1.5 MB file. When you leave a tab, Wisp saves a picture of it, its address, its history, the scroll position and what you typed, and then closes the page completely. Click the tab and you see the picture at once while the page loads again underneath.

## Download

Get `wisp.exe` from the [newest release](https://github.com/splx222/Wisp-browser/releases/latest), put it in a folder of your own, such as Documents, and start it. There's no installer.

The file isn't signed, so Windows may say "Windows protected your PC" the first time. If you trust this project, choose More info, then Run anyway.

## Updates

When there is a newer release here, an arrow appears at the bottom left of the sidebar (with tabs across the top, at the right end of the address row). Click it: Wisp downloads the new version, checks it against the hash GitHub gives for it, puts it in its own place and starts it with your tabs. If something is playing or downloading, it waits for a second click before it restarts.

To know about new versions, Wisp asks GitHub shortly after it starts and once a day. It only asks; nothing is downloaded until you click. Settings, **Look once a day**, switches that off. **Check for updates** there looks right away.

## Your tabs next time

Wisp saves your tabs when you close it and brings them back at the next start, all of them unloaded except the one you were looking at. Settings, When Wisp starts, **Start with an empty tab** switches that off; then no tabs are kept on the disk. With several windows, all of them come back if you leave Wisp with an update; if you close them one by one, the tabs of the last one do. Ctrl+Shift+T brings back tabs of a window you closed. Closing the last tab with Ctrl+W or its cross closes its window too, and that tab doesn't come back.

## The window

- **Move it** by dragging the top 32 px, anywhere from left to right. Over a page that strip is invisible; a faint line shows where it ends when you point at it. Clicks still reach the page, and videos keep playing while you drag.
- **New tab** (Ctrl+T, or the + after your tabs) is just the logo and a search field. It uses no engine, so you can open as many as you like. Paste several addresses into the field at once and each gets its own tab.
- **Several windows**: drag a tab out of its row and let go over the middle of the page, or anywhere outside the window, and it gets a window of its own. The page moves along as it is, without loading again. Drop it on another Wisp window's tabs to move it there. Ctrl+N opens an empty window.
- **Split screen**: drag a tab onto the left or right side of the page and it opens on that side; the half it will take is tinted. Or use the split button or Ctrl+Shift+E to put a second page beside the one you see, or right-click a tab and choose **Open beside this page**. Drag the gap between them. The same button goes back to one page.
- **The window buttons**: with tabs down the side, minimize, maximize and close slide down when you point at the window's top right corner, and go back up when you leave. With tabs across the top they're always there.
- **Downloads** is the button at the bottom right of the sidebar.
- **Never unload**: right-click a tab and choose Never unload to keep a site running in the background. Settings has the list.

With tabs across the top, the same buttons sit at the right end of the address row.

## Extensions

Click the puzzle piece at the top left, then **Get extensions**. On an extension's page in the Chrome Web Store or Edge Add-ons, Wisp asks whether to add it; the store's own button doesn't work here. A `.crx` file, a `.zip` or an unpacked folder can be added too. The same menu opens an extension, its settings, and switches it on or off.

Wisp checks a store package's signature before it unpacks it. It doesn't update extensions by itself: add one again for the newest version.

## Passwords and staying signed in

After you sign in somewhere, Wisp asks whether to save the password. Saved ones are filled in only on the exact site they came from. With several accounts, the key in the address field lets you choose. Settings, **Passwords** lists them, copies and removes them.

Some sites forget you when a browser closes. **Stay signed in** (Settings) keeps those sign-ins too, also for tabs that were unloaded. A site can still sign you out on its own side.

Both are kept only on this PC, encrypted for your Windows account. Anyone who can use that account, or a program running in it, can use them too.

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
- When nothing has loaded for 15 seconds, Wisp asks Windows to take back the memory that Edge's shared processes aren't using. Windows compresses it or writes it to the page file. The memory figure drops a lot then, and climbs again when you open the next page.
- An unloaded tab **reloads** when you come back. Video position and unsent text in rich editors (Discord, Google Docs) are lost unless the site saves them. Text in ordinary fields and the scroll position come back. Password, card and one-time-code fields are never saved.
- Pages that were the result of sending a form are not sent again by themselves. Wisp shows a Reload button instead.
- The RAM budget never touches the tab you see, tabs with sound, "Keep alive" tabs or running downloads. If those alone are over the budget, the total stays over it.
- When the total is over budget and no tab is left to unload, Wisp stops the background workers of all sites. Sites start them again when they need them.
- WebView2 gives extensions no toolbar button, badge or popup window. Wisp opens an extension's popup as a tab instead, and extensions that need more than that may not work.
- In a split screen both pages are live, so it takes the memory of two. The same goes for two windows: each shows a live page. The window itself costs next to nothing, and the RAM budget counts all windows together.
- On a site in Lite mode, the page starts below the strip that moves the window, because it runs no scripts that could share it.
- The WebView2 Runtime is needed. Windows 11 has it, and nearly every Windows 10 PC. If it's missing, Wisp shows a button to Microsoft's download page.

## Shortcuts

| Keys | |
|---|---|
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close it, reopen the last closed one |
| Ctrl+N | New window |
| Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+1 to 9 | Next, previous, or a certain tab (9 is the last) |
| Ctrl+K | Find an open tab |
| Ctrl+L | Address field |
| Alt+Left, Alt+Right, F5 | Back, forward, reload |
| Ctrl+wheel, Ctrl+0 | Zoom, reset zoom |
| Ctrl+Shift+S | Tabs across the top or down the side |
| Ctrl+Shift+E | Split screen, or back to one page |
| Ctrl+B | Hide the sidebar, or bring it back |
| Ctrl+Shift+L | Lite mode (scripts, fonts and media off) for this site |
| Ctrl+H, Ctrl+J, Ctrl+comma | History, downloads, settings |
| Ctrl+Shift+M | What uses how much memory |
| F12 | Developer tools |
| Esc | Close a panel, or put a tab you're dragging back |

Right-click a tab for Pin, Keep alive, Never unload, Unload now, Lite mode, Open beside this page, Move to a new window and Close. Right-click an empty part of the frame for the rest.

## The sidebar

With tabs down the side (Ctrl+Shift+S):

- **Wider or narrower:** drag its edge, from 160 to 480 px. Double-click the edge for the usual width. Pull it in very far and only the icons stay.
- **Hide it:** Ctrl+B, or the button at its top left. The page then fills the window.
- **While it's hidden:** point at the window's left edge and it slides out over the page. Move away and it goes back. It stays while you type an address or have a menu open. Ctrl+B while it's out keeps it there.

In this layout the window's top edge can only be dragged to resize where the sidebar is.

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
git push origin main v0.4.0
```

GitHub then builds, tests and publishes `wisp.exe` (`.github/workflows/release.yml`). A few minutes later "Check for updates" finds it.

## Files

Everything is in `%LOCALAPPDATA%\Wisp`:

| | |
|---|---|
| `Profile` | WebView2's cookies, logins and cache |
| `Snapshots` | Pictures of unloaded tabs, and their encrypted sign-in state, at most 300 MB, deleted with their tab |
| `Extensions` | Your extensions, one folder each |
| `passwords.dat` | Saved passwords, encrypted for your Windows account |
| `signins.dat` | Sign-ins that would end with the browser, encrypted the same way |
| `blocklist.txt` | Your own list of domains to block, one per line |
| `session.json`, `history.json`, `settings.json`, `sites.json` | Open tabs, history, settings, and Lite and allowed sites |

Wisp has no telemetry and no search suggestions. Its own code goes online for two things only: asking GitHub for the newest release (once a day unless you switch it off, with nothing about you or your PC in the request), and fetching an extension you clicked to add. The Edge engine underneath still has its Microsoft services, such as SmartScreen, which checks sites and downloads for known threats. Wisp leaves that on.

`--data-dir=PATH` uses another folder. `--automation` is for the test scripts.

## Measured

On one Windows 11 laptop (build 26300, WebView2 159.0.4402.78) on 22 December 2026, with the scripts in `tests/acceptance`. Memory is the private working set of Wisp and all its WebView2 processes together, the figure Task Manager shows. Versions before 0.3 counted reserved memory too and showed about twice as much, so don't compare their numbers with these.

| | |
|---|---|
| Program size | 1.5 MB |
| One tab, a Wikipedia article, once quiet | 76 MB |
| The same tab + 29 unloaded, after opening all 30 sites | 105 MB (+38 %, **the goal was within 15 %**; other runs gave 117 and 124 MB) |
| The same session after closing those 29 tabs | 116 MB, so the 29 tabs themselves cost nothing that can be measured |
| Wisp restarted with all 30 tabs | 76 to 88 MB |
| The same without the hand-back described under Limits | 188 MB for one tab, 298 MB for 30 |
| 20 heavy sites opened quickly, budget 600 MB | Peak of 811 MB while opening, under 600 MB from the last one on |
| Wisp's own process with 50 tabs | 12 to 15 MB |
| Three more empty windows | 0.3 MB |
| Only empty tabs, no page open | 11 MB in all |
| Snapshot on screen after clicking an unloaded tab | 24–38 ms |
| Back to a paused tab | 25 ms, no reload |
| Any command while Edge's process hangs completely | Answered within 61 ms |
| Animations with 40 tabs, 144 Hz screen | One frame every 7 ms (median) for each of 15 movements, worst single gap 16.4 ms |
| Processor use while nothing moves | None measurable |
| CNN front page, full and Lite | 119 MB and 63 MB for the page's process |

"Once quiet" means at least 15 seconds after the last page loaded. While you browse, expect 200 to 400 MB with a heavy page open.

Totals for the same pages vary by some tens of MB from run to run, because the live sites change.

Run the checks yourself with Python 3 and Pillow. They open their own Wisp with its own data folder:

```powershell
python tests/acceptance/checks.py C:\some\folder revive switch audio blocking lite crash hasty tabs update
```

```powershell
python tests/acceptance/features.py C:\some\folder strip exts split tabs passwords signins corners caps pull drag windows
```

```powershell
python tests/acceptance/memory.py C:\some\folder flat
```

`motion.py` (peek, resize, themes, field, rapid, smooth) covers the sidebar, the themes and the animations.

`frozen.py answers` stops Edge's process and checks that Wisp still answers; `frozen.py number` compares the memory shown with Windows' own count.

Not tested: Windows 10, a clean Windows account, Narrator by ear, a real hand on the mouse (so dragging tabs was checked with simulated mouse messages, and dragging the window by its top strip only up to the point where Windows takes over), and installing a real extension from a store (a self-made signed package from a local test server was used). The scripts send Wisp's windows the same messages a mouse and keyboard would.
