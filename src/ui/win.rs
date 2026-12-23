//! Thin, safe wrappers around the Win32 calls Wisp needs. The rest of the app has no `unsafe`.

use crate::app_info;
use crate::storage::settings::ThemeChoice;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::{w, BOOL, PCSTR, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HGLOBAL, HLOCAL, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData, COPYDATASTRUCT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, HeapOptimizeResources, HeapSetInformation, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateMutexW, CreateWaitableTimerExW, GetCurrentThreadId, SetWaitableTimer, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, ShellExecuteW, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Proc = extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Marks a WM_COPYDATA message as Wisp's own.
const COPY_URL: usize = 0x5749_5350;
const COPY_COMMAND: usize = 0x5749_5351;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn init_com(sta: bool) {
    // SAFETY: called first thing on the thread, before any COM use.
    let _ = unsafe { CoInitializeEx(None, if sta { COINIT_APARTMENTTHREADED } else { COINIT_MULTITHREADED }) };
}

fn instance() -> windows::Win32::Foundation::HINSTANCE {
    // SAFETY: a null name asks for this program's own module, which always exists.
    unsafe { GetModuleHandleW(None) }.unwrap_or_default().into()
}

// ---- windows ----

pub fn register_class(name: &str, proc: Proc) {
    let name = wide(name);
    // SAFETY: `name` outlives the call, `proc` has the right signature and lives for ever.
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: instance(),
            hIcon: LoadIconW(Some(instance()), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

pub fn create(class: &str, title: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, r: RECT, parent: Option<HWND>) -> HWND {
    let (class, title) = (wide(class), wide(title));
    let (w, h) = if r.left == CW_USEDEFAULT { (CW_USEDEFAULT, CW_USEDEFAULT) } else { (r.right - r.left, r.bottom - r.top) };
    // SAFETY: strings are null-terminated and outlive the call; the class was registered at startup.
    unsafe { CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr()), style, r.left, r.top, w, h, parent, None, Some(instance()), None) }
        .unwrap_or_default()
}

pub fn def_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes on exactly what Windows sent to our window procedure.
    unsafe { DefWindowProcW(h, m, w, l) }
}

pub fn destroy(h: HWND) {
    // SAFETY: destroying an already destroyed window only returns an error.
    let _ = unsafe { DestroyWindow(h) };
}

pub fn show(h: HWND, cmd: SHOW_WINDOW_CMD) {
    // SAFETY: takes no pointers; a stale handle is ignored.
    let _ = unsafe { ShowWindow(h, cmd) };
}

pub fn set_pos(h: HWND, after: Option<HWND>, r: RECT, flags: SET_WINDOW_POS_FLAGS) {
    // SAFETY: takes no pointers; a stale handle only returns an error.
    let _ = unsafe { SetWindowPos(h, after, r.left, r.top, r.right - r.left, r.bottom - r.top, flags) };
}

/// Cuts a hole into a window that's as big as `r`, for what the window below shows and does there.
/// The windows inside, Edge's too, are cut with it.
pub fn cut(h: HWND, r: RECT, hole: Option<RECT>) {
    thread_local! {
        static CUTS: std::cell::RefCell<Vec<(isize, RECT, RECT)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let whole = RECT { left: 0, top: 0, right: r.right - r.left, bottom: r.bottom - r.top };
    let known = CUTS.with(|c| {
        let mut c = c.borrow_mut();
        let old = c.iter().position(|x| x.0 == h.0 as isize).map(|i| c.swap_remove(i));
        // SAFETY: takes no pointers.
        c.retain(|x| unsafe { IsWindow(Some(HWND(x.0 as _))) }.as_bool());
        hole.into_iter().for_each(|o| c.push((h.0 as isize, whole, o)));
        old.map(|x| (x.1, x.2)) == hole.map(|o| (whole, o))
    });
    if known {
        return;
    }
    // SAFETY: the regions are ours; the window takes over the one it's given, the other is deleted.
    unsafe {
        let shape = hole.map(|o| {
            let (all, part) = (CreateRectRgnIndirect(&whole), CreateRectRgnIndirect(&o));
            CombineRgn(Some(all), Some(all), Some(part), RGN_DIFF);
            let _ = DeleteObject(part.into());
            all
        });
        SetWindowRgn(h, shape, true);
    }
}

pub fn client(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: `r` is a live local the call fills in.
    let _ = unsafe { GetClientRect(h, &mut r) };
    r
}

pub fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: `r` is a live local the call fills in.
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}

