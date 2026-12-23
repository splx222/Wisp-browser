//! The windows: message handling, the event queue, and the rule that keeps re-entrancy safe.
//!
//! Every window is an `App`, and all of them sit in one `RefCell`. `HERE` says which one is meant;
//! a message, a queued job and an event each bring theirs along. Two things keep a borrow from ever overlapping a WebView2 call:
//! handlers don't touch the app but post an `Event`, and the app doesn't call out but hands a
//! closure to `later`, which runs once the borrow is gone.
#![forbid(unsafe_code)]

pub mod app;
mod automation;
mod extras;
pub mod many;
pub mod input;
pub mod keys;
mod pointer;
mod split;
mod views;

use crate::storage::session::{Place, Session};
use crate::storage::settings::Settings;
use crate::ui::gfx::Gfx;
use crate::ui::win::{self, Copied};
use crate::update::{self, Update};
use crate::web::{Env, ProcessInfo, View, WebEvent};
use app::App;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const POPUP: &str = "WispPopup";
pub const HOST: &str = "WispHost";
pub const STAGE: &str = "WispStage";

/// "Look into the event queue."
const WM_EVENT: u32 = WM_APP + 1;
/// "The screen is ready for the next frame."
pub const WM_FRAME: u32 = WM_APP + 2;

pub enum Event {
    Env(Option<Env>),
    View(u64, u32, Option<View>),
    Web(u64, u32, WebEvent),
    /// A snapshot was taken.
    Picture(u64, u32, Option<Vec<u8>>),
    /// Scroll and text were read (JSON).
    State(u64, u32, Option<String>),
    Suspended(u64, u32, bool),
    /// The restore script ran and reached this scroll position.
    Restored(u64, u32, f64),
    Thumb(u64, Vec<u8>),
    Update(Update),
    /// Processes, and each tab's main frame if they were asked for.
    Sample(Vec<ProcessInfo>, Option<Vec<(u64, u32)>>),
    Extension(String, Result<String, String>),
    /// A new one was fetched and unpacked into this folder.
    ExtensionAdded(Result<String, &'static str>),
    /// The cookies are put aside.
    SignedOff,
    /// A menu closed: the tab it was for (0 for the window) and the chosen item.
    Menu(u64, usize),
    Script(String),
}

impl Event {
    /// The tab it's about, which may have moved to another window meanwhile.
    fn tab(&self) -> Option<u64> {
        match self {
            Event::View(id, ..) | Event::Web(id, ..) | Event::Picture(id, ..) | Event::State(id, ..) | Event::Suspended(id, ..) => Some(*id),
            Event::Restored(id, ..) | Event::Thumb(id, _) => Some(*id),
            Event::Menu(id, _) if *id != 0 => Some(*id),
            _ => None,
        }
    }
}

/// What to do, for which window, and where it was asked for, so that a test run can name what took
/// long.
type Job = (Box<dyn FnOnce()>, HWND, &'static std::panic::Location<'static>);

/// All windows. What they share is with the one that worked last.
struct Windows {
    list: Vec<App>,
    holder: usize,
}
impl Windows {
    fn enter(&mut self, main: HWND) -> Option<&mut App> {
        let i = self.list.iter().position(|a| a.main == main)?;
        if i != self.holder {
            if let Ok([from, to]) = self.list.get_disjoint_mut([self.holder, i]) {
                from.hand_over(to);
            }
            self.holder = i;
        }
        self.list.get_mut(i)
    }
}

thread_local! {
    static APPS: RefCell<Windows> = const { RefCell::new(Windows { list: Vec::new(), holder: 0 }) };
    /// The window used last. It also does what's only needed once, like the clock.
    static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The window all this is about right now.
    static HERE: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// Windows that aren't closing.
    static COUNT: Cell<usize> = const { Cell::new(0) };
    static CLASS: RefCell<String> = const { RefCell::new(String::new()) };
    static EVENTS: RefCell<VecDeque<(HWND, Event)>> = const { RefCell::new(VecDeque::new()) };
    static JOBS: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
    /// Jobs of `when_ready` that Edge didn't answer for yet, and since when.
    static WAITING: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
    static WAITS_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the app, then the jobs it left behind. Returns `None` if the app is already
/// borrowed further up the stack, which only happens for messages Windows sends in between.
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    with_window(HERE.get(), f)
}
/// The same with a certain window.
pub fn with_window<R>(main: HWND, f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let was = HERE.replace(main);
    let r = APPS.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.enter(main).map(f)));
    HERE.set(was);
    if r.is_some() {
        run_jobs();
    }
    r
}
/// Something with every window, one after the other. Returns false if one is at work further up.
pub fn each(f: impl FnMut(&mut App)) -> bool {
    each_but(HWND::default(), f, || ())
}
pub fn others(not: HWND, f: impl FnMut(&mut App)) {
    each_but(not, f, || ());
}
/// `then` runs before the jobs they left behind.
fn each_but(not: HWND, mut f: impl FnMut(&mut App), then: impl FnOnce()) -> bool {
    let was = HERE.get();
    let ok = APPS.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return false };
        let list: Vec<HWND> = a.list.iter().map(|a| a.main).filter(|h| *h != not).collect();
        for h in list {
            HERE.set(h);
            a.enter(h).into_iter().for_each(&mut f);
        }
        then();
        true
    });
    HERE.set(was);
    if ok {
        run_jobs();
    }
    ok
}
/// Runs `f` for the window that `h` is or belongs to.
pub fn at_window<R>(h: HWND, f: impl FnOnce() -> R) -> R {
    let was = HERE.replace(win::root(h));
    let r = f();
    HERE.set(was);
    r
}
pub fn main_window() -> HWND {
    MAIN.get()
}
pub fn count() -> usize {
    COUNT.get()
}
fn one_less() {
    COUNT.set(COUNT.get().saturating_sub(1));
}
/// The window a tab is in, or `here` as long as it's open, or any. `None` while one is at work.
pub fn seat(here: HWND, tab: Option<u64>) -> Option<HWND> {
    APPS.with(|a| {
        let a = a.try_borrow().ok()?;
        let of = tab.and_then(|t| a.list.iter().find(|w| w.tabs.get(t).is_some()));
        Some(of.or_else(|| a.list.iter().find(|w| w.main == here)).map_or(MAIN.get(), |w| w.main))
    })
}

