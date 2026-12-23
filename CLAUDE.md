# Wisp — a tiny Windows browser where only the tab you're looking at is alive

Working name: **Wisp** (rename freely; change it in one place: `src/app_info.rs`, plus `name` in `Cargo.toml`).

## What we're building

A Windows 10/11 desktop browser whose download is about 2 MB and whose RAM use stays flat no matter how many tabs are open. It does not ship an engine. It wraps the Microsoft Edge WebView2 Runtime that Windows already has, the same way the macOS "Search" browser wraps WebKit.

The one idea that makes it different: **ghost tabs**. Only the visible tab has a live WebView. When you leave a tab, Wisp saves a snapshot image, the URL, its own back/forward list, the scroll position and typed form text, then closes that tab's WebView completely. The tab strip still shows it. Clicking it shows the snapshot instantly and brings the page back to life underneath. Thirty tabs cost about what one tab costs.

Around that: a user-set RAM budget that Wisp enforces itself, ad/tracker/autoplay blocking before anything loads, and a Lite mode (scripts off) per site.

This is a personal project for one user on a Windows laptop (RTX 3050 Ti, 4 GB VRAM). Build the whole thing described here. Don't stop after a skeleton.

## Honest limits (keep these true in the UI and README, don't hide them)

- A heavy **live** tab (YouTube, Discord, Figma) still costs roughly 200–300 MB. That's the engine running the site. Wisp's win is that every other tab costs almost nothing.
- The **browser and GPU processes** of WebView2 stay up while any tab is live. That's the floor; we can't go below it.
- A revived tab **reloads**. Video position, unsent text in rich editors (Discord, Google Docs), and in-page app state are lost unless the site saves them itself. Plain `<input>` / `<textarea>` text and scroll position are restored by us.
- WebView2 can't restore its own navigation history. Wisp keeps its own per-tab history list, and Back/Forward on a revived tab navigates through that list.
- **Closing or unloading tabs doesn't give everything back.** Edge's shared processes (GPU, browser, audio) keep some caches after pages are gone, tens of MB in a long session. The unloaded tabs themselves cost almost nothing, and a restart clears it.
- **Extensions** have no toolbar icon, badge or popup in WebView2, and it takes them only as unpacked folders ([Microsoft docs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7)). Wisp fetches and unpacks them itself and opens an extension's popup page as a tab, but one that needs the tab it was opened over, a badge or a side panel may not work. Wisp's built-in blocker is the main ad blocker, not an extension.
- **Staying signed in** works as far as the site allows: Wisp keeps cookies and the tab's own storage, but a site can still end a sign-in on its server.
- **Saved passwords** are encrypted for the Windows account. Whoever uses that account, or a program running in it, can use them.
- Requires the **WebView2 Runtime**. It ships with Windows 11 and nearly all Windows 10 machines, but not every one ([Microsoft docs](https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution)).

## Design direction

**Reference: the macOS "Search" browser** (searchbrowser.app, github.com/driceroland/Search). What to take from it, in our own words: the page is the product and the browser almost disappears. There's no toolbar row, no start page, no bookmarks bar, no suggestion panels. One field does both addresses and search. Tabs sit across the top or down the left, the user's choice. Everything else (downloads, history, settings) opens as a panel over the page when asked for and closes with Esc. Quiet colours, light and dark pairs that follow the system. Wisp should feel like that on Windows, not like a copy of Chrome or Edge.

**The rule for every UI decision:** if it isn't needed right now, it isn't on screen. The default window shows tabs, the address field and the page, plus the few small buttons the user asked for: new tab, extensions, split screen, downloads, and an arrow when there's an update.

### UI is native, never HTML

All of Wisp's own UI is drawn natively with **Direct2D + DirectWrite** (text field: native `EDIT` control). Never build the tab strip, sidebar, panels or settings as an HTML page in a WebView. A WebView for the UI would start its own renderer and add tens of MB permanently, which defeats the whole point of the browser. Native UI costs a few MB in Wisp's own process.

### Window

- Custom title bar: tabs (top layout) or the address field (side layout) live in the caption area, with standard Windows min/max/close buttons and snap layouts working (handle `WM_NCHITTEST` / `WM_NCCALCSIZE` properly).
- Windows 11: **Mica** backdrop on the browser frame (`DwmSetWindowAttribute`, `DWMWA_SYSTEMBACKDROP_TYPE`), so the chrome picks up the desktop tint like Search's glass option. Windows 10: flat solid colour. The page itself is never translucent.
- Two themes, light and dark. Settings has **Theme: Like Windows** (default, updates live when the system setting changes)**, Light, Dark**. Web pages are told the choice too (`PreferredColorScheme`). Accent colour from the system, used sparingly (selected tab marker, focus ring).
- Font: Segoe UI Variable (Segoe UI on Windows 10), one size for tab titles, one for the address field. No bold except the selected tab's title.
- Spacing on an 8 px grid; corners 6 px; no drop shadows, no gradients, no borders except one 1 px hairline between chrome and page.
- Per-monitor DPI aware (v2); everything crisp at 100%–200%.
- The window has no `WS_SYSMENU` style: with it, Windows draws a second set of caption buttons behind ours on the Mica frame. Wisp draws and handles its own. Right-clicking empty chrome opens a small menu instead (New tab, Reopen, layout, History, Downloads, Extensions, Settings).
- **The window buttons are at the window's top right.** In the top layout they're always there. In the side layout they'd cover the page's corner, so they're hidden and slide down when the pointer is within 8 px of the top at that end (`CORNER`, a nearly invisible strip window like the sidebar's edge), and go back up 260 ms after it has left. While they're out they lie in a small plate with the frame's colour, and that corner is cut out of the page's window (`win::cut`). A Lite page has a real strip, so there they stay.
- **Several windows** (`src/window/many.rs`), all in one process with one environment: Ctrl+N, a tab's menu, or a tab dragged out. Every window has its own tabs, split screen and panels; settings, history, downloads, extensions, the RAM budget and the 2-paused-tabs cap are shared. Each window shows a live page. Closing one of several puts its tabs on the list for Ctrl+Shift+T; closing the last one ends Wisp.
- **The whole top strip moves the window**, 32 px high (`chrome::GRIP`), from the left edge to the buttons. Over the sidebar and in the top layout it's ordinary frame. In the side layout it's invisible over the page: the page reaches the window's top, a faint line shows the strip's lower edge while the pointer is in it, a plain click still goes to the page, and only pressing and dragging moves the window. The page keeps running meanwhile.
  - The page's script tells Wisp about the pointer and the drag (`ghost::scripts::PAGE`); drags that start in a text field, a slider or something the page itself lets you drag belong to the page.
  - A **Lite** page runs no scripts, so it starts below a real strip of the frame instead (`strip_px`).