/// Restored rectangle and whether the window is maximized.
pub fn placement(h: HWND) -> (RECT, bool) {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: `p` is a live local with its length set.
    let _ = unsafe { GetWindowPlacement(h, &mut p) };
    (p.rcNormalPosition, p.showCmd == SW_SHOWMAXIMIZED.0 as u32)
}

pub fn is_maximized(h: HWND) -> bool {
    // SAFETY: takes no pointers.
    unsafe { IsZoomed(h) }.as_bool()
}
pub fn is_minimized(h: HWND) -> bool {
    // SAFETY: takes no pointers.
    unsafe { IsIconic(h) }.as_bool()
}

pub fn to_screen(h: HWND, x: i32, y: i32) -> POINT {
    let mut p = POINT { x, y };
    // SAFETY: `p` is a live local the call updates.
    let _ = unsafe { ClientToScreen(h, &mut p) };
    p
}
pub fn to_client(h: HWND, x: i32, y: i32) -> POINT {
    let mut p = POINT { x, y };
    // SAFETY: `p` is a live local the call updates.
    let _ = unsafe { ScreenToClient(h, &mut p) };
    p
}
pub fn cursor() -> POINT {
    if let Some((x, y)) = *TEST_CURSOR.lock().unwrap_or_else(|e| e.into_inner()) {
        return POINT { x, y };
    }
    let mut p = POINT::default();
    // SAFETY: `p` is a live local the call fills in.
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}
pub fn set_size_cursor() {
    // SAFETY: loads a system cursor by its constant id.
    unsafe { SetCursor(LoadCursorW(None, IDC_SIZEWE).ok()) };
}

pub fn set_style(h: HWND, style: WINDOW_STYLE) {
    // SAFETY: changes the style bits of our own window.
    unsafe { SetWindowLongPtrW(h, GWL_STYLE, style.0 as isize) };
}
pub fn style(h: HWND) -> WINDOW_STYLE {
    // SAFETY: reads the style bits of our own window.
    WINDOW_STYLE(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32)
}

/// Moves a child to another window. It loses the keyboard on the way, so only when it's needed.
pub fn set_parent(h: HWND, parent: HWND) {
    // SAFETY: both are our own windows on this thread.
    unsafe {
        if GetParent(h).ok() != Some(parent) {
            let _ = SetParent(h, Some(parent));
        }
    }
}

/// Lets the mouse through to what's underneath, for a layered window that's fading out.
pub fn click_through(h: HWND, on: bool) {
    // SAFETY: changes the extended style bits of our own window.
    unsafe {
        let s = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let bit = WS_EX_TRANSPARENT.0 as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, if on { s | bit } else { s & !bit });
    }
}

/// Shows part of a bitmap as the whole content of a layered window, with its own transparency.
/// Place, size and content change in one step, so nothing can flicker in between.
pub fn present(h: HWND, dib: &Dib, at: POINT, size: (i32, i32), from: (i32, i32), alpha: u8) {
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let (size, from) = (SIZE { cx: size.0, cy: size.1 }, POINT { x: from.0, y: from.1 });
    // SAFETY: every pointer refers to a local; the bitmap's context is valid.
    let _ = unsafe { UpdateLayeredWindow(h, None, Some(&at), Some(&size), Some(dib.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA) };
}

/// Paints what's invalid now instead of when the message queue is empty. Only this window:
/// UpdateWindow also waits until every window inside has painted, the page's among them. That one
/// belongs to Edge's process, so a busy Edge would freeze Wisp halfway through a movement.
pub fn update(h: HWND) {
    // SAFETY: takes no pointers.
    let _ = unsafe { RedrawWindow(Some(h), None, None, RDW_UPDATENOW | RDW_NOCHILDREN) };
}

/// Whether the windows Edge's process put into `h` answer within `ms`. Moving the keyboard focus or
/// closing a page waits for that process, however long it takes, so ask first.
pub fn responds(h: HWND, ms: u32) -> bool {
    struct Ask {
        ms: u32,
        ok: bool,
    }
    extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the `Ask` below, alive for the whole enumeration; the answer goes nowhere.
        unsafe {
            let a = &mut *(l.0 as *mut Ask);
            if GetWindowThreadProcessId(h, None) != GetCurrentThreadId() {
                a.ok = SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK | SMTO_ABORTIFHUNG, a.ms, None).0 != 0;
                return false.into();
            }
        }
        true.into()
    }
    let mut a = Ask { ms, ok: true };
    // SAFETY: `a` outlives the synchronous enumeration.
    let _ = unsafe { EnumChildWindows(Some(h), Some(each), LPARAM(&raw mut a as isize)) };
    a.ok
}