/// Shows a menu. It has a message loop of its own, so jobs must go on running meanwhile.
pub fn menu_open(main: HWND, at: windows::Win32::Foundation::POINT, list: &[win::MenuItem]) -> usize {
    RUNNING.set(false);
    let chosen = win::menu(main, at, list);
    RUNNING.set(true);
    chosen
}

/// Lets the pointer move or resize the window, as if its title bar was pressed. Windows does that in
/// a message loop of its own too.
pub fn drag_window(main: HWND, how: u32) {
    let p = win::cursor();
    RUNNING.set(false);
    win::capture_mouse(None);
    win::send(main, WM_NCLBUTTONDOWN, how as usize, ((p.y as isize & 0xffff) << 16) | (p.x as isize & 0xffff));
    RUNNING.set(true);
}
/// The dialog for choosing an extension's file.
pub fn pick_package(main: HWND) -> Option<String> {
    RUNNING.set(false);
    let p = win::pick_package(main);
    RUNNING.set(true);
    p
}

/// Queues something that may call into WebView2 or make Windows send messages.
#[track_caller]
pub fn later(f: impl FnOnce() + 'static) {
    let from = std::panic::Location::caller();
    JOBS.with(|j| j.borrow_mut().push_back((Box::new(f), HERE.get(), from)));
}