### Address field

- One field for URL and search. Shows the domain only when not focused (`wikipedia.org`), the full URL when focused.
- Back, forward and reload are small icons at the field's left; back/forward hide when unavailable.
- Inside the field's right end, shown only when relevant: the shield with the blocked count (when > 0), the **Lite** chip (when Lite is on, or on hover; the shield shows on hover too, so a site can be allowed even when only Edge blocked something), and the memory pill (total vs budget; click opens the debug overlay). Nothing else lives in the chrome.
- Several addresses pasted at once (one per line or with spaces between) open as that many tabs, at most 200; only the first one loads.
- Autocomplete from local history and open tabs only; nothing is sent anywhere until Enter. It completes inside the field (Up/Down for other matches); there is no suggestion panel.

### Tabs: two layouts, switchable

- **Top (horizontal):** one row in the title bar. Tabs shrink evenly as more open, down to favicon + state badge only; beyond that the row scrolls with the wheel. The address field is a slim row (about 36 px) under the tabs.
- **Side (vertical):** a sidebar on the left (default width 240 px) with the address field at its top and tabs listed below, so the page gets the full window height.
  - **Resize:** drag its edge, 160–480 px. Pulled in below 110 px it becomes a 48 px icon column (favicons + state badges). Double-click the edge for the default width. The width is remembered.
  - **Hide:** **Ctrl+B**, the button in the sidebar's top row, the window menu or Settings (Sidebar: Full, Icons only, Hidden). The page then gets the whole window.
  - **Peek:** with the sidebar hidden, resting the pointer at the window's left edge for 60 ms slides it out over the page, and it goes back 260 ms after the pointer has left. It stays out while the pointer is in it (12 px of slack), while an address is typed, during a drag and while a menu is open. Passing the edge quickly doesn't open it. Ctrl+B or the pin button while it's out keeps it. Hovering the icon column opens it the same way. When it's hidden with the pointer at the edge, the pointer has to move off first.
- Switch layouts in Settings or with **Ctrl+Shift+S**, instantly, without restarting and without reloading or changing any tab's state. Remember the choice.
- Both layouts support: drag to reorder, middle-click to close, the right-click menu ("Keep alive", "Unload now", "Lite mode", "Close"), and pinned tabs that shrink to their favicon at the start of the list.
- A "+" is always at the end of the tabs ("New tab" in the sidebar). "Pin" is in the tab menu too.
- **Buttons:** in the side layout, hide the sidebar, extensions and split screen are at the sidebar's top left, downloads at its bottom right and the update arrow at its bottom left. In the top layout the same ones sit at the right end of the address row. The arrow is there only when there's a newer version; a click updates and starts the new one.
- **Logo:** the user's own, a ring of 16 dots. Black in the light theme, #d0d0d0 in the dark one (pure white glares), drawn as shapes (`stage::logo`). A small one is the icon of an empty tab. The program's icon is the small black one on a white tile, so it shows on any taskbar (`assets/make_logo.py`).
- **New tab page:** the logo, one field in the middle, nothing else, drawn by Wisp. It has no WebView, so an empty tab costs a few KB. Each keeps what was typed in it. Any number can be opened.
- Ctrl+click, middle-click and Shift+Ctrl+click on a link open it as an **Unloaded** background tab: it costs nothing until you look at it.
- **Ctrl+K**: quick tab finder over the page; type to filter open tabs by title or domain, Enter to jump. Ghost tabs are included and revive on jump.
- **Carrying a tab:** dragged more than 24 px out of its row or sidebar, a tab comes off and follows the pointer as a small card that says what letting go does. Over the left or right 30 % of the page: beside it, on that side, with the half it will take tinted. Over the middle or outside: a window of its own there. On another Wisp window: into its row, or beside its page. Back over the row it's an ordinary reorder, and Esc puts it back. The page moves with its tab (`SetParent`) and isn't loaded again.
- Hovering an Unloaded tab for 500 ms shows its snapshot thumbnail in a small preview card.

### Split screen

Two tabs side by side (`src/window/split.rs`): drag a tab onto the left or right side of the page, the split button, Ctrl+Shift+E, or "Open beside this page" in a tab's menu. Dropped on a side of two pages, a tab takes that one's place; one of the two dropped on the other side swaps them. Both are Live and exempt from unloading while they're shown. The gap between them can be dragged (20 to 80 %). Going to a third tab leaves both like any other tab; going back to either brings both. Closing one gives the other all the room. The pair is saved with the session. It costs what one more live page costs, and nothing when it isn't used.