/// Windows' "Animation effects" setting.
pub fn animations_on() -> bool {
    let mut on = BOOL(1);
    // SAFETY: this query writes one BOOL.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()) };
    on.as_bool()
}

pub fn set_alpha(h: HWND, alpha: u8) {
    // SAFETY: takes no pointers; `h` was made with WS_EX_LAYERED.
    let _ = unsafe { SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA) };
}

pub fn invalidate(h: HWND, r: Option<RECT>) {
    // SAFETY: the optional rectangle outlives the call.
    let _ = unsafe { InvalidateRect(Some(h), r.as_ref().map(|r| r as *const _), false) };
}

pub fn focus(h: HWND) {
    // SAFETY: takes no pointers.
    let _ = unsafe { SetFocus(Some(h)) };
}
pub fn set_foreground(h: HWND) {
    // SAFETY: takes no pointers.
    let _ = unsafe { SetForegroundWindow(h) };
}
pub fn capture_mouse(h: Option<HWND>) {
    // SAFETY: takes no pointers.
    unsafe {
        match h {
            Some(h) => {
                SetCapture(h);
            }
            None => {
                let _ = ReleaseCapture();
            }
        }
    }
}

pub fn track_leave(h: HWND, non_client: bool) {
    if test_cursor() {
        // The real pointer is somewhere else; Windows would report it gone at once.
        return;
    }
    let flags = if non_client { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE };
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: h, dwHoverTime: 0 };
    // SAFETY: `t` is a live local with its size set.
    let _ = unsafe { TrackMouseEvent(&mut t) };
}

/// A pointer position forced by a test, in screen pixels, so checks leave the real pointer alone.
pub static TEST_CURSOR: std::sync::Mutex<Option<(i32, i32)>> = std::sync::Mutex::new(None);
pub fn test_cursor() -> bool {
    TEST_CURSOR.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}
/// Whether the pointer is over one of our windows rather than another program's on top.
pub fn pointer_is_ours(main: HWND) -> bool {
    // SAFETY: takes no pointers.
    test_cursor() || unsafe { GetAncestor(WindowFromPoint(cursor()), GA_ROOTOWNER) == main }
}
/// The main window that `h` is, belongs to or sits in.
pub fn root(h: HWND) -> HWND {
    // SAFETY: takes no pointers.
    unsafe { GetAncestor(h, GA_ROOTOWNER) }
}
pub fn root_at(p: POINT) -> HWND {
    // SAFETY: takes no pointers.
    root(unsafe { WindowFromPoint(p) })
}
/// Whether the active window is ours or one of the windows we own.
pub fn is_active(main: HWND) -> bool {
    // SAFETY: takes no pointers.
    unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) == main }
}

/// Scale and theme forced by a test, so checks needn't change the user's Windows settings. 0 is unset.
pub static TEST_DPI: AtomicU32 = AtomicU32::new(0);
pub static TEST_THEME: AtomicU32 = AtomicU32::new(0);

pub fn dpi(h: HWND) -> u32 {
    let forced = TEST_DPI.load(Relaxed);
    if forced > 0 {
        return forced;
    }
    // SAFETY: takes no pointers; returns 0 for a bad handle.
    unsafe { GetDpiForWindow(h) }.max(96)
}

pub fn set_timer(h: HWND, id: usize, ms: u32) {
    // SAFETY: no callback is passed, so the timer only posts messages.
    unsafe { SetTimer(Some(h), id, ms, None) };
}
pub fn kill_timer(h: HWND, id: usize) {
    // SAFETY: takes no pointers.
    let _ = unsafe { KillTimer(Some(h), id) };
}