/// Queues something that has to wait for Edge's process, which draws the pages. While that one is
/// too busy to answer, the job waits its turn and Wisp carries on.
#[track_caller]
pub fn when_ready(f: impl FnOnce() + 'static) {
    let from = std::panic::Location::caller();
    later(move || {
        if WAITING.with(|w| w.borrow().is_empty()) && win::responds(MAIN.get(), 40) {
            return f();
        }
        WAITING.with(|w| w.borrow_mut().push_back((Box::new(f), HERE.get(), from)));
        if WAITS_SINCE.get().is_none() {
            WAITS_SINCE.set(Some(Instant::now()));
        }
        win::set_timer(MAIN.get(), app::T_READY, 50);
    });
}
/// Another go for the jobs of `when_ready` that had to wait. Returns for how long they have.
fn try_again() -> Duration {
    later(|| {
        if win::responds(MAIN.get(), 8) {
            WAITS_SINCE.set(None);
            let list = WAITING.take();
            JOBS.with(|j| j.borrow_mut().extend(list));
        } else {
            win::set_timer(MAIN.get(), app::T_READY, 50);
        }
    });
    WAITS_SINCE.get().map_or(Duration::ZERO, |t| t.elapsed())
}

/// Runs jobs in order. A job that leads back here leaves its jobs to the outer loop.
fn run_jobs() {
    if RUNNING.replace(true) {
        return;
    }
    let was = HERE.get();
    while let Some((f, here, from)) = JOBS.with(|j| j.borrow_mut().pop_front()) {
        let t = Instant::now();
        HERE.set(here);
        f();
        if t.elapsed().as_millis() > 60 {
            crate::app_info::log(&format!("slow: {} ms at {from}", t.elapsed().as_millis()));
        }
    }
    HERE.set(was);
    RUNNING.set(false);
}

pub fn post(e: Event) {
    EVENTS.with(|q| q.borrow_mut().push_back((HERE.get(), e)));
    win::post(MAIN.get(), WM_EVENT, 0, 0);
}
pub fn post_web(id: u64, gen: u32, e: WebEvent) {
    post(Event::Web(id, gen, e));
}

/// Results from worker threads, which can't reach the thread-local queue.
static WORKER: std::sync::Mutex<Vec<Done>> = std::sync::Mutex::new(Vec::new());

enum Done {
    Thumb(u64, Vec<u8>),
    Update(Update),
    Extension(Result<String, &'static str>),
}

fn deliver(main: isize, d: Done) {
    WORKER.lock().unwrap_or_else(|e| e.into_inner()).push(d);
    win::post(HWND(main as _), WM_EVENT, 0, 0);
}

/// Shrinks a snapshot on another thread, so switching tabs stays smooth.
pub fn make_thumbnail(id: u64, jpeg: Vec<u8>) {
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || {
        win::init_com(false);
        if let Ok(t) = crate::ui::wic::thumbnail(&jpeg, 320) {
            deliver(main, Done::Thumb(id, t));
        }
    });
}

/// Looks for a new version and installs it, on another thread.
pub fn find_update() {
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || update::run(|u| deliver(main, Done::Update(u))));
}

/// Only asks whether there is one.
pub fn look_for_update() {
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || update::look().into_iter().for_each(|u| deliver(main, Done::Update(u))));
}

/// Fetches and unpacks an extension on another thread.
pub fn add_extension(from: crate::ext::Source, engine: String) {
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || deliver(main, Done::Extension(crate::ext::add(&from, &engine))));
}

fn drain_events() {
    for d in WORKER.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        let e = match d {
            Done::Thumb(id, t) => Event::Thumb(id, t),
            Done::Update(u) => Event::Update(u),
            Done::Extension(r) => Event::ExtensionAdded(r),
        };
        EVENTS.with(|q| q.borrow_mut().push_back((MAIN.get(), e)));
    }
    while let Some((here, e)) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
        let Some(to) = seat(here, e.tab()) else {
            // One is at work further up: put it back and try again from the message loop.
            EVENTS.with(|q| q.borrow_mut().push_front((here, e)));
            return win::post(MAIN.get(), WM_EVENT, 0, 0);
        };
        with_window(to, |a| a.event(e));
    }
}