### Movement

Everything that changes place, size or visibility glides: tabs opening, closing, reordering and being dragged, the selected marker, hover, layout switches, the sidebar, panels, the finder, cards, and the change of theme.

- Movement is critically damped springs (`src/ui/anim.rs`): no bounce, and a new target halfway through carries on from the current speed. Most of a movement is over in about 0.2 s and all of it in about 0.5 s.
- The draw functions stay immediate-mode and ask an animation table for the current value of each thing. Nothing runs while nothing moves.
- One frame per screen refresh, timed from the compositor's timetable (`DwmGetCompositionTimingInfo`) with a high-resolution timer. Not `DwmFlush`: it returns only about four times a second while the window is covered.
- The page is **moved** with the frame but only resized once per movement, because resizing a web page on every frame stutters.
- Popups are per-pixel layered windows (`UpdateLayeredWindow`), so position, size, opacity and picture change together. The hidden sidebar's edge is a nearly invisible strip window, because the page would otherwise get the mouse.
- With Windows' "Animation effects" off, everything jumps straight to its place.
- After the mouse closes a tab, the others keep their width until the pointer leaves the row, so the next close button lands under it.

### Tab state indicator (must be unmistakable)

Every tab, in both layouts and in the folded sidebar, shows its memory state at a glance. The user knows three states, and these are the only names used in UI text, tooltips, menus and Settings: **Live**, **Paused** (the in-between step for a tab you just left, before it's fully unloaded) and **Unloaded**. In code they map to `LIVE`, `WARM` and `GHOST` (see Tab states). A tab that keeps running in the background (Keep alive or audio) counts as Live. It must read correctly **without colour** (shape and opacity carry the meaning; colour only adds to it) and at the smallest tab size.

| State | Badge on the favicon's lower-right corner | Rest of the tab |
|---|---|---|
| **Live** (visible tab) | solid filled dot | full-colour favicon, full-opacity title, selected marker (accent bar on the tab's edge) |
| **Live, in background** (Keep alive, or playing audio) | solid filled dot, plus a speaker glyph if audio | full-colour favicon, full-opacity title |
| **Paused** (`WARM`, suspended) | pause glyph (two short bars) | full-colour favicon, title at 80% opacity |
| **Unloaded** (`GHOST`) | hollow dashed ring | **greyscale favicon**, title at 50% opacity |
| **Reviving** | the ring spins | fades to Live when the page appears |
| **Crashed** | small exclamation mark | greyscale favicon, title at 50% opacity |

- **Faint favicons get a tile.** An icon that would be lost on the frame (a black one in the dark theme, a white one in the light theme) is drawn slightly smaller on a rounded tile in the text colour, in every state. It's judged once per icon and theme, by the share of its ink that stands out in brightness: under 45 % in dark, under 15 % in light, where black lettering on white reads well by itself.
- Tooltip on every tab says the state in words with its cost, e.g. "Unloaded, uses no memory, click to reload" or "Live, 240 MB" or "Paused, will unload in 40 s".
- The state is exposed to screen readers (UI Automation name includes the state).
- Settings has a one-line legend of the badges so the user can learn them once.
- Badge size scales with DPI and never shrinks below legibility; in the narrowest horizontal tabs the favicon and badge are the last things to disappear.

### Panels

Anything that draws over the page (panels, tab finder, preview card, the peeking sidebar) must be its own owned popup window, because the WebView2 child window covers anything the main window draws in that area.

The extension button opens a small list under it: a click opens an extension's page, a gear its settings, a switch turns it off, and below are Get extensions, From a file and Manage. Questions (save this password, add this extension) are one small card at the page's top right.

Settings, downloads, history, passwords and the full extension list open as one panel sliding over the right side of the page, from the window's top to its bottom (or a centred card in narrow windows), drawn natively, closed with Esc or a click outside. No separate windows, no dialogs except the WebView2-missing one.

### What this costs in RAM

Close to nothing: the tab strip, sidebar, badges and panels are a few MB in Wisp's own process. Thumbnails stay as compressed JPEG bytes in memory (tens of KB each) and are decoded only while a preview card is showing. Mica is drawn by Windows' compositor, not by Wisp. The only design choice that would cost real RAM is an HTML/WebView UI, which this brief rules out.

## Stack (decided)

- **Rust (stable, `x86_64-pc-windows-msvc`), plain Win32, Cargo.** The user chose Rust over C++. RAM use is the same either way (Wisp's own code is a few MB; WebView2 is the rest). Rust gives fewer crashes and memory-safety bugs; the cost is a slightly bigger exe (~1–2 MB) and slower builds.
- **Crates, pinned to versions that match each other** (checked on crates.io, Dec 2026):
  - `webview2-com = "0.39"`: Rust bindings for the full WebView2 Win32 API plus completion-handler helpers. Its bundled SDK includes everything this brief uses: `ICoreWebView2_19` (memory target level), `ICoreWebView2_22` (`AddWebResourceRequestedFilterWithRequestSourceKinds`), `ICoreWebView2Profile7` (extensions), `ICoreWebView2EnvironmentOptions6` (`AreBrowserExtensionsEnabled`), `ICoreWebView2Environment8` (process infos), tracking prevention. On the MSVC target it links `WebView2LoaderStatic` automatically, so there's no loader DLL to ship.
  - `windows = "0.62"` and `windows-core = "0.62"`: **must match the version `webview2-com` uses.** The newest `windows` (0.101) is a different major line and its types won't fit `webview2-com`'s. Only bump both together, when `webview2-com` moves. Enable just the features needed (Win32 Foundation, WindowsAndMessaging, Controls, Gdi, Direct2D, DirectWrite, Imaging (WIC), Com, ProcessStatus, Threading, Shell, Registry, HiDpi).
  - `serde` + `serde_json` for settings and session files. Nothing else without asking.
  - **Not `wry`/`tao`.** wry is built around one webview per window and its own lifecycle; Wisp needs many controllers in one window, closed and recreated constantly, with the raw COM interfaces. Use `webview2-com` directly.
- UI: Win32 through `windows`, drawn with **Direct2D + DirectWrite**, address field as a native `EDIT` control, snapshots via **WIC**, as set out in Design direction. No GUI framework crate and never a WebView for Wisp's own UI.
- Threading: everything WebView2 runs on the single UI (STA) thread. App state lives in one thread-local `RefCell` with one `App` per window. `HERE` says which window a message, a queued job or an event is for (`at_window`, `with_window`, `each`); an event about a tab goes to the window that has that tab now, and tab ids are unique over all windows. What the windows share is swapped into the one that works (`App::hand_over`), so add a new shared field there. WebView2 handlers only post events to it, and calls out of it are queued with `later(..)` and run after the borrow ends. WebView2 can fire events **re-entrantly** inside a call you're making (e.g. `Close`, `Navigate`), so never hold a `RefCell` borrow across a WebView2 call; and calls into Edge can **wait for its process**, so nothing that must answer at once may call it directly (that froze Wisp on slow PCs before 0.3); take what you need, drop the borrow, then call. A `BorrowMutError` panic here is the most likely crash; design for it from the start.
- `Cargo.toml` release profile:
  ```toml
  [profile.release]
  opt-level = "z"
  lto = true
  codegen-units = 1
  panic = "abort"
  strip = true
  ```
  and `.cargo/config.toml` with `rustflags = ["-C", "target-feature=+crt-static"]` for `x86_64-pc-windows-msvc`, so the exe runs without the VC++ redistributable. Use `#![windows_subsystem = "windows"]` so no console window opens. Embed an icon and a manifest (per-monitor-v2 DPI awareness, Common Controls v6) with a small build script.
- Target size: **exe ≤ 2 MB.** If a crate would break this, raise it with the user instead of adding it.
- Toolchain: Rust via rustup plus Visual Studio Build Tools (C++ workload, for the MSVC linker and Windows SDK). If either is missing on the user's PC, tell them what's needed and ask before installing anything.
- Runtime check at startup: call `GetAvailableCoreWebView2BrowserVersionString`. If it's missing, show a dialog with a button that opens Microsoft's WebView2 download page. Don't bundle the bootstrapper (it's ~2 MB).

## Architecture

```
Cargo.toml
.cargo/config.toml    static CRT
build.rs              embeds icon + app manifest
src/
  main.rs             entry, single-instance (named mutex + WM_COPYDATA to forward URLs)
  app_info.rs         name, version, folders, GitHub project
  update.rs           "Check for updates": newest release, download, check, swap the exe
  ext/                extensions: folders, manifests, store packages (own ZIP and CRX reader)
  window/             windows, layout, DPI, keyboard shortcuts, split.rs, many.rs (several windows, carried tabs), extras.rs (cards, sign-ins, strip)
  tabs/               Tab model, TabManager, state machine, history list
  web/                WebView2 environment, controller lifecycle, scripts
  ghost/              snapshot capture, state capture/restore scripts, snapshot cache
  budget/             memory sampling, budget enforcement
  block/              request filtering, list loading, matching
  ui/                 animation, title bar, top tab strip, sidebar, state badges, address field, tab finder, panels, debug overlay
  storage/            settings + session file (JSON), per-site modes, vault.rs (passwords), signins.rs (session cookies)
assets/blocklists/    bundled domain lists (see Blocking)
tests/                integration tests; unit tests live next to the code in #[cfg(test)] modules
```

### One environment, one controller per live or warm tab

- Create **one** `CoreWebView2Environment` for the whole app, user data folder `%LOCALAPPDATA%\Wisp\Profile`. Microsoft recommends one shared environment for tabbed apps to save memory ([performance docs](https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance)).
- Each non-ghost tab owns one `CoreWebView2Controller` hosted in a child HWND.
- Fact that shapes the design: renderer processes are **per site, not per tab**. A renderer can serve frames in several WebViews that share the user data folder ([process model docs](https://learn.microsoft.com/microsoft-edge/webview2/concepts/process-model)). So ghosting one of three YouTube tabs frees little until all three are gone. The budget logic must measure real process memory, not assume "one tab = one process".
- To ghost a tab: remove event handlers, then `CoreWebView2Controller.Close()`, then release all references. **Never `Close` while an `AddScriptToExecuteOnDocumentCreated` is unanswered:** Edge then answers into freed memory and takes Wisp down (found in 0.3.0 by closing tabs while their page was being made). `View::close` waits for the answer. Microsoft says `Close` is how to shut down the associated processes, and warns that lingering handlers and closures leak ([process model](https://learn.microsoft.com/microsoft-edge/webview2/concepts/process-model), [performance](https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance)).

### Tab states

UI names: `LIVE` and `WARM-AUDIO` show as **Live**, `WARM` as **Paused**, `GHOST` as **Unloaded**. Never show the internal names to the user.

```
LIVE  --leave-->  WARM  --(timer or budget)-->  GHOST
  ^                 |                              |
  +-----click-------+-------------click------------+  (revive: new controller, navigate, restore)
```

- **LIVE**: the visible tab. `IsVisible = true`, `MemoryUsageTargetLevel = Normal`.
- **WARM**: tabs you just left. Controller kept, `IsVisible = false`, then `TrySuspendAsync()`. Switching back is instant (`Resume()`). Warm time comes from the **Unload after** setting (default 60 s, see below), at most 2 warm tabs. Use suspend/resume only; don't also set `MemoryUsageTargetLevel` by hand, because Microsoft says not to mix the two and `TrySuspendAsync` already sets it to Low ([API docs](https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2.memoryusagetargetlevel)).
- **WARM-AUDIO**: a tab playing audio (`IsDocumentPlayingAudio`) is never suspended or ghosted; set `MemoryUsageTargetLevel = Low` instead, since Low keeps scripts running ([same docs](https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2.memoryusagetargetlevel)).
- **GHOST**: no controller. Holds: snapshot file path, a small in-memory thumbnail, URL, title, favicon, our history list + index, scroll X/Y, captured form fields, Lite flag.
- The audio exemption lasts 10 s after the sound stops, so a gap between two songs doesn't unload the player.
- **Unload after** (Settings): how long a tab you left stays Paused before it's Unloaded. Choices: Immediately, 15 s, 30 s, 1 min (default), 2 min, 5 min, 10 min, Never. Immediately skips Paused and unloads on leave. Never keeps tabs Paused until the RAM budget or the 2-warm-tab cap unloads them; if the budget is also Off, Settings says in one line that paused tabs then stay in memory. A change applies at once to tabs already Paused (re-time them from when they were left), with no reload. Saved in the settings file. The Paused tooltip's countdown follows it.
- **Never unload** (Settings, or a tab's menu): a list of sites whose tabs are always kept alive, like "Keep alive" for each of them.
- Exempt from ghosting: pinned-as-"Keep alive" tabs (user toggle per tab, e.g. Discord), tabs of sites on the Never unload list, both sides of a split screen, tabs playing audio, tabs with an active download, tabs in fullscreen, the tab with DevTools open.

### Capturing a ghost (in this order, before Close)

Steps 1 to 3 happen the moment a tab is **left**, while its page is still visible (the new tab is already on top). A hidden or suspended page can't be captured, and a Paused tab can't change any more. Close follows when the tab is unloaded.

1. `CapturePreviewAsync` as **JPEG** to `%LOCALAPPDATA%\Wisp\Snapshots\<tabId>.jpg`. Only call it after `ContentLoading` has fired for the current page, or it captures the previous page ([API docs](https://learn.microsoft.com/dotnet/api/microsoft.web.webview2.core.corewebview2.capturepreviewasync)). If the page never loaded, skip the snapshot and show a plain card.
2. Make a ~320 px wide JPEG thumbnail with WIC and keep only its compressed bytes in memory (decode it only while a preview card shows).
3. Run a capture script with `ExecuteScriptAsync` that returns JSON: `scrollX`, `scrollY`, and values of `input`/`textarea`/`select` fields keyed by a stable selector (id, then name, then DOM path). It **must skip** `type=password`, `type=hidden`, `type=file`, and any field with `autocomplete` starting `cc-` or equal to `one-time-code`. `ExecuteScriptAsync` runs even when page scripts are off ([API docs](https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2settings.isscriptenabled)), so this works in Lite mode too.
4. Close the controller (see above).

### Reviving

1. Paint the full-size snapshot immediately (decode from disk with WIC), dimmed slightly with a small spinner.
2. Create a controller, apply the tab's Lite setting, navigate to the URL.
3. On `NavigationCompleted` (success), run the restore script: refill fields, then scroll. Retry the scroll once after 500 ms for pages that grow late.
   If a page never finishes loading, this happens 4 s after its DOM is ready instead.
4. Cross-fade from snapshot to the live page. If navigation fails, keep the snapshot and show the error bar with Retry.
   This is for revives; a first visit that fails shows Edge's own error page.
5. Do not re-submit POST pages. If the saved entry came from a POST, show "This page was a form submission" with a Reload button instead.

### RAM budget

- Setting: budget in MB (default **600 MB**, minimum 300) plus "Off".
- Every 2 s, call `Environment.GetProcessInfos()`, open each PID, read `PrivateWorkingSetSize` with `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX2`), add Wisp's own process. That total is "Wisp memory", and it's the figure Task Manager shows. `PrivateUsage`, used before 0.3, also counts memory that was only reserved and showed about twice as much; it's only the fallback for older Windows 10. The pill changes from 2 MB of difference on.
- Over budget: suspend warm tabs first, then ghost tabs in least-recently-used order (skipping exempt ones), re-measuring between each step, until under budget or only the live tab and exempt tabs remain. Never touch the live tab.
- **Dropping caches.** Closed pages leave tens of MB of caches in WebView2's browser and GPU processes. 3 s after an unload Wisp sends the DevTools command `Memory.simulatePressureNotification` with level `moderate` through the live tab; when over budget with nothing left to unload, level `critical`, at most every 10 s. 9 s after the gentle signal one `critical` follows, once.
- **Handing back.** 15 s after the last page load or unload, Wisp asks Windows to take back what Edge's GPU, browser and utility processes don't use (`EmptyWorkingSet`), once, and not while something plays. What they still need they take again at once; the rest gets compressed or goes to the page file, so it's no longer in RAM but Windows still keeps it somewhere. Page processes are left alone.
- **Leftover service workers.** A closed page's service worker keeps its renderer (often 100 MB or more) for another 30 s, some for minutes. With both of the signals above, Wisp also stops the workers that no open page uses (`ServiceWorker.stopWorker`, found through `controlledClients`); those of open pages and of extensions are left alone. When over budget with nothing left to unload and a renderer without a page exists, Wisp stops all service workers through the DevTools command `ServiceWorker.stopAllWorkers`, once per round of unloads. The visible page's worker stops too and starts again on demand. Measured with 20 heavy tabs: over 600 MB for 10.3 s after the last tab without this, 0.5 s and 2.1 s with it.
- Wisp also gives back its own drawing buffers and heap caches every 10 s while no panel is open. Text is drawn without Direct2D clipping and colour-font options unless a string needs them, and the notch behind the badges is cut into the favicon once: per tab, those cost several MB of Direct2D buffers.
- Show the total and budget in the memory pill in the address field (see Design direction; click opens the debug overlay).
- **Debug overlay** (Ctrl+Shift+M): each tab's state, each WebView2 process with kind and MB, total vs budget. This is how you (Claude Code) verify the memory claims.

## Blocking

- **Tracking prevention**: set `Profile.PreferredTrackingPreventionLevel = Strict`. Cheap and built in. It acts before `WebResourceRequested`, so what it blocks (mostly the biggest ad networks) shows as `ERR_BLOCKED_BY_CLIENT` instead of our 403 and isn't in the shield's count. It's one switch for the whole profile; Wisp turns it off while the visible tab is on an allowed site, otherwise "allow this site" wouldn't really allow it.
- **Domain blocklist**: bundle a compact domain list (for example a hosts-style ads+trackers list, converted at build time to one sorted file of domains). Load it into a hash set of domain strings; match a request host and each parent domain (`a.b.ads.com` → `b.ads.com` → `ads.com`). Check the list's license and record it in `assets/blocklists/LICENSES.md`. Users can add their own list file and a per-site "allow" exception.
- Hook it with `WebResourceRequested` and a `*` filter registered with request source kind **All**, so iframes, shared workers and service workers are covered too ([enum docs](https://learn.microsoft.com/fr-fr/microsoft-edge/webview2/reference/winrt/microsoft_web_webview2_core/corewebview2webresourcerequestsourcekinds)). Block by setting a `403` response with an empty body ([request handling docs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/webresourcerequested)). Keep the handler allocation-free and fast; every request passes through it. Measure page load on 3 sites with and without the filter and note the difference in the README.
- **Autoplay**: start the environment with `AdditionalBrowserArguments = "--autoplay-policy=document-user-activation-required"`. This is a Chromium switch, not a documented WebView2 API, so it was verified: it works, but only together with `--disable-features=PreloadMediaEngagementData,MediaEngagementBypassAutoplayPolicies`. Without that, Chromium's built-in list of media sites lets YouTube start by itself after visiting another site. It only covers media with sound; muted video still starts, which news sites use everywhere. So an injected script (`AddScriptToExecuteOnDocumentCreated`) holds muted media until the first click or key press on the page.
  Edge counts any script **or message** sent into a page as a user's click, which lifts this rule. So nothing is sent into a page while it loads: what the page's script must know (the strip's height) is written into it beforehand (`View::set_grip`).
- Show a per-tab blocked count in the address bar's shield icon. Clicking it toggles "allow this site".

## Lite mode

- Per site (by registrable domain), remembered in `storage/sites.json`. Lite = `Settings.IsScriptEnabled = false` and block `Font` and `Media` resource contexts.
- Default for unknown sites: **Full**. (The user can switch the global default to Lite in Settings.)
- One click on the address bar's "Lite" chip, or **Ctrl+Shift+L**, flips the mode and loads the page again in a new controller: a plain reload keeps the old renderer and most of its memory. The setting only applies to future navigations, so a reload is required ([API docs](https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2settings.isscriptenabled)).

## Extensions

- Enable with `CoreWebView2EnvironmentOptions.AreBrowserExtensionsEnabled = true`.
- Load every subfolder of `%LOCALAPPDATA%\Wisp\Extensions` with `Profile.AddBrowserExtensionAsync`. The Extensions panel lists them with on/off, settings and remove.
- **Installing:** on an extension's page in the Chrome Web Store or Edge Add-ons, Wisp shows a card "Add this extension to Wisp?". On a click it downloads the package from that store, checks that it's signed with the key the extension's id is made of (CRX3, RSA; anything else is refused), unpacks it into the folder and starts it. A `.crx`, a `.zip` or an unpacked folder can be added too. Nothing is downloaded without that click.
- Edge's store sends its packages over plain http. That's allowed only for these signed files (`http::get(.., signed)`).
- Wisp doesn't update extensions; adding one again gets the newest version.
- Disabled extensions are remembered in the settings file. Remove deletes the files of one from a store and leaves any other folder on disk.
- State the limits in the panel in plain words: a popup opens as a tab, no toolbar button or badge ([Microsoft docs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7)).

## Basic browser features (keep them small)

- Tabs: new (Ctrl+T), close (Ctrl+W), reopen closed (Ctrl+Shift+T), next/prev (Ctrl+Tab). Layouts, menus, tab finder and badges are in Design direction.
- Address field: URL or search (default DuckDuckGo, changeable in Settings). Ctrl+L focuses it.
- Back/Forward/Reload, F5, Alt+Left/Right. Zoom with Ctrl+wheel and Ctrl+0.
- New window: Ctrl+N.
- `NewWindowRequested` → open as a new tab, never a separate window. Popups that didn't start with a click are blocked.
- Ctrl+H, Ctrl+J and Ctrl+comma open History, Downloads and Settings.
- Downloads: keep WebView2's default download UI.
- Fullscreen: honor `ContainsFullScreenElementChanged` by hiding the tab strip.
- F12 opens DevTools for the live tab.
- **Session restore**: on exit save every tab (as ghost state) to `%LOCALAPPDATA%\Wisp\session.json`. On launch, restore them all as ghosts and make only the last active one live. With several windows open, all of them are saved with their places (`more`), and each comes back. Fifty restored tabs should cost nothing. **Optional** (Settings, When Wisp starts: Bring my tabs back, the default, or Start with an empty tab): when off, no session file is written and the snapshots are deleted on exit. A restart after an update always brings the tabs back.
- **Passwords**: after a sign-in Wisp asks whether to save it (Save, Not now, Never here). They're in `passwords.dat`, encrypted with Windows' DPAPI for this Windows account, read only when a page has a password field or the list is open. Filled in only on the exact host they were saved on and only over https (or this PC). With several accounts, the key in the address field chooses. The list (Settings, or the window menu) shows, copies and removes them; a copied one leaves the clipboard after 30 s and stays out of the clipboard history. Can be switched off.
- **Stay signed in** (Settings, on by default): cookies that would end with the browser are kept in `signins.dat`, and an unloaded tab's `sessionStorage` in `Snapshots\<tabId>.tab`, both encrypted the same way. Switching it off deletes them.
- **Check for updates** (first item in Settings, and in the window menu). **Look once a day** (on by default) only asks whether there's a newer version and shows the arrow; downloading always needs a click. Asks `api.github.com` for the newest release of `app_info::REPO`, and if its tag is a higher version downloads `wisp.exe` from that release, checks length and SHA-256 against what GitHub states, renames the running exe to `.old` and puts the new one in its place. Then the button in Settings says Restart Wisp. The arrow does all of it in one click and starts the new version, unless something is playing or downloading; then it waits for another click. Says "There is no update" otherwise. WinHTTP and BCrypt from the `windows` crate, no extra crate (`src/web/http.rs`, `src/update.rs`).
- **Releases**: pushing a tag `vX.Y.Z` that matches `Cargo.toml` makes GitHub build, test and publish `wisp.exe` (`.github/workflows/release.yml`).
- Optional "Make default browser" button in Settings that writes HKCU registration only and opens the Windows Default apps page. It must not run unless the user clicks it.

## Rules

- No telemetry, no network calls of Wisp's own except the user's browsing, the update question to GitHub (once a day unless switched off, or on a click), and an extension the user clicked to add (the WebView2 Runtime updates itself through Windows, which keeps the engine patched).
- Never store passwords or card fields in ghost state, session files or logs. The one place for passwords is `passwords.dat`, encrypted, and only after the user clicked Save.
- Snapshot cache: delete a tab's snapshot when the tab closes; cap the folder at 300 MB, oldest first.
- A page's default background is white in dark mode too; pages without their own colours are black text on white paper.
- Every WebView2 async call checks its HRESULT and has a failure path. Handle `ProcessFailed`: if a renderer crashes, turn affected tabs into ghosts with their last snapshot and a "Page crashed, click to reload" note. A crash of only an iframe's renderer leaves the tab alone; the engine shows that inside the page.
- Don't add a crate, a framework or a background service without asking the user first.
- No `unsafe` outside the thin wrappers around COM/Win32 calls in `web/`, `ui/` and `budget/`; each `unsafe` block gets a one-line comment saying why it's sound.
- Keep this file as the source of truth. If you change a decision, update the section here in the same change.

## Done means (acceptance checks)

Verify each one yourself on the user's machine and report the numbers.

1. `cargo build --release` gives a `wisp.exe` of **≤ 2 MB** that runs on a clean Windows 11 user account with no redistributables installed.
2. With the WebView2 Runtime missing (simulate by forcing the check to fail), Wisp shows the friendly dialog instead of crashing.
3. **Flat memory**: open the same 30 mixed URLs (news, Wikipedia, GitHub, Reddit, a YouTube video paused, docs sites). After everything settles, Wisp memory with 1 live + 29 ghost tabs is within **15%** of Wisp memory with only that 1 tab open. Record both numbers from the debug overlay.
4. **Budget holds**: with budget 600 MB, open 20 heavy tabs quickly. Total stays under budget within 10 s of the last open, and the live tab is never ghosted.
5. **Revive**: on a long Wikipedia article scrolled halfway, and a page with a search form with text typed in, ghost then revive. Scroll lands within one screen of where it was; the typed text is back; a password field on a login page is **not** restored.
6. Switching to an Unloaded tab shows its snapshot in **under 100 ms**; switching to a Paused tab is instant (no reload).
7. A tab playing YouTube audio is never ghosted or suspended while it plays; a "Keep alive" tab is never ghosted.
8. **Blocking**: the shield count is non-zero on a typical news site; a known ad domain from the bundled list returns 403 in DevTools' network tab; per-site allow works.
9. **Lite mode**: a news article in Lite loads with scripts off (confirm `noscript` content shows) and its renderer uses clearly less memory than in Full; Ctrl+Shift+L flips it.
10. **Session restore**: quit with 30 tabs open; relaunch; all 30 come back, only one is live, memory matches check 3.
11. Kill a renderer from Task Manager: affected tabs become ghosts with the crash note, and Wisp keeps running.
12. **Clean look**: a fresh window shows only tabs, the address field, the page and the agreed buttons (see Design direction). No toolbar row, bookmarks bar, start page content or status bar.
13. **Both tab layouts**: switch top ↔ side with Ctrl+Shift+S and in Settings, with 20 tabs open in mixed states. No tab reloads or changes state, order and selection are kept, and the choice survives a restart. Ctrl+B hides the sidebar and brings it back; it can also be an icon column. Hidden, it slides out when the pointer rests at the left edge and goes back when it leaves. Its width can be dragged. Both layouts stay usable at an 800 px wide window, at 100% and 200% scaling, in light and dark.
14. **State indicator**: put tabs in every state (Live, Live in background, Paused, Unloaded, crashed). Take screenshots of the top layout, the side layout and the folded sidebar, convert them to greyscale, and confirm each state is still told apart by its badge alone. Tooltips name the state; Narrator reads it. A black and a white favicon can be made out in both themes and layouts.
15. **UI cost**: with 50 tabs open, Wisp's own process (not counting WebView2 processes) stays under 30 MB, and the debug overlay shows no WebView2 renderer that isn't serving a page.
16. **Unload after**: set it to 15 s, leave a tab, and it shows Unloaded after about 15 s; set Immediately and a left tab unloads at once; set Never and a left tab stays Paused until the budget or the 2-tab cap unloads it. Changing it re-times Paused tabs without reloading them, and the choice survives a restart.
17. **Movement**: with 40 tabs, each kind of movement has a median of one frame per screen refresh, and Wisp uses no measurable processor time once nothing moves. Rapid and interrupted commands leave nothing over or out of place (`tests/acceptance/motion.py`).
18. **Tabs at the next start**: on, they come back with the same one visible; off, Wisp starts empty and keeps nothing on the disk (`checks.py tabs`).
19. **Update**: a newer release is installed and Restart brings the tabs back; no release, an equal or older one says there's no update; a damaged or foreign download changes nothing (`checks.py update`).
20. **Drag strip and buttons**: the window buttons are at the top right in both layouts, in the side layout only while the pointer is at that corner, and panels fill the window's height (`features.py caps`); the strip over the page shows its line, moves the window and lets clicks through (`features.py strip corners`, `checks.py lite`).
21. **Extensions**: one from a store, from a file; on/off, settings, remove, restart; a changed package is refused (`features.py exts`).
22. **Carrying tabs and several windows**: from both layouts and the hidden sidebar, onto both sides, out of the window, into another one; no page loads again; all windows are saved (`features.py pull drag windows`). **Split screen**, **new tabs**, **passwords**, **staying signed in**: `features.py split tabs passwords signins`.
23. **Never down**: closing tabs while their page is being made (`checks.py hasty`). **Never frozen**: with Edge's browser process stopped, every command still answers at once (`tests/acceptance/frozen.py`).
24. **Real number**: the memory shown equals the private working set Windows reports for the same processes.
25. `cargo test` passes, covering the domain matcher, the tab state machine and the session file round trip. `cargo clippy` has no warnings.

### Results so far

Measured 22 December 2026 with version 0.3.0; the numbers are in `README.md`, the scripts in `tests/acceptance/`.

- **Check 3 is not met as written.** Against a freshly started Wisp with one tab, 1 live + 29 unloaded was +38 % and +65 % in two runs (105 vs 76 and 124 vs 75 MB). Against the same session after closing those 29 tabs it was -9.5 % and -3.1 %, and a restored session of 30 tabs was as big as one tab (76 MB). The rest is caches in Edge's shared processes.
- **Not tested:** a clean Windows account (check 1), Windows 10, Narrator by ear (check 14; the names were read through UI Automation), a real hand on the mouse (check 20: the drag was followed up to handing it to Windows), and a real package from a store (check 21: both stores answered with a CRX3 file, but installing was tested with a self-made one).
- The other checks passed.
- 23 December 2026, after adding several windows and carried tabs: all of them again, with the same open points. Check 3 gave +54 % against a fresh start (117 vs 76 MB) and -8.6 % against the same session; check 10 gave 88 MB (+15.8 %, 8 MB of it in the page's own process). Budget (4) held, also over two windows.

## Sources used for the facts above

- Design reference: https://searchbrowser.app and https://github.com/driceroland/Search (layout and approach only; no code or assets copied)
- Rust crates: https://crates.io/crates/webview2-com (0.39.1, depends on `windows` 0.62) and https://crates.io/crates/windows

- Process model (renderers shared per site across WebViews; `Close` shuts down processes): https://learn.microsoft.com/microsoft-edge/webview2/concepts/process-model
- Performance guidance (one shared environment; suspend; dispose and handler leaks): https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance
- `MemoryUsageTargetLevel` and how it interacts with `TrySuspendAsync`: https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2.memoryusagetargetlevel
- Extensions API and its UI limits (introduced in SDK 1.0.2210.55): https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7
- Request interception: https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/webresourcerequested and request source kinds: https://learn.microsoft.com/fr-fr/microsoft-edge/webview2/reference/winrt/microsoft_web_webview2_core/corewebview2webresourcerequestsourcekinds
- `CapturePreviewAsync` timing: https://learn.microsoft.com/dotnet/api/microsoft.web.webview2.core.corewebview2.capturepreviewasync
- `IsScriptEnabled` (future navigations only; injected scripts still run): https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2settings.isscriptenabled
- Runtime distribution and detection: https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution
- Not documented by Microsoft, so verify while building: the autoplay switch, exactly how much memory a closed controller frees when its site is still open in another tab, and the 200–300 MB figure for heavy tabs.