pub fn post(h: HWND, msg: u32, w: usize, l: isize) {
    // SAFETY: only Wisp's own message numbers and plain values are posted.
    let _ = unsafe { PostMessageW(Some(h), msg, WPARAM(w), LPARAM(l)) };
}
pub fn send(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: callers pass values or pointers that stay valid during this synchronous call.
    unsafe { SendMessageW(h, msg, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}
pub fn quit() {
    // SAFETY: takes no pointers.
    unsafe { PostQuitMessage(0) };
}

// ---- the frame clock ----

static CLOCK_ON: AtomicBool = AtomicBool::new(false);
/// A frame message is waiting; no second one until it's handled, or input would starve.
static FRAME_WAITS: AtomicBool = AtomicBool::new(false);
static CLOCK_FOR: AtomicIsize = AtomicIsize::new(0);

/// Sends `msg` to a window once per screen refresh until `clock_stop`. The thread behind it only
/// exists while something moves.
pub fn clock_start(h: HWND, msg: u32) {
    CLOCK_FOR.store(h.0 as isize, Relaxed);
    if CLOCK_ON.swap(true, Relaxed) {
        return;
    }
    static THREAD: AtomicBool = AtomicBool::new(false);
    if THREAD.swap(true, Relaxed) {
        // It's still on its way out and will see that it's needed again.
        return;
    }
    std::thread::spawn(move || {
        // SAFETY: a private timer without a name; null flags would only make it coarser.
        let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.ok();
        let mut idle = 0;
        // Stays a moment for the next movement rather than starting anew each time.
        while idle < 60 {
            wait_refresh(timer);
            if CLOCK_ON.load(Relaxed) {
                idle = 0;
                if !FRAME_WAITS.swap(true, Relaxed) {
                    post(HWND(CLOCK_FOR.load(Relaxed) as _), msg, 0, 0);
                }
            } else {
                idle += 1;
            }
        }
        if let Some(t) = timer {
            // SAFETY: we own the timer and don't use it again.
            let _ = unsafe { CloseHandle(t) };
        }
        THREAD.store(false, Relaxed);
        // Asked for again in the last instant.
        if CLOCK_ON.swap(false, Relaxed) {
            clock_start(HWND(CLOCK_FOR.load(Relaxed) as _), msg);
        }
    });
}
/// Sleeps until just after the screen's next refresh. Goes by the compositor's own timetable, but
/// not by DwmFlush: that only returns a few times a second while the window is covered.
fn wait_refresh(timer: Option<HANDLE>) {
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let (mut now, mut freq) = (0i64, 0i64);
    // SAFETY: all three fill in live locals.
    unsafe {
        let _ = DwmGetCompositionTimingInfo(HWND::default(), &mut t);
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    let freq = freq.max(1);
    let period = match t.qpcRefreshPeriod as i64 {
        0 => freq / 60,
        p => p.clamp(freq / 240, freq / 30),
    };
    let late = freq / 2000;
    let wait = period - (now - t.qpcVBlank as i64).rem_euclid(period) + late;
    let due = -(wait * 10_000_000 / freq).max(1);
    // SAFETY: the timer is ours and `due` outlives the call; the wait has a limit.
    let ok = timer.is_some_and(|h| unsafe { SetWaitableTimer(h, &due, 0, None, None, false).is_ok() && WaitForSingleObject(h, 100) == WAIT_OBJECT_0 });
    if !ok {
        std::thread::sleep(Duration::from_millis(7));
    }
}
/// Another window gets the frames from now on; one that waits may have gone with the old one.
pub fn clock_to(h: HWND) {
    if CLOCK_FOR.swap(h.0 as isize, Relaxed) != h.0 as isize {
        FRAME_WAITS.store(false, Relaxed);
    }
}
pub fn clock_stop() {
    CLOCK_ON.store(false, Relaxed);
}
pub fn frame_done() {
    FRAME_WAITS.store(false, Relaxed);
}

/// Runs the message loop. `pre` sees each message first and returns true to swallow it.
pub fn run_loop(mut pre: impl FnMut(&MSG) -> bool) {
    let mut m = MSG::default();
    // SAFETY: `m` is a live local; messages are passed on unchanged.
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if !pre(&m) {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

// ---- the custom frame ----

/// Removes the caption but keeps the invisible resize borders at the sides and bottom.
pub fn nc_calc_size(h: HWND, w: WPARAM, l: LPARAM, fullscreen: bool) -> LRESULT {
    if w.0 == 0 {
        return def_proc(h, WM_NCCALCSIZE, w, l);
    }
    if fullscreen {
        return LRESULT(0);
    }
    // SAFETY: with wParam TRUE, Windows passes a valid NCCALCSIZE_PARAMS in lParam.
    unsafe {
        let p = l.0 as *mut NCCALCSIZE_PARAMS;
        let top = (*p).rgrc[0].top;
        DefWindowProcW(h, WM_NCCALCSIZE, w, l);
        // A maximized window hangs over the screen edge by the width of its frame.
        (*p).rgrc[0].top = top + if is_maximized(h) { frame_size(h) } else { 0 };
    }
    LRESULT(0)
}

fn frame_size(h: HWND) -> i32 {
    // SAFETY: takes no pointers.
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi(h)) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi(h)) }
}

pub fn windows_build() -> u32 {
    static B: OnceLock<u32> = OnceLock::new();
    *B.get_or_init(|| {
        reg_read(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", "CurrentBuildNumber")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    })
}

fn dwm_set(h: HWND, attr: DWMWINDOWATTRIBUTE, v: i32) -> bool {
    // SAFETY: `v` is a live 4-byte value, which is what these attributes take.
    unsafe { DwmSetWindowAttribute(h, attr, (&raw const v).cast::<c_void>(), 4) }.is_ok()
}

/// Dark or light frame, and Mica on Windows 11 22H2 and later. Returns whether Mica is on.
pub fn style_frame(h: HWND, dark: bool) -> bool {
    dwm_set(h, DWMWA_USE_IMMERSIVE_DARK_MODE, dark.into());
    let mica = windows_build() >= 22621 && dwm_set(h, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW.0);
    let m = if mica { -1 } else { 0 };
    let m = MARGINS { cxLeftWidth: m, cxRightWidth: m, cyTopHeight: if mica { -1 } else { 1 }, cyBottomHeight: m };
    // SAFETY: `m` is a live local.
    let _ = unsafe { DwmExtendFrameIntoClientArea(h, &m) };
    mica
}

/// The monitor under a window: whole area and work area.
pub fn monitor(h: HWND) -> (RECT, RECT) {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `m` is a live local with its size set.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
    }
    (m.rcMonitor, m.rcWork)
}

/// Moved so that all of it is on the screen it's mostly on, and no bigger than that.
pub fn on_screen(r: RECT) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `r` outlives the call and `m` is a live local with its size set.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut m);
    }
    let a = m.rcWork;
    let (w, h) = ((r.right - r.left).min(a.right - a.left), (r.bottom - r.top).min(a.bottom - a.top));
    let (x, y) = (r.left.clamp(a.left, a.right - w), r.top.clamp(a.top, a.bottom - h));
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn on_a_monitor(r: &RECT) -> bool {
    // SAFETY: `r` outlives the call.
    !unsafe { MonitorFromRect(r, MONITOR_DEFAULTTONULL) }.is_invalid()
}

// ---- keyboard ----

/// Whether the main mouse button is held right now, whichever window it was pressed in.
pub fn mouse_down() -> bool {
    // SAFETY: take no pointers.
    unsafe { GetAsyncKeyState(if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON }.0.into()) < 0 }
}
pub fn key_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: takes no pointers.
    unsafe { GetKeyState(vk.0.into()) < 0 }
}
/// Whether a link was opened with Ctrl or the middle button, i.e. meant for the background.
pub fn background_click() -> bool {
    // SAFETY: takes no pointers.
    unsafe { GetAsyncKeyState(VK_CONTROL.0.into()) < 0 || GetAsyncKeyState(VK_MBUTTON.0.into()) != 0 }
}