/// Makes the window and runs until it closes. Returns whether Wisp should start again.
pub fn run(class: &str) -> bool {
    win::register_class(class, main_proc);
    win::register_class(POPUP, popup_proc);
    win::register_class(HOST, host_proc);
    win::register_class(STAGE, popup_proc);
    CLASS.set(class.to_string());
    let mut settings = Settings::load();
    crate::block::rules(|r| r.load(settings.lite_default));
    let mut session = Session::load();
    if !settings.restore_tabs && !session.resume {
        session = Session::default();
    }
    if let (Some(p), false) = (session.place, session.more.is_empty()) {
        (settings.window, settings.maximized) = (Some(p.0), p.1);
    }
    win::menu_theme(settings.theme);
    let place = settings.window.map(|r| (r, settings.maximized));
    let Some(app) = Gfx::new().ok().and_then(|g| App::new(class, Rc::new(g), settings, place)) else { return false };
    let main = app.main;
    take_in(app);
    HERE.set(main);
    with_app(|a| a.start(session));
    win::run_loop(|m| {
        (m.message == WM_KEYDOWN || m.message == WM_SYSKEYDOWN)
            && at_window(m.hwnd, || with_app(|a| a.key(m.hwnd, m.wParam.0 as u16)).unwrap_or(false))
    });
    // Drop the windows outside the borrow: closing COM objects may send messages.
    let list = APPS.with(|a| std::mem::take(&mut a.borrow_mut().list));
    list.iter().any(|a| a.restart)
}

fn take_in(app: App) {
    MAIN.set(app.main);
    win::clock_to(app.main);
    COUNT.set(COUNT.get() + 1);
    APPS.with(|a| a.borrow_mut().list.push(app));
}
/// Makes one more window. Not while one is at work.
pub fn new_window(place: Option<Place>) -> Option<HWND> {
    let (gfx, settings) = with_window(MAIN.get(), |a| (a.gfx.clone(), a.settings.clone()))?;
    let app = App::new(&CLASS.with(|c| c.borrow().clone()), gfx, settings, place)?;
    let main = app.main;
    take_in(app);
    Some(main)
}
/// A window was destroyed. The last one ends Wisp.
fn window_gone(h: HWND) {
    let gone = APPS.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        let i = a.list.iter().position(|w| w.main == h)?;
        let next = a.list.iter().map(|w| w.main).rfind(|w| *w != h)?;
        // What all windows share stays with one that's still there.
        a.enter(next);
        let app = a.list.remove(i);
        a.holder = a.list.iter().position(|w| w.main == next).unwrap_or(0);
        Some((app, next))
    });
    let Some((app, next)) = gone else { return win::quit() };
    if MAIN.get() == h {
        MAIN.set(next);
    }
    win::clock_to(MAIN.get());
    if WAITS_SINCE.get().is_some() {
        win::set_timer(MAIN.get(), app::T_READY, 50);
    }
    win::delete_object(app.font.into());
    win::delete_object(app.brush.into());
    drop(app);
}

fn point(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32)
}

extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    at_window(h, || main_message(h, m, w, l))
}
fn main_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let done = LRESULT(0);
    let handled = match m {
        WM_EVENT => {
            drain_events();
            Some(done)
        }
        WM_FRAME => {
            let busy = Cell::new(false);
            each_but(HWND::default(), |a| busy.set(a.frame() | busy.get()), || {
                if !busy.get() {
                    win::clock_stop();
                }
            });
            win::frame_done();
            Some(done)
        }
        WM_NCCALCSIZE => {
            let full = with_app(|a| a.fullscreen).unwrap_or(false);
            Some(win::nc_calc_size(h, w, l, full))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => with_app(|a| a.paint(h)).map(|()| done),
        WM_NCHITTEST => {
            let d = win::def_proc(h, m, w, l);
            if d.0 == HTCLIENT as isize || d.0 == HTCAPTION as isize {
                let (x, y) = point(l);
                Some(LRESULT(with_app(|a| a.nc_hit(x, y)).unwrap_or(HTCLIENT) as isize))
            } else {
                Some(d)
            }
        }
        WM_SIZE => with_app(|a| a.resized(w.0 as u32 == SIZE_MINIMIZED)).map(|()| done),
        WM_MOVE => with_app(App::moved).map(|()| done),
        WM_GETMINMAXINFO => {
            let s = win::dpi(h) as i32;
            win::set_min_size(l, 400 * s / 96, 320 * s / 96);
            Some(done)
        }
        WM_DPICHANGED => {
            let r = win::suggested_rect(l);
            win::set_pos(h, None, r, SWP_NOZORDER | SWP_NOACTIVATE);
            with_app(App::rescaled).map(|()| done)
        }
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED | WM_THEMECHANGED => with_app(App::retheme).map(|()| done),
        // Keep the active look while one of our own panels has the focus.
        WM_NCACTIVATE if w.0 == 0 && with_app(|a| a.has_panel()).unwrap_or(false) => Some(win::def_proc(h, m, WPARAM(1), l)),
        WM_ACTIVATE => {
            let on = w.0 & 0xffff != 0;
            if with_app(|a| a.activated(on)).is_some() && on {
                MAIN.set(h);
                win::clock_to(h);
            }
            Some(done)
        }
        WM_SETFOCUS => with_app(App::focus_page).map(|()| done),
        WM_TIMER => with_app(|a| a.timer(w.0)).map(|()| done),
        WM_COMMAND if w.0 >> 16 == EN_CHANGE as usize => with_app(App::edit_changed).map(|()| done),
        WM_COMMAND if w.0 >> 16 == EN_KILLFOCUS as usize => with_app(App::edit_left).map(|()| done),
        WM_CTLCOLOREDIT => with_app(|a| a.edit_colors(w)),
        WM_COPYDATA => {
            match win::read_copydata(l) {
                Some(Copied::Url(u)) => with_app(|a| a.open_from_outside(&u)),
                Some(Copied::Command(c)) => with_app(|a| a.command(&c)),
                None => None,
            };
            Some(LRESULT(1))
        }
        WM_APPCOMMAND => {
            let key = match l.0 >> 16 & 0xfff {
                1 => Some(keys::Action::Back),
                2 => Some(keys::Action::Forward),
                3 => Some(keys::Action::Reload),
                _ => None,
            };
            key.and_then(|k| with_app(|a| a.action(k))).map(|()| LRESULT(1))
        }
        WM_GETOBJECT => crate::ui::uia::get_object(h, w, l),
        WM_CLOSE => {
            // Never the default, which would close without saving.
            if with_app(App::begin_exit).is_none() {
                win::post(h, WM_CLOSE, 0, 0);
            }
            Some(done)
        }
        WM_QUERYENDSESSION => Some(LRESULT(1)),
        WM_ENDSESSION if w.0 != 0 => {
            many::save_all();
            Some(done)
        }
        WM_DESTROY => {
            window_gone(h);
            Some(done)
        }
        _ => pointer::message(h, m, w, l),
    };
    handled.unwrap_or_else(|| win::def_proc(h, m, w, l))
}

extern "system" fn popup_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    at_window(h, || popup_message(h, m, w, l))
}
fn popup_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let done = LRESULT(0);
    let handled = match m {
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => with_app(|a| a.paint(h)).map(|()| done),
        WM_NCHITTEST if with_app(|a| a.is_card(h) || a.stage_moves(h, point(l).0, point(l).1)).unwrap_or(false) => Some(LRESULT(HTTRANSPARENT as isize)),
        WM_MOUSEACTIVATE if with_app(|a| !a.takes_focus(h)).unwrap_or(true) => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_ACTIVATE if w.0 & 0xffff == 0 => {
            with_app(|a| a.popup_left(h));
            Some(done)
        }
        WM_COMMAND if w.0 >> 16 == EN_CHANGE as usize => with_app(App::edit_changed).map(|()| done),
        WM_COMMAND if w.0 >> 16 == EN_KILLFOCUS as usize => with_app(App::edit_left).map(|()| done),
        WM_CTLCOLOREDIT => with_app(|a| a.edit_colors(w)),
        WM_GETOBJECT => crate::ui::uia::get_object(h, w, l),
        _ => pointer::message(h, m, w, l),
    };
    handled.unwrap_or_else(|| win::def_proc(h, m, w, l))
}

/// The parent of one WebView. Only shows its own colour while the page isn't there yet.
extern "system" fn host_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    at_window(h, || host_message(h, m, w, l))
}
fn host_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ERASEBKGND {
        if let Some(rgb) = with_app(|a| a.theme.page.0) {
            win::fill(w, win::client(h), rgb);
            return LRESULT(1);
        }
    }
    win::def_proc(h, m, w, l)
}