// ---- the EDIT control ----

/// A borderless EDIT. It's a layered child, so GDI's missing alpha can't let Mica shine through.
pub fn create_edit(parent: HWND) -> HWND {
    let h = create(
        "EDIT",
        "",
        WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        WS_EX_LAYERED,
        RECT::default(),
        Some(parent),
    );
    set_alpha(h, 255);
    let hint = wide("Search or type an address");
    // Also while it has the focus.
    send(h, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
    h
}

pub fn text(h: HWND) -> String {
    // SAFETY: the buffer is one longer than the reported length, which covers the terminator.
    unsafe {
        let mut b = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, &mut b);
        String::from_utf16_lossy(&b[..n as usize])
    }
}
pub fn set_text(h: HWND, s: &str) {
    let s = wide(s);
    // SAFETY: `s` is null-terminated and outlives the call.
    let _ = unsafe { SetWindowTextW(h, PCWSTR(s.as_ptr())) };
}
pub fn select(h: HWND, from: i32, to: i32) {
    send(h, EM_SETSEL, from as usize, to as isize);
}
/// Start of the selection in an EDIT, in UTF-16 units.
pub fn selection(h: HWND) -> (u32, u32) {
    let (mut a, mut b) = (0u32, 0u32);
    send(h, EM_GETSEL, &raw mut a as usize, &raw mut b as isize);
    (a, b)
}

pub fn make_font(family: &str, px: i32) -> HFONT {
    let mut f = LOGFONTW { lfHeight: -px, lfWeight: 400, lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
    for (d, s) in f.lfFaceName.iter_mut().zip(family.encode_utf16().take(31)) {
        *d = s;
    }
    // SAFETY: `f` is a live local.
    unsafe { CreateFontIndirectW(&f) }
}
pub fn set_font(h: HWND, f: HFONT) {
    send(h, WM_SETFONT, f.0 as usize, 1);
}
pub fn delete_object(o: HGDIOBJ) {
    // SAFETY: callers pass objects they own and have stopped using.
    let _ = unsafe { DeleteObject(o) };
}
pub fn solid_brush(rgb: u32) -> HBRUSH {
    // SAFETY: takes no pointers.
    unsafe { CreateSolidBrush(colorref(rgb)) }
}
fn colorref(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16) & 0xff)
}
/// Answers WM_CTLCOLOREDIT.
pub fn edit_colors(dc: WPARAM, text: u32, back: u32, brush: HBRUSH) -> LRESULT {
    // SAFETY: Windows passes the EDIT's device context in wParam of WM_CTLCOLOREDIT.
    unsafe {
        let dc = HDC(dc.0 as _);
        SetTextColor(dc, colorref(text));
        SetBkColor(dc, colorref(back));
    }
    LRESULT(brush.0 as isize)
}
pub fn fill(dc: WPARAM, r: RECT, rgb: u32) {
    let b = solid_brush(rgb);
    // SAFETY: Windows passes a device context in wParam of WM_ERASEBKGND; `b` is ours.
    unsafe {
        FillRect(HDC(dc.0 as _), &r, b);
    }
    delete_object(b.into());
}

// ---- menus ----

pub struct MenuItem {
    pub id: usize,
    pub text: String,
    pub checked: bool,
    pub enabled: bool,
}

/// Shows a native menu and returns the chosen id, or 0. Runs its own message loop, so never call
/// it while the app is borrowed. An item with an empty text is a separator.
pub fn menu(owner: HWND, at: POINT, items: &[MenuItem]) -> usize {
    // SAFETY: the menu is created, used and destroyed here; strings outlive the append calls.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return 0 };
        for i in items {
            if i.text.is_empty() {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
                continue;
            }
            let t = wide(&i.text);
            let mut f = MF_STRING;
            if i.checked {
                f |= MF_CHECKED;
            }
            if !i.enabled {
                f |= MF_GRAYED;
            }
            let _ = AppendMenuW(m, f, i.id, PCWSTR(t.as_ptr()));
        }
        let _ = SetForegroundWindow(owner);
        let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, owner, None);
        let _ = DestroyMenu(m);
        r.0 as usize
    }
}

/// Lets native menus follow the dark theme. The function has no name in uxtheme.dll, only the
/// ordinal 135, so failure is expected on some builds and simply leaves menus light.
pub fn menu_theme(choice: ThemeChoice) {
    let mode = match choice {
        ThemeChoice::System => 1,
        ThemeChoice::Dark => 2,
        ThemeChoice::Light => 3,
    };
    // SAFETY: ordinal 135 has been SetPreferredAppMode(int) -> int since Windows 10 1903, and 136
    // FlushMenuThemes(), without which open programs keep the old look.
    unsafe {
        if windows_build() >= 18362 {
            if let Ok(lib) = LoadLibraryW(w!("uxtheme.dll")) {
                if let Some(f) = GetProcAddress(lib, PCSTR(135 as _)) {
                    let f: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                    f(mode);
                }
                if let Some(f) = GetProcAddress(lib, PCSTR(136 as _)) {
                    let f: extern "system" fn() = std::mem::transmute(f);
                    f();
                }
            }
        }
    }
}

// ---- system settings ----

pub fn reg_read(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (k, n) = (wide(key), wide(name));
    let mut buf = [0u16; 512];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: strings are null-terminated; `len` is the size of `buf` in bytes.
    let r = unsafe {
        RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

fn reg_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut len) = (0u32, 4u32);
    // SAFETY: `v` is 4 bytes, as `len` says.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut len)) };
    r.is_ok().then_some(v)
}

/// Writes a string under HKEY_CURRENT_USER.
pub fn reg_write(key: &str, name: &str, value: &str) -> bool {
    let (k, n, v) = (wide(key), wide(name), wide(value));
    // SAFETY: strings are null-terminated; the byte count includes the terminator.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32)
    }
    .is_ok()
}

pub fn system_is_dark() -> bool {
    match TEST_THEME.load(Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme")) == Some(0)
}
/// The system accent colour as 0xRRGGBB.
pub fn accent() -> u32 {
    let abgr = reg_dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor")).unwrap_or(0xffd4_7800);
    (abgr & 0xff) << 16 | (abgr & 0xff00) | (abgr >> 16) & 0xff
}

/// Opens a file, folder, URL or settings page with its default program.
/// Locks data to this Windows account (`on`), or opens it again. Windows keeps the key.
pub fn protect(data: &[u8], on: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `from` is only read; Windows allocates `to`, which is copied and freed here.
    unsafe {
        if on {
            CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(out)
    }
}

/// The text on the clipboard.
pub fn clipboard(owner: HWND) -> Option<String> {
    // SAFETY: the clipboard is ours between open and close; its text ends with a null.
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0.into()).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g).cast::<u16>();
            let s = (!p.is_null()).then(|| PCWSTR(p).to_string().ok()).flatten();
            let _ = GlobalUnlock(g);
            s
        });
        let _ = CloseClipboard();
        text
    }
}
/// Puts a secret on the clipboard, kept out of Windows' clipboard history and cloud. Returns a
/// number that says whether it's still there later. An empty one clears the clipboard.
pub fn copy_secret(owner: HWND, s: &str) -> u32 {
    // SAFETY: the clipboard is ours between open and close, and takes over the memory it's given.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return 0;
        }
        let _ = EmptyClipboard();
        let put = |format: u32, data: &[u16]| {
            let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) else { return };
            let p = GlobalLock(g).cast::<u16>();
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                let _ = GlobalUnlock(g);
                let _ = SetClipboardData(format, Some(HANDLE(g.0)));
            }
        };
        if !s.is_empty() {
            put(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &[0, 0]);
            put(CF_UNICODETEXT.0.into(), &wide(s));
        }
        let _ = CloseClipboard();
        GetClipboardSequenceNumber()
    }
}
pub fn clipboard_number() -> u32 {
    // SAFETY: takes no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// Lets the user choose an extension package.
pub fn pick_package(owner: HWND) -> Option<String> {
    let kinds = [COMDLG_FILTERSPEC { pszName: w!("Extensions"), pszSpec: w!("*.crx;*.zip") }];
    // SAFETY: a system dialog used on its own thread; the path it returns is copied and freed.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&kinds).ok()?;
        d.SetTitle(w!("Add an extension")).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

pub fn shell_open(target: &str) {
    let t = wide(target);
    // SAFETY: strings are null-terminated and outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), None, None, SW_SHOWNORMAL) };
}
/// Shows a file in Explorer.
pub fn reveal(path: &str) {
    let args = wide(&format!("/select,\"{path}\""));
    // SAFETY: strings are null-terminated and outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR(args.as_ptr()), None, SW_SHOWNORMAL) };
}

/// The one dialog Wisp has. Returns true if the user picked `button`.
pub fn dialog(title: &str, heading: &str, body: &str, button: &str) -> bool {
    let (t, h, b, x) = (wide(title), wide(heading), wide(body), wide(button));
    let buttons = [TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: PCWSTR(x.as_ptr()) }];
    let c = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: instance(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        dwCommonButtons: TDCBF_CLOSE_BUTTON,
        pszWindowTitle: PCWSTR(t.as_ptr()),
        pszMainInstruction: PCWSTR(h.as_ptr()),
        pszContent: PCWSTR(b.as_ptr()),
        cButtons: 1,
        pButtons: buttons.as_ptr(),
        ..Default::default()
    };
    let mut chosen = 0;
    // SAFETY: every pointer in `c` refers to a local that outlives the call.
    let r = unsafe { TaskDialogIndirect(&c, Some(&mut chosen), None, None) };
    r.is_ok() && chosen == 100
}

// ---- one instance ----

/// Holds the "Wisp is running" mutex. `None` means another Wisp already has it.
pub struct Single(HANDLE);

impl Single {
    pub fn acquire(name: &str) -> Option<Single> {
        let n = wide(name);
        // SAFETY: `n` is null-terminated; the handle is closed in Drop or right here.
        unsafe {
            let h = CreateMutexW(None, true, PCWSTR(n.as_ptr())).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Single(h))
        }
    }
}
impl Drop for Single {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn find_window(class: &str) -> Option<HWND> {
    let c = wide(class);
    // SAFETY: `c` is null-terminated; a null title matches any window of the class.
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), None) }.ok()
}

/// Hands a URL to the running Wisp and lets it come to the front.
pub fn send_url(h: HWND, url: &str) {
    let mut s = url.as_bytes().to_vec();
    let c = COPYDATASTRUCT { dwData: COPY_URL, cbData: s.len() as u32, lpData: s.as_mut_ptr().cast() };
    // SAFETY: WM_COPYDATA is synchronous, so `s` and `c` outlive it.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
    }
    send(h, WM_COPYDATA, 0, &raw const c as isize);
}

pub enum Copied {
    Url(String),
    Command(String),
}

/// Reads a WM_COPYDATA message sent by another Wisp or by a test script.
pub fn read_copydata(l: LPARAM) -> Option<Copied> {
    // SAFETY: Windows marshals the structure and its buffer for the duration of the message.
    let (kind, text) = unsafe {
        let c = &*(l.0 as *const COPYDATASTRUCT);
        if c.lpData.is_null() || c.cbData > 1 << 20 {
            return None;
        }
        (c.dwData, String::from_utf8_lossy(std::slice::from_raw_parts(c.lpData.cast::<u8>(), c.cbData as usize)).into_owned())
    };
    match kind {
        COPY_URL => Some(Copied::Url(text)),
        COPY_COMMAND if app_info::options().automation => Some(Copied::Command(text)),
        _ => None,
    }
}

/// Whether any DevTools window of the given browser process is open.
pub fn devtools_open(browser_pid: u32) -> bool {
    struct Find {
        pid: u32,
        found: bool,
    }
    extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the `Find` below, alive for the whole enumeration.
        unsafe {
            let f = &mut *(l.0 as *mut Find);
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == f.pid && IsWindowVisible(h).as_bool() && text(h).starts_with("DevTools") {
                f.found = true;
            }
            (!f.found).into()
        }
    }
    let mut f = Find { pid: browser_pid, found: false };
    // SAFETY: `f` outlives the synchronous enumeration.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut f as isize)) };
    f.found
}

/// The suggested rectangle of WM_DPICHANGED.
pub fn suggested_rect(l: LPARAM) -> RECT {
    // SAFETY: Windows passes a valid RECT in lParam of WM_DPICHANGED.
    unsafe { *(l.0 as *const RECT) }
}

/// Keeps the window at least this big (WM_GETMINMAXINFO).
pub fn set_min_size(l: LPARAM, w: i32, h: i32) {
    // SAFETY: Windows passes a valid MINMAXINFO in lParam of WM_GETMINMAXINFO.
    unsafe {
        (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: w, y: h };
    }
}

/// Hands memory the heaps keep for later back to Windows.
pub fn trim_heaps() {
    // Version 1, no flags: HEAP_OPTIMIZE_RESOURCES_INFORMATION.
    let info = [1u32, 0];
    // SAFETY: `info` outlives the call; no heap means every heap of the process.
    let _ = unsafe { HeapSetInformation(None, HeapOptimizeResources, Some(info.as_ptr().cast()), size_of_val(&info)) };
}

// ---- off-screen bitmaps ----

/// A 32-bit top-down bitmap with its own device context.
pub struct Dib {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub size: SIZE,
}

impl Dib {
    pub fn new(w: i32, h: i32) -> Option<Dib> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: `bi` and `bits` are live locals; the objects are released in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Dib { dc, bmp, old, bits: bits.cast(), size: SIZE { cx: w, cy: h } })
        }
    }

    pub fn pixels(&mut self) -> &mut [u8] {
        // SAFETY: the section is w*h*4 bytes and lives as long as `self`; GDI is flushed first.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.size.cx * self.size.cy * 4) as usize)
        }
    }

    /// Copies the picture, from `(sx, sy)` on, into the rectangle `to`.
    pub fn blit_to(&self, dc: HDC, to: RECT, (sx, sy): (i32, i32)) {
        // SAFETY: both device contexts are valid; BitBlt clips to them.
        let _ = unsafe { BitBlt(dc, to.left, to.top, to.right - to.left, to.bottom - to.top, Some(self.dc), sx, sy, SRCCOPY) };
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: we own all three, and the bitmap is deselected before it's deleted.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Fills a window with a picture (or a colour where there's none), leaving out `hole`.
pub fn blit_around(dc: HDC, img: Option<&Dib>, area: RECT, hole: RECT, back: u32) {
    // SAFETY: `dc` is a live device context and its clip region is put back at the end.
    unsafe {
        SaveDC(dc);
        ExcludeClipRect(dc, hole.left, hole.top, hole.right, hole.bottom);
        if let Some(i) = img {
            i.blit_to(dc, RECT { left: 0, top: 0, right: i.size.cx, bottom: i.size.cy }, (0, 0));
            ExcludeClipRect(dc, 0, 0, i.size.cx, i.size.cy);
        }
        fill(WPARAM(dc.0 as usize), area, back);
        let _ = RestoreDC(dc, -1);
    }
}

/// Runs `f` between BeginPaint and EndPaint.
pub fn paint(h: HWND, f: impl FnOnce(HDC)) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: `ps` is a live local and the pair is always completed.
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        f(dc);
        let _ = EndPaint(h, &ps);
    }
}

/// Deletes the selected text of an EDIT, with undo.
pub fn replace_selection(h: HWND) {
    let empty = [0u16];
    send(h, EM_REPLACESEL, 1, empty.as_ptr() as isize);
}
