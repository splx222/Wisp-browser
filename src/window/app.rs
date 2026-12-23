//! The app: window layout, settings, panels, timers and what each action does.
//! Tab lifecycle lives in `views.rs`, mouse and text input in `pointer.rs`.

use super::keys::Action;
use super::extras::Asked;
use super::split::Split;
use super::many::{self, Glow};
use super::{later, post, when_ready, with_app, Event, POPUP, WM_FRAME};
use crate::app_info;
use crate::block;
use crate::ext::{self, Extension};
use crate::budget::{self, policy, Sample};
use crate::ghost::cache;
use crate::storage::history::History;
use crate::storage::session::{Place, Session};
use crate::update::Update;
use crate::storage::settings::{ThemeChoice, Layout, Settings, Sidebar, UnloadAfter, MIN_BUDGET, SEARCH, SIDEBAR};
use crate::tabs::state::State;
use crate::tabs::{Tab, TabList};
use crate::ui::anim::{id, Key, Spring, Table, STILL};
use crate::ui::chrome::{self, Closing, Drag, Face, Shape};
use crate::ui::gfx::{Gfx, Icon, FIELD};
use crate::ui::popups::{self, Ask, CardText};
use crate::ui::stage::{self, Stage};
use crate::ui::theme::{Col, Theme};
use crate::ui::win::{self, Dib, MenuItem};
use crate::ui::{panels, Act, Node, Rect, Section};
use crate::web::{DownloadInfo, Env};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HBRUSH, HFONT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const T_SECOND: usize = 1;
pub const T_REVIVE: usize = 4;
pub const T_SCROLL: usize = 5;
pub const T_BUDGET: usize = 6;
pub const T_CARD: usize = 7;
pub const T_PEEK: usize = 8;
pub const T_WATCH: usize = 9;
pub const T_CORNER: usize = 13;
const T_EDIT: usize = 20;
pub const T_EXIT: usize = 11;
pub const T_READY: usize = 12;

/// How close to the window's left edge the pointer calls the hidden sidebar.
const EDGE: f32 = 6.0;
/// How close to its top, at the right end, it calls the window's buttons.
const CORNER: f32 = 8.0;
/// How quickly the backdrop is covered while the theme changes.
const COVER: f32 = 4.0;
/// How long the pointer may be away before the peeking sidebar goes back.
const GRACE: Duration = Duration::from_millis(260);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Panel,
    Finder,
    Card,
    Debug,
    Peek,
    /// The list of extensions under its button.
    Exts,
    /// A small question or answer in the page's corner.
    Ask,
    /// The faint line under the strip that moves the window.
    Line,
    /// A tab under the pointer, outside its row.
    Carry,
}

impl Kind {
    const ALL: [Kind; 9] = [Kind::Panel, Kind::Finder, Kind::Card, Kind::Debug, Kind::Peek, Kind::Exts, Kind::Ask, Kind::Line, Kind::Carry];
}

/// One of the owned windows over the page. Each is a picture with its own transparency, so sliding
/// and fading never shows a half-painted window.
pub struct Pop {
    pub kind: Kind,
    pub hwnd: HWND,
    pub nodes: Vec<Node>,
    pub scroll: Spring,
    pub content: f32,
    pub fx: Table,
    /// From gone (0) to all there (1).
    pub show: Spring,
    /// Its place in the main window once it's all there.
    pub rect: Rect,
    dib: Option<Dib>,
    /// Its picture is out of date.
    dirty: Cell<bool>,
    fades: bool,
}

pub enum EnvState {
    None,
    Creating,
    Ready(Env),
}

pub struct Press {
    pub hwnd: HWND,
    pub act: Act,
    pub x: f32,
    pub y: f32,
    /// Where inside the thing it was pressed.
    pub grab: (f32, f32),
    pub dragging: bool,
    /// The tab that was visible before.
    pub was: u64,
}

/// Paint times and gaps between frames, for the checks.
#[derive(Default)]
pub struct Frames {
    pub count: u32,
    pub paint_ms: f64,
    pub worst_ms: f64,
    pub gaps: Vec<f32>,
}

pub struct App {
    pub main: HWND,
    /// One for all windows.
    pub gfx: Rc<Gfx>,
    /// The colours now; between two themes while they change.
    pub theme: Theme,
    themes: (Theme, Theme),
    theme_mix: Spring,
    /// Windows still draws the frame's backdrop in the old theme.
    restyle: bool,
    /// What pages were told about light and dark.
    pub scheme: Option<ThemeChoice>,
    pub mica: bool,
    pub scale: f32,
    pub maximized: bool,
    pub runtime: String,

    pub settings: Settings,
    pub history: History,
    pub tabs: TabList,
    pub env: EnvState,
    pub sample: Sample,
    pub peak_mb: u32,
    /// The figure in the memory pill.
    pub shown_mb: u32,
    pub downloads: Vec<DownloadInfo>,
    pub extensions: Vec<Extension>,
    /// The folder that was just added, until the engine has said yes or no.
    pub ext_new: Option<String>,
    pub exts: Option<Pop>,
    /// When its list was closed; a click on its button closes it too and mustn't open it again.
    pub exts_left: Option<Instant>,
    /// The store page that was already asked about.
    pub store_seen: Option<ext::Source>,
    pub ask: Option<Pop>,
    pub asked: Option<(Ask, Asked)>,
    pub ask_until: u64,
    pub line: Option<Pop>,
    pub grip_said: i32,
    /// Site and name of every saved sign-in, while their list is open, and the one that's shown.
    pub logins: Vec<(String, String)>,
    pub login_shown: Option<(usize, String)>,
    /// A password on the clipboard: which, Windows' number for it, and when it goes.
    pub copied: Option<(usize, u32, u64)>,
    /// The browser process that already has the cookies of last time.
    pub signed_into: u32,
    /// At the end: the cookies are still on their way to the disk.
    pub signing_off: bool,
    /// A download runs, or finished and wasn't looked at.
    pub download_news: bool,
    /// The arrow was clicked: restart as soon as the update is in place.
    pub upgrading: bool,
    /// What Edge's tracking prevention is set to; unknown until the first page.
    pub tracking: Option<bool>,
    /// When to ask the browser to drop the caches of closed pages.
    pub purge_at: Option<u64>,
    pub purge_deep: bool,
    /// When Edge's shared processes hand back what they don't use.
    pub rest_at: Option<u64>,
    pub purged_hard: u64,
    pub unloaded_at: u64,
    /// A tab was unloaded at this second; its service worker may still hold a renderer.
    pub workers_since: Option<u64>,

    /// What covers the left or only page, and the right one.
    pub stages: [Stage; 2],
    pub split: Option<Split>,
    /// Where the gap between two pages is being dragged to.
    pub divider_to: Option<f32>,
    /// A page was clicked, so it has the keyboard already.
    pub page_took_focus: bool,
    /// Where the page goes, in the main window.
    pub page: Rect,
    pub nodes: Vec<Node>,
    /// How much of the top strip and of the sidebar is out, from 0 to 1.
    strip: Spring,
    side: Spring,
    /// The sidebar's width without its line, and how far it's folded to icons.
    side_w: Spring,
    fold: Spring,
    /// The page's size while the frame moves: big enough for the whole way, so it's laid out once.
    travel: Option<(f32, f32)>,
    fx_strip: Table,
    fx_side: Table,
    fx_buttons: Table,
    /// How far the window's buttons are out. Beside the tabs they always are; over a page they
    /// slide down while the pointer is in the corner.
    caps: Spring,
    caps_out: bool,
    caps_away: Option<Instant>,
    /// Notices the pointer in that corner, like `edge` does for the sidebar.
    pub corner: HWND,
    fx_gap: Table,
    /// Where the sidebar's edge is being dragged to; applied once per frame.
    pub edge_to: Option<f32>,
    /// A strip at the window's left edge that notices the pointer while the sidebar is hidden.
    pub edge: HWND,
    /// False right after hiding, until the pointer has left the edge once.
    pub edge_armed: bool,
    /// Tabs that were closed and still shrink away.
    pub closing: Vec<Closing>,
    pub drag: Option<Drag>,
    /// Tab width kept while the pointer closes tabs.
    pub held: Option<f32>,
    /// Popups on their way out.
    leaving: Vec<Pop>,
    last_frame: Option<Instant>,
    /// A test moves time by hand.
    pub manual: bool,
    /// A test on its own desktop wants the focus to work as usual.
    pub loud: bool,
    pub frames: Frames,

    pub panel: Option<Pop>,
    pub section: Section,
    pub panel_focus: Option<Act>,
    pub finder: Option<Pop>,
    pub finder_edit: HWND,
    pub picked: usize,
    pub card: Option<Pop>,
    pub card_text: Option<CardText>,
    pub debug: Option<Pop>,
    pub peek: Option<Pop>,
    /// Since when the pointer has been away from the peeking sidebar.
    away: Option<Instant>,
    /// A native menu is open.
    pub menu_open: bool,

    pub hover: Option<(HWND, Act)>,
    /// Where the pointer was last seen, for when things move under it.
    pub pointer: Option<(HWND, i32, i32)>,
    /// The pointer is over the sidebar, so its hide button shows.
    pub hot_side: bool,
    /// A tooltip just closed; the next one needn't wait as long.
    pub card_left: Option<Instant>,
    /// The pointer is among the tabs, so "+" shows.
    pub hot_tabs: bool,
    pub press: Option<Press>,
    pub scroll: Spring,
    pub spin: f32,
    spun: f32,

    pub edit: HWND,
    pub editing: bool,
    /// In the middle of an empty tab rather than in the frame.
    pub home: bool,
    /// Since when the EDIT is there. Windows first shows it without its letters.
    edit_since: Option<Instant>,
    /// What the user typed, without the completed rest.
    pub typed: String,
    pub completions: Vec<String>,
    pub completion: usize,
    pub font: HFONT,
    pub brush: HBRUSH,

    pub fullscreen: bool,
    pub before_fullscreen: Option<(WINDOW_STYLE, RECT)>,
    pub seconds: u64,
    pub switched: Option<Instant>,
    /// Milliseconds from the last switch to the snapshot being on screen.
    pub switch_ms: f64,
    pub controllers_made: u32,
    pub exiting: bool,
    /// Its pages gave what's needed before Wisp ends.
    pub ready: bool,
    /// The window is on its way out.
    pub gone: bool,
    /// The layout it was arranged for last; another window may have changed it.
    pub laid: (Layout, bool, bool, i32),
    /// The last second in which a tab of any window played or downloaded something.
    pub noisy_at: u64,
    /// This window wants frames.
    moving: Cell<bool>,
    /// The tab that's being carried out of its row, and the part of a page it would open in.
    pub carry: Option<Pop>,
    pub glow: Option<Glow>,
    /// Start again once everything is closed: an update was installed.
    pub restart: bool,
    pub update: Update,
    pub script_result: Option<String>,
}

impl Pop {
    /// Once the sidebar stands underneath, the peeking one fades instead of sliding off.
    fn slides(&self) -> bool {
        !self.fades
    }
    fn new(kind: Kind, main: HWND) -> Pop {
        let extra = match kind {
            Kind::Card | Kind::Line => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            // It may lie over another window.
            Kind::Carry => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
            Kind::Debug | Kind::Ask => WS_EX_NOACTIVATE,
            _ => WINDOW_EX_STYLE(0),
        };
        let hwnd = win::create(POPUP, "", WS_POPUP | WS_CLIPCHILDREN, WS_EX_TOOLWINDOW | WS_EX_LAYERED | extra, RECT::default(), Some(main));
        Pop {
            kind,
            hwnd,
            nodes: Vec::new(),
            scroll: Spring::length(0.0),
            content: 0.0,
            fx: Table::default(),
            show: Spring::part(0.0).speed(if kind == Kind::Peek { 30.0 } else { 28.0 }),
            rect: Rect::default(),
            dib: None,
            dirty: Cell::new(true),
            fades: false,
        }
    }
    pub fn redraw(&self) {
        self.dirty.set(true);
    }
}

impl App {
    /// A window without tabs yet. What all windows share is empty until it's handed over.
    pub fn new(class: &str, gfx: Rc<Gfx>, settings: Settings, place: Option<Place>) -> Option<App> {
        let r = place
            .map(|([left, top, right, bottom], _)| RECT { left, top, right, bottom })
            .filter(|r| r.right - r.left >= 300 && r.bottom - r.top >= 200 && win::on_a_monitor(r))
            .unwrap_or(RECT { left: CW_USEDEFAULT, ..Default::default() });
        let main = win::create(class, app_info::NAME, WS_OVERLAPPEDWINDOW & !WS_SYSMENU | WS_CLIPCHILDREN, WS_EX_APPWINDOW, r, None);
        if main.is_invalid() {
            return None;
        }
        let theme = Theme::of(settings.theme);
        STILL.store(!win::animations_on(), Relaxed);
        let [edge, corner] = [0, 1].map(|_| win::create(POPUP, "", WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE, RECT::default(), Some(main)));
        // As good as invisible, but not to the mouse.
        [edge, corner].into_iter().for_each(|h| win::set_alpha(h, 1));
        let laid = (settings.layout, settings.sidebar_hidden, settings.sidebar_folded, settings.sidebar_width);
        Some(App {
            main,
            gfx,
            theme,
            themes: (theme, theme),
            theme_mix: Spring::part(1.0).speed(20.0),
            restyle: false,
            scheme: None,
            mica: win::style_frame(main, theme.dark),
            scale: win::dpi(main) as f32 / 96.0,
            maximized: place.is_some_and(|p| p.1),
            runtime: String::new(),
            settings,
            history: History::default(),
            tabs: TabList::default(),
            env: EnvState::None,
            sample: Sample::take(Vec::new()),
            peak_mb: 0,
            shown_mb: 0,
            downloads: Vec::new(),
            extensions: Vec::new(),
            ext_new: None,
            exts: None,
            exts_left: None,
            store_seen: None,
            ask: None,
            asked: None,
            ask_until: 0,
            line: None,
            grip_said: 0,
            logins: Vec::new(),
            login_shown: None,
            copied: None,
            signed_into: 0,
            signing_off: false,
            download_news: false,
            upgrading: false,
            tracking: None,
            purge_at: None,
            purge_deep: false,
            rest_at: None,
            purged_hard: 0,
            unloaded_at: 0,
            workers_since: None,
            stages: [Stage::new(main), Stage::new(main)],
            split: None,
            divider_to: None,
            page_took_focus: false,
            page: Rect::default(),
            nodes: Vec::new(),
            panel: None,
            strip: Spring::part(0.0).speed(24.0),
            side: Spring::part(0.0).speed(24.0),
            side_w: Spring::length(0.0).speed(24.0),
            fold: Spring::part(0.0).speed(24.0),
            travel: None,
            fx_strip: Table::default(),
            fx_side: Table::default(),
            fx_buttons: Table::default(),
            caps: Spring::part(0.0).speed(24.0),
            caps_out: false,
            caps_away: None,
            corner,
            fx_gap: Table::default(),
            edge_to: None,
            edge,
            edge_armed: true,
            closing: Vec::new(),
            drag: None,
            held: None,
            leaving: Vec::new(),
            last_frame: None,
            manual: false,
            loud: false,
            frames: Frames::default(),
            section: Section::Settings,
            panel_focus: None,
            finder: None,
            finder_edit: HWND::default(),
            picked: 0,
            card: None,
            card_text: None,
            debug: None,
            peek: None,
            away: None,
            menu_open: false,
            hover: None,
            pointer: None,
            hot_side: false,
            card_left: None,
            hot_tabs: false,
            press: None,
            scroll: Spring::length(0.0),
            spin: 0.0,
            spun: 0.0,
            edit: win::create_edit(main),
            editing: false,
            home: false,
            edit_since: None,
            typed: String::new(),
            completions: Vec::new(),
            completion: 0,
            font: HFONT::default(),
            brush: win::solid_brush(theme.field.0),
            fullscreen: false,
            before_fullscreen: None,
            seconds: 0,
            switched: None,
            switch_ms: 0.0,
            controllers_made: 0,
            exiting: false,
            ready: false,
            gone: false,
            laid,
            noisy_at: 0,
            moving: Cell::new(false),
            carry: None,
            glow: None,
            restart: false,
            update: Update::Idle,
            script_result: None,
        })
    }

    /// The first window: restores the session as ghosts and wakes only the last active tab.
    pub fn start(&mut self, mut session: Session) {
        let opt = app_info::options();
        self.runtime = crate::web::runtime_version().unwrap_or_default();
        self.history = History::load();
        self.find_extensions();
        if !self.settings.stay_signed {
            crate::storage::signins::forget();
        }
        self.appear(true);
        let more = std::mem::take(&mut session.more);
        if opt.urls.is_empty() {
            self.open_session(session);
        } else {
            self.read_session(session);
            opt.urls.iter().for_each(|u| self.open_from_outside(u));
        }
        later(move || {
            many::open_saved(more);
            many::trim_cache();
        });
    }

    /// Puts the tabs of last time back, unloaded. Returns the one that was visible.
    fn read_session(&mut self, session: Session) -> Option<u64> {
        for s in session.tabs {
            let id = s.id;
            let mut t = Tab::from_saved(s);
            if cache::snapshot(id).exists() {
                t.snap_url = Some(t.url().to_string());
            }
            t.lite = self.lite_for(t.url());
            t.icon = std::fs::read(cache::favicon(id)).ok().and_then(|b| self.decode_icon(&b));
            self.tabs.list.push(t);
        }
        let at = |i: usize| self.tabs.list.get(i).map(|t| t.id);
        let split = session.split.and_then(|(a, b, r)| Some(Split::new(at(a)?, at(b).filter(|_| a != b)?, r.clamp(0.2, 0.8))));
        let last = at(session.active);
        self.split = split;
        last
    }
    pub fn open_session(&mut self, session: Session) {
        match self.read_session(session) {
            Some(id) => self.activate(id),
            None => self.new_tab(None, None, true),
        }
    }

    /// Shows the window for the first time.
    pub fn appear(&mut self, front: bool) {
        self.make_font();
        let (main, max, quiet) = (self.main, self.maximized, app_info::options().automation);
        later(move || {
            if quiet {
                // Behind everything, without taking the focus.
                win::show(main, SW_SHOWNOACTIVATE);
                win::set_pos(main, Some(HWND_BOTTOM), RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else {
                win::show(main, if max { SW_SHOWMAXIMIZED } else if front { SW_SHOWNORMAL } else { SW_SHOWNOACTIVATE });
            }
            // The first WM_NCCALCSIZE came before we could answer it our way.
            win::set_pos(main, None, RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        });
        self.layout_now();
        win::set_timer(self.main, T_SECOND, 1000);
    }

    fn make_font(&mut self) {
        let old = std::mem::replace(&mut self.font, win::make_font(self.gfx.family, (FIELD.size * self.scale).round() as i32));
        for h in [self.edit, self.finder_edit] {
            if !h.is_invalid() {
                win::set_font(h, self.font);
            }
        }
        if !old.is_invalid() {
            win::delete_object(old.into());
        }
    }

    // ---- layout ----

    /// The window's inside, in 96-DPI units.
    pub fn size(&self) -> (f32, f32) {
        let c = win::client(self.main);
        (c.right as f32 / self.scale, c.bottom as f32 / self.scale)
    }
    /// The full sidebar's width: what the user chose, as long as it leaves the page some room.
    pub fn side_width(&self) -> f32 {
        let most = self.size().0 - 180.0;
        (self.settings.sidebar_width as f32).min(most).max(*SIDEBAR.start() as f32)
    }
    /// The frame as it will be once nothing moves. A hidden sidebar has the shape it peeks with.
    pub fn shape(&self) -> Shape {
        let (w, h) = self.size();
        match (self.settings.layout, self.settings.sidebar()) {
            (Layout::Top, _) => Shape { face: Face::Top, w, h: chrome::TOP, fold: 0.0 },
            (_, Sidebar::Icons) if self.peek.is_none() => Shape { face: Face::Side, w: chrome::FOLDED, h, fold: 1.0 },
            _ => Shape { face: Face::Side, w: self.side_width(), h, fold: 0.0 },
        }
    }
    /// The frame a window shows.
    pub fn shape_in(&self, h: HWND) -> Shape {
        let icons = h == self.main && self.settings.layout == Layout::Side && self.settings.sidebar_folded;
        if icons {
            Shape { face: Face::Side, w: chrome::FOLDED, h: self.size().1, fold: 1.0 }
        } else {
            self.shape()
        }
    }
    pub fn is_peek(&self, h: HWND) -> bool {
        self.peek.as_ref().is_some_and(|p| p.hwnd == h)
    }
    pub fn is_still(&self) -> bool {
        self.strip.done() && self.side.done() && self.side_w.done() && self.fold.done()
    }

    /// Works out where everything goes and starts moving it there.
    pub fn layout(&mut self) {
        self.arrange(false);
    }
    /// The same without the movement, for when the window itself changes.
    pub fn layout_now(&mut self) {
        self.arrange(true);
    }
    fn arrange(&mut self, at_once: bool) {
        let (w, h) = self.size();
        let shape = self.shape_in(self.main);
        let hidden = self.settings.sidebar_hidden;
        let on = |yes: bool| if yes && !self.fullscreen { 1.0 } else { 0.0 };
        let (strip, side) = (on(shape.face == Face::Top), on(shape.face == Face::Side && !hidden));
        if shape.face == Face::Side {
            if at_once || self.side.x == 0.0 {
                // Out of sight it changes without anyone seeing.
                self.side_w.snap(shape.w);
                self.fold.snap(shape.fold);
            } else {
                self.side_w.go(shape.w);
                self.fold.go(shape.fold);
            }
        }
        self.caps_out &= shape.face == Face::Side && !self.fullscreen;
        self.strip.go(strip);
        self.side.go(side);
        self.caps.go(if self.caps_out { 1.0 } else { strip });
        if at_once {
            self.strip.snap(strip);
            self.side.snap(side);
            self.caps.snap(self.caps.to);
            self.fx_strip.snap.set(true);
            self.fx_side.snap.set(true);
        }
        let (x, y) = (side * (self.side_w.to + 1.0), strip * chrome::TOP);
        self.page = Rect::new(x, y, (w - x).max(0.0), (h - y).max(0.0));
        let now = self.origin();
        self.travel = (!self.is_still()).then(|| (w - now.0.min(x), h - now.1.min(y)));
        let to = chrome::clamp_scroll(self, self.shape(), self.scroll.to, None);
        if at_once {
            self.scroll.snap(to);
        } else {
            self.scroll.go(to);
        }
        if self.is_still() {
            self.forget_hidden();
        }
        self.laid = self.laid();
        self.place_page(true);
        self.place_popups();
        self.place_edit();
        self.grip_changed();
        self.redraw();
        self.kick();
    }

    /// Nothing moves any more: what's out of sight starts afresh the next time it's shown.
    fn forget_hidden(&mut self) {
        if self.strip.x == 0.0 {
            self.fx_strip.clear();
        }
        if self.side.x == 0.0 {
            self.fx_side.clear();
        }
        // Opened for good while it peeked: the same picture is underneath now.
        if self.peek.is_some() && (self.settings.sidebar() == Sidebar::Full || self.settings.layout == Layout::Top) {
            self.drop_peek(false);
        }
    }

    /// The page's top left corner right now.
    fn origin(&self) -> (f32, f32) {
        (self.side.x * (self.side_w.x + 1.0), self.strip.x * chrome::TOP)
    }
    /// The page right now, in pixels. On the move it may reach past the window.
    pub fn page_px(&self) -> RECT {
        let (x, y) = self.origin();
        let (w, h) = self.travel.unwrap_or((self.page.w, self.page.h));
        let r = Rect::new(x, y, w, h).px(self.scale);
        // The size must not flicker by a pixel with the position.
        let (pw, ph) = ((w * self.scale).round() as i32, (h * self.scale).round() as i32);
        if self.travel.is_some() {
            return RECT { right: r.left + pw, bottom: r.top + ph, ..r };
        }
        let c = win::client(self.main);
        RECT { right: c.right.max(r.left), bottom: c.bottom.max(r.top), ..r }
    }
    /// The part of something at `r` that the window's buttons need, counted from its corner.
    pub fn hole(&self, r: RECT) -> Option<RECT> {
        let b = self.buttons_px();
        let h = RECT { left: b.left.max(r.left) - r.left, top: b.top.max(r.top) - r.top, right: b.right.min(r.right) - r.left, bottom: b.bottom.min(r.bottom) - r.top };
        (h.right > h.left && h.bottom > h.top).then_some(h)
    }
    /// The part of the window left for the page right now.
    fn page_now(&self) -> Rect {
        let ((x, y), (w, h)) = (self.origin(), self.size());
        Rect::new(x, y, (w - x).max(0.0), (h - y).max(0.0))
    }

    /// Moves the pages and their stages along; with `size` also lays the pages out again.
    pub fn place_page(&self, size: bool) {
        let keep = if size { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | keep;
        for id in self.shown() {
            let r = self.tab_px(id);
            let stage = self.stages[self.pane(id)].hwnd;
            self.put(stage, r, flags, false);
            if size {
                later(move || win::invalidate(stage, None));
            }
            let Some((host, view)) = self.tabs.get(id).and_then(|t| Some((t.host?, t.view.clone()))) else { continue };
            self.put(host, r, flags, false);
            if let (true, Some(v)) = (size, view) {
                later(move || v.set_bounds(r.right - r.left, r.bottom - r.top));
            }
        }
        if self.split_shown().is_some() {
            win::invalidate(self.main, Some(self.divider_px()));
        }
    }

    /// The frame has arrived: the page gets its final size, and what's out of sight is forgotten.
    fn arrived(&mut self) {
        self.travel = None;
        self.forget_hidden();
        self.place_page(true);
        self.tell_moved();
        self.place_popups();
        self.place_edit();
        self.redraw();
    }
    pub fn tell_moved(&self) {
        for v in self.shown().into_iter().filter_map(|id| self.tabs.get(id)?.view.clone()) {
            later(move || v.moved());
        }
    }

    pub fn resized(&mut self, minimized: bool) {
        if !minimized {
            self.maximized = win::is_maximized(self.main);
            self.layout_now();
            let main = self.main;
            later(move || win::update(main));
        }
    }
    pub fn moved(&mut self) {
        self.place_popups();
        self.tell_moved();
    }
    pub fn rescaled(&mut self) {
        self.scale = win::dpi(self.main) as f32 / 96.0;
        self.make_font();
        self.layout_now();
    }

    /// Windows' colours or the choice in Settings changed: fade over to the new ones.
    pub fn retheme(&mut self) {
        STILL.store(!win::animations_on(), Relaxed);
        let t = Theme::of(self.settings.theme);
        if t == self.themes.1 {
            return;
        }
        self.themes = (self.theme, t);
        self.theme_mix.snap(0.0);
        self.theme_mix.go(1.0);
        self.restyle = true;
        self.blend();
        self.kick();
    }
    fn blend(&mut self) {
        // Windows swaps its backdrop at once. That happens while ours covers it, see `backdrop`.
        if self.restyle && self.theme_mix.x >= 1.0 / COVER {
            self.restyle = false;
            self.mica = win::style_frame(self.main, self.themes.1.dark);
        }
        self.theme = if self.theme_mix.done() { self.themes.1 } else { self.themes.0.mix(&self.themes.1, self.theme_mix.x) };
        win::delete_object(self.brush.into());
        self.brush = win::solid_brush(self.theme.field.0);
        for h in [self.edit, self.finder_edit, self.stages[0].hwnd, self.stages[1].hwnd] {
            if !h.is_invalid() {
                win::invalidate(h, None);
            }
        }
        self.redraw();
    }
    /// What's behind the frame: the Mica of Windows, or our own colour. Between two themes our own
    /// comes up over the Mica and goes away again.
    fn backdrop(&self) -> Col {
        let x = self.theme_mix.x;
        match (self.mica, self.theme_mix.done()) {
            (false, _) => self.theme.frame,
            (_, true) => Col(0, 0.0),
            _ => self.theme.frame.alpha((x.min(1.0 - x) * COVER).clamp(0.0, 1.0)),
        }
    }
    fn set_theme(&mut self, t: ThemeChoice) {
        self.settings.theme = t;
        win::menu_theme(t);
        self.retheme();
        self.sync_scheme();
    }
    /// Tells pages whether to be light or dark. One setting for all of them.
    pub fn sync_scheme(&mut self) {
        let Some(v) = self.tabs.list.iter().find_map(|t| t.view.clone()) else { return };
        let t = self.settings.theme;
        if self.scheme.replace(t) != Some(t) {
            later(move || v.set_scheme(t));
        }
    }

    /// The strip and the sidebar in pixels, as far as they're out.
    fn frame_px(&self) -> [RECT; 3] {
        let (c, (x, y)) = (win::client(self.main), self.origin());
        let p = |v: f32| (v * self.scale).round() as i32;
        [RECT { left: p(x), top: 0, right: c.right, bottom: p(y) }, RECT { left: 0, top: 0, right: p(x), bottom: c.bottom }, self.buttons_px()]
    }
    /// The window's buttons in pixels, as far as they're out. Nothing in fullscreen.
    fn buttons_px(&self) -> RECT {
        if self.fullscreen {
            return RECT::default();
        }
        let r = chrome::buttons_rect(self.size().0).px(self.scale);
        RECT { right: win::client(self.main).right, bottom: (r.bottom as f32 * self.caps.x).round() as i32, ..r }
    }

    /// Repaints the frame and any open popup.
    pub fn redraw(&self) {
        self.repaint();
        for p in self.pops() {
            p.dirty.set(true);
        }
        if self.pops().next().is_some() {
            self.kick();
        }
    }
    fn repaint(&self) {
        for r in self.frame_px().into_iter().chain([self.divider_px(), self.strip_px()]) {
            if r.right > r.left && r.bottom > r.top {
                win::invalidate(self.main, Some(r));
            }
        }
    }
    fn pops(&self) -> impl Iterator<Item = &Pop> {
        [&self.panel, &self.finder, &self.card, &self.debug, &self.peek, &self.exts, &self.ask, &self.line, &self.carry].into_iter().flatten()
    }

    // ---- movement ----

    /// Keeps frames coming as long as something moves.
    pub fn kick(&self) {
        if !self.manual {
            self.moving.set(true);
            win::clock_start(super::main_window(), WM_FRAME);
        }
    }

    /// One refresh of the screen. Returns whether the next one is needed.
    pub fn frame(&mut self) -> bool {
        if !self.moving.get() {
            return false;
        }
        let now = Instant::now();
        let gap = self.last_frame.replace(now).map(|t| (now - t).as_secs_f32());
        if let Some(g) = gap.filter(|_| self.frames.gaps.len() < 5000) {
            self.frames.gaps.push(g * 1000.0);
        }
        // After a hiccup things carry on from where they were rather than leaping ahead.
        let on = self.advance(gap.unwrap_or(0.007).min(0.034));
        if !on {
            self.moving.set(false);
            self.last_frame = None;
        }
        on
    }

    /// Moves everything on by `dt` seconds. Returns false once there's nothing left to do.
    pub fn advance(&mut self, dt: f32) -> bool {
        let mut busy = false;
        if let Some(x) = self.edge_to.take() {
            self.drag_edge(x);
            busy = true;
        }
        if self.theme_mix.step(dt) {
            self.blend();
            busy = true;
        }
        let mut paint = false;
        if self.strip.step(dt) | self.side.step(dt) | self.side_w.step(dt) | self.fold.step(dt) {
            // What's inside follows the moving edge exactly instead of chasing it.
            if !(self.side_w.done() && self.fold.done()) {
                self.fx_side.snap.set(true);
            }
            if self.is_still() {
                self.arrived();
            } else {
                self.place_page(false);
                self.place_popups();
            }
            paint = true;
        }
        if self.caps.step(dt) {
            // The page makes room for just as much of them as is out.
            self.place_page(false);
            self.panel.iter().for_each(|p| p.dirty.set(true));
            paint = true;
        }
        if self.step_split(dt) {
            win::invalidate(self.main, Some(self.divider_px()));
            busy = true;
        }
        if let Some(d) = self.drag.as_ref().filter(|d| d.out.is_none() && self.press.as_ref().is_some_and(|p| p.dragging)) {
            let shape = self.shape();
            let pull = chrome::drag_pull(self, shape, d);
            let to = chrome::clamp_scroll(self, shape, self.scroll.to + pull * 700.0 * dt, None);
            if pull != 0.0 && to != self.scroll.to {
                self.scroll.snap(to);
                self.drag_to_slot();
                (paint, busy) = (true, true);
            }
        }
        paint |= self.scroll.step(dt);
        paint |= self.fx_strip.step(dt) | self.fx_side.step(dt) | self.fx_buttons.step(dt) | self.fx_gap.step(dt);
        if self.closing.iter().any(|c| c.since.elapsed() > Duration::from_millis(700)) {
            self.closing.retain(|c| c.since.elapsed() <= Duration::from_millis(700));
            paint = true;
        }
        busy |= self.spin(dt, &mut paint);
        busy |= self.step_glow(dt);
        busy |= self.step_stage(dt);
        busy |= self.step_pops(dt, paint);
        if paint {
            self.repaint();
            let main = self.main;
            later(move || {
                win::update(main);
                // Something else may be under the pointer now.
                with_app(App::hover_again);
            });
        }
        busy || paint
    }

    /// Turns the rings of tabs coming back, at half the usual pace of frames.
    fn spin(&mut self, dt: f32, paint: &mut bool) -> bool {
        if !self.tabs.list.iter().any(|t| t.state == State::Reviving) {
            return false;
        }
        self.spin = (self.spin + dt * 0.9) % 1.0;
        self.spun += dt;
        if self.spun >= 0.025 {
            self.spun = 0.0;
            *paint = true;
            for s in self.stages.iter().filter(|s| s.visible && s.spinner) {
                win::invalidate(s.hwnd, Some(s.island(self.scale)));
            }
            if let Some(p) = [&self.finder, &self.peek].into_iter().flatten().next() {
                p.dirty.set(true);
            }
        }
        true
    }

    fn step_stage(&mut self, dt: f32) -> bool {
        let mut busy = false;
        for i in 0..2 {
            let s = &mut self.stages[i];
            if !s.visible {
                continue;
            }
            if s.fx.step(dt) {
                win::invalidate(s.hwnd, Some(s.island(self.scale)));
                busy = true;
            }
            if !s.show.step(dt) {
                continue;
            }
            busy = true;
            let (h, a) = (s.hwnd, (s.show.x * 255.0).round() as u8);
            if s.show.x == 0.0 {
                self.hide_stage(i);
                if i == self.pane(self.tabs.active) {
                    self.focus_page();
                }
            } else {
                later(move || win::set_alpha(h, a));
            }
        }
        busy
    }

    fn step_pops(&mut self, dt: f32, frame_moved: bool) -> bool {
        let mut busy = false;
        for i in Kind::ALL {
            let Some(mut p) = self.pop_slot(i).take() else { continue };
            let moved = p.show.step(dt);
            let changed = p.scroll.step(dt) | p.fx.step(dt) | (frame_moved && p.kind == Kind::Peek) | p.dirty.replace(false);
            if changed {
                self.draw_pop(&mut p);
            }
            if changed || moved {
                self.present(&p);
            }
            let edit = moved && p.show.done() && matches!(p.kind, Kind::Peek | Kind::Finder);
            busy |= changed || moved;
            *self.pop_slot(i) = Some(p);
            if edit {
                self.place_edit();
                self.place_finder_edit();
            }
        }
        for mut p in std::mem::take(&mut self.leaving) {
            if p.show.x > 0.0 && p.show.step(dt) && p.show.x > 0.0 {
                self.present(&p);
                self.leaving.push(p);
                busy = true;
            } else {
                later(move || win::destroy(p.hwnd));
            }
        }
        busy
    }
    pub fn is_moving(&self) -> bool {
        !self.is_still() || !self.leaving.is_empty() || self.last_frame.is_some()
    }
    /// The popups that are open, for the checks.
    pub fn windows(&self) -> BTreeMap<String, usize> {
        self.pops().map(|p| (format!("{:?}", p.kind), p.hwnd.0 as usize)).collect()
    }
    /// The popups as pictures with their transparency, which a screenshot from outside loses.
    pub fn layers(&mut self) -> Vec<(serde_json::Value, Vec<u8>)> {
        let mut out = Vec::new();
        for i in Kind::ALL {
            let Some(p) = self.pop_slot(i).take() else { continue };
            self.leaving.push(p);
        }
        let mut all = std::mem::take(&mut self.leaving);
        for p in &mut all {
            let (at, size, from, alpha) = self.placing(p);
            if let Some(d) = &mut p.dib {
                let v = serde_json::json!({ "kind": format!("{:?}", p.kind), "at": [at.x, at.y], "size": size, "from": from, "alpha": alpha, "full": [d.size.cx, d.size.cy] });
                out.push((v, d.pixels().to_vec()));
            }
        }
        for p in all {
            let i = p.kind;
            if p.show.to > 0.0 && self.pop_slot(i).is_none() {
                *self.pop_slot(i) = Some(p);
            } else {
                self.leaving.push(p);
            }
        }
        out
    }
    fn pop_slot(&mut self, k: Kind) -> &mut Option<Pop> {
        match k {
            Kind::Panel => &mut self.panel,
            Kind::Finder => &mut self.finder,
            Kind::Card => &mut self.card,
            Kind::Debug => &mut self.debug,
            Kind::Peek => &mut self.peek,
            Kind::Exts => &mut self.exts,
            Kind::Ask => &mut self.ask,
            Kind::Line => &mut self.line,
            Kind::Carry => &mut self.carry,
        }
    }

    /// Paints a popup's picture. It's shown by `present`.
    fn draw_pop(&self, p: &mut Pop) {
        let t = Instant::now();
        let r = p.rect.px(self.scale);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        if p.dib.as_ref().is_none_or(|d| d.size.cx < w || d.size.cy < h) {
            p.dib = Dib::new((w + 31) & !31, (h + 31) & !31);
        }
        let Some(dib) = &p.dib else { return };
        let mut end = p.content;
        let (kind, scroll) = (p.kind, p.scroll.x);
        let nodes = self.gfx.render(dib, (w, h), self.scale, Some(Col(0, 0.0)), &p.fx, |c| match kind {
            Kind::Panel => {
                end = panels::draw(self, c, self.section, scroll);
                // The window's buttons show and work through it.
                if let Some(o) = self.hole(r) {
                    let s = self.scale;
                    c.erase(Rect::new(o.left as f32 / s, o.top as f32 / s, (o.right - o.left) as f32 / s, (o.bottom - o.top) as f32 / s));
                }
            }
            Kind::Finder => popups::draw_finder(self, c, &win::text(self.finder_edit), self.picked),
            Kind::Debug => popups::draw_debug(self, c),
            Kind::Card => {
                if let Some(t) = &self.card_text {
                    popups::draw_card(self, c, t);
                }
            }
            Kind::Exts => popups::draw_exts(self, c),
            Kind::Ask => {
                if let Some(a) = &self.asked {
                    popups::draw_ask(self, c, &a.0);
                }
            }
            Kind::Line => popups::draw_line(c),
            Kind::Carry => popups::draw_carry(self, c),
            Kind::Peek => {
                c.peek = true;
                // Rounded on the left like the window it sits in.
                let round = if self.maximized { 0.0 } else { 8.0 };
                c.round(Rect::new(0.0, 0.0, c.w + 20.0, c.h), round, self.theme.frame);
                chrome::draw(self, c, Shape { face: Face::Side, w: c.w - 1.0, h: c.h, fold: 0.0 });
            }
        });
        match nodes {
            Some(n) => (p.nodes, p.content) = (n, end),
            None => p.dirty.set(true),
        }
        self.log_paint(t);
    }

    /// Puts a popup's picture on screen, as far as it has slid or faded in.
    fn present(&self, p: &Pop) {
        let Some(dib) = &p.dib else { return };
        let (at, size, from, alpha) = self.placing(p);
        win::present(p.hwnd, dib, at, size, from, alpha);
    }
    /// Its corner on the screen, the size that shows, where that starts in the picture, and opacity.
    fn placing(&self, p: &Pop) -> (POINT, (i32, i32), (i32, i32), u8) {
        let o = win::to_screen(self.main, 0, 0);
        let r = p.rect.px(self.scale);
        let (w, h, s) = (r.right - r.left, r.bottom - r.top, p.show.x.clamp(0.0, 1.0));
        let at = |x: i32, y: i32| POINT { x: o.x + x, y: o.y + y };
        let part = ((w as f32 * s).round() as i32).clamp(1, w.max(1));
        let there = if s > 0.0 { 255 } else { 0 };
        match p.kind {
            Kind::Peek if p.slides() => (at(r.left, r.top), (part, h), (w - part, 0), there),
            Kind::Panel if self.panel_slides() => (at(r.right - part, r.top), (part, h), (0, 0), there),
            _ => {
                let up = if p.kind == Kind::Peek { 0 } else { ((1.0 - s) * 6.0 * self.scale).round() as i32 };
                (at(r.left, r.top - up), (w, h), (0, 0), (s * 255.0).round() as u8)
            }
        }
    }

    /// Opens a popup, or turns one round that's just leaving.
    pub fn pop(&mut self, kind: Kind) -> Pop {
        let mut p = match self.leaving.iter().position(|p| p.kind == kind) {
            Some(i) => self.leaving.remove(i),
            None => Pop::new(kind, self.main),
        };
        win::click_through(p.hwnd, matches!(kind, Kind::Card | Kind::Line | Kind::Carry));
        p.show.go(1.0);
        p.dirty.set(true);
        self.kick();
        p
    }
    /// Lets a popup slide or fade away. It ignores the mouse from now on.
    pub fn send_off(&mut self, mut p: Pop) {
        win::click_through(p.hwnd, true);
        p.show.go(0.0);
        self.leaving.push(p);
        self.hover = self.hover.filter(|h| h.0 == self.main || h.0 == self.stages[0].hwnd || h.0 == self.stages[1].hwnd);
        self.kick();
    }
    pub fn panel_slides(&self) -> bool {
        self.page.w >= 560.0
    }

    /// The panel goes up to the window's top, where the strip and the window's buttons are.
    pub fn panel_tops(&self) -> bool {
        self.panel_slides() && self.page.y < 1.0
    }

    pub fn place_popups(&mut self) {
        let g = self.page_now();
        let panel = if self.panel_slides() {
            Rect::new(g.right() - panels::WIDTH, g.y, panels::WIDTH, g.h)
        } else {
            // Too narrow to slide in: a centred card.
            let w = panels::WIDTH.min(g.w - 16.0);
            let y = g.y.max(chrome::BUTTON_H) + 8.0;
            Rect::new(g.x + (g.w - w) / 2.0, y, w, g.bottom() - y - 8.0)
        };
        let w = popups::FINDER_W.min(g.w - 16.0);
        let finder = Rect::new(g.x + (g.w - w) / 2.0, g.y + 48.0, w, popups::finder_height(popups::FINDER_MAX));
        let debug = Rect::new(g.x + 8.0, g.y + 8.0, popups::DEBUG_W.min(g.w - 16.0), popups::debug_height(self));
        let peek = Rect::new(0.0, 0.0, self.side_width() + 1.0, self.size().1);
        // Below the window's buttons, in the corner.
        let ask = Rect::new(g.right() - popups::ASK_W - 12.0, g.y.max(chrome::buttons_rect(0.0).h) + 12.0, popups::ASK_W, self.asked.as_ref().map_or(0.0, |a| popups::ask_height(self, &a.0)));
        let ask = Rect { x: ask.x.max(4.0), ..ask };
        let line = Rect::new(g.x, chrome::GRIP - 3.0, g.w, 3.0);
        let exts = self.exts_rect();
        for (i, r) in [(Kind::Panel, panel), (Kind::Finder, finder), (Kind::Debug, debug), (Kind::Peek, peek), (Kind::Exts, exts), (Kind::Ask, ask), (Kind::Line, line)] {
            let Some(mut p) = self.pop_slot(i).take() else { continue };
            if (p.rect.w, p.rect.h) != (r.w, r.h) {
                p.fx.snap.set(true);
                p.dirty.set(true);
                self.kick();
            }
            p.rect = r;
            if p.show.x > 0.0 && !p.dirty.get() {
                self.present(&p);
            }
            *self.pop_slot(i) = Some(p);
        }
        // The strips that notice the pointer.
        let side = self.settings.layout == Layout::Side && !self.fullscreen;
        let (w, h) = self.size();
        let corner = Rect { h: CORNER, ..chrome::buttons_rect(w) };
        let o = win::to_screen(self.main, 0, 0);
        for (win, on, r) in [(self.edge, side && self.settings.sidebar_hidden, Rect::new(0.0, 0.0, EDGE, h)), (self.corner, side && !self.caps_out, corner)] {
            let (r, show) = (r.px(self.scale), if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW });
            later(move || win::set_pos(win, None, RECT { left: o.x + r.left, top: o.y, right: o.x + r.right, bottom: o.y + r.bottom }, SWP_NOZORDER | SWP_NOACTIVATE | show));
        }
    }

    /// Puts the EDIT control over the field's text.
    pub fn place_edit(&mut self) {
        let edit = self.edit;
        let up = self.peek.as_ref().filter(|p| p.show.done());
        let here = match &self.peek {
            _ if self.home => self.is_still() && self.split_still(),
            Some(_) => up.is_some(),
            None => self.is_still() && !(self.settings.layout == Layout::Side && self.settings.sidebar() != Sidebar::Full),
        };
        let on = self.editing;
        // It takes the keyboard at once, but only shows where the field stands still.
        let ready = on && self.edit_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(45);
        if !on {
            self.edit_since = None;
        } else if !ready {
            win::set_timer(self.main, T_EDIT, 50);
        }
        let alpha = if here && ready { 255 } else { 0 };
        let parent = self.peek.as_ref().filter(|_| !self.home).map_or(self.main, |p| p.hwnd);
        let r = if self.home {
            let p = self.tab_px(self.tabs.active);
            let (w, h) = ((p.right - p.left) as f32 / self.scale, (p.bottom - p.top) as f32 / self.scale);
            let t = stage::home_text(stage::home_field(w, h)).px(self.scale);
            RECT { left: t.left + p.left, top: t.top + p.top, right: t.right + p.left, bottom: t.bottom + p.top }
        } else {
            let s = self.shape();
            let t = chrome::field_layout(self, chrome::field_rect(self, s.face, s.w)).text;
            Rect::new(t.x - 1.0, t.y + (t.h - 18.0) / 2.0, t.w, 18.0).px(self.scale)
        };
        let focus = on && !self.quiet() && !self.has_panel() && win::is_active(self.main);
        later(move || {
            if on {
                win::set_parent(edit, parent);
                win::set_alpha(edit, alpha);
                win::set_pos(edit, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                win::show(edit, SW_HIDE);
            }
        });
        if focus {
            when_ready(move || win::focus(edit));
        }
    }

    // ---- painting ----

    fn log_paint(&self, since: Instant) {
        PAINTED.with(|p| p.borrow_mut().push(since.elapsed().as_secs_f64() * 1000.0));
    }

    pub fn paint(&mut self, h: HWND) {
        let th = self.theme;
        if h == self.main {
            let t = Instant::now();
            let back = Some(self.backdrop());
            let ([top, side, buttons], (x, y), (w, hh)) = (self.frame_px(), self.origin(), self.size());
            let mut nodes = Vec::new();
            win::paint(h, |dc| {
                // On its way in or out a frame shows its inner part first, like a drawer.
                if self.strip.x > 0.0 {
                    let s = Shape { face: Face::Top, w, h: chrome::TOP, fold: 0.0 };
                    nodes = self.gfx.draw(0, dc, h, top, back, &self.fx_strip, |_| (), |c| {
                        c.shift(-x, y - chrome::TOP);
                        chrome::draw(self, c, s);
                    });
                    nodes.iter_mut().for_each(|n| n.rect.x += x);
                }
                if self.side.x > 0.0 {
                    let s = Shape { face: Face::Side, w: self.side_w.x, h: hh, fold: self.fold.x };
                    nodes.extend(self.gfx.draw(1, dc, h, side, back, &self.fx_side, |_| (), |c| {
                        c.shift(x - s.w - 1.0, 0.0);
                        chrome::draw(self, c, s);
                    }));
                }
                let strip = self.strip_px();
                if strip.right > strip.left {
                    self.gfx.draw(5, dc, h, strip, back, &self.fx_gap, |_| (), |c| c.fill(Rect::new(0.0, c.h - c.px, c.w, c.px), th.edge()));
                }
                if buttons.right > buttons.left {
                    // Over the page there's always a solid ground, or its colours would show through.
                    let edge = (1.0 - y / chrome::TOP).clamp(0.0, 1.0);
                    let mut own = self.gfx.draw(3, dc, h, buttons, back, &self.fx_buttons, |_| (), |c| {
                        c.shift(0.0, (self.caps.x - 1.0) * chrome::BUTTON_H);
                        chrome::window_buttons(self, c, edge);
                    });
                    own.iter_mut().for_each(|n| n.rect.x += buttons.left as f32 / self.scale);
                    nodes.extend(own);
                }
                let gap = self.divider_px();
                if gap.right > gap.left {
                    let hot = matches!(self.hover, Some((_, Act::Divider))) || self.press.as_ref().is_some_and(|p| p.act == Act::Divider);
                    self.gfx.draw(4, dc, h, gap, back, &self.fx_gap, |_| (), |c| {
                        let on = c.fx.on(Key::Hover, id(Act::Divider), hot);
                        c.fill(Rect::new(0.0, 0.0, c.w, c.h), th.edge().mix(th.accent, on));
                        let (x, y) = (c.w / 2.0, c.h / 2.0);
                        c.round(Rect::new(x - 1.0, y - 14.0, 2.0, 28.0), 1.0, th.dim.mix(th.panel, on));
                    });
                }
            });
            self.nodes = nodes;
            self.log_paint(t);
            if self.fx_strip.busy() || self.fx_side.busy() || self.fx_buttons.busy() || self.fx_gap.busy() {
                self.kick();
            }
        } else if let Some(i) = self.stages.iter().position(|s| s.hwnd == h) {
            let hover = self.hover.filter(|x| x.0 == h).map(|x| x.1);
            let editing = self.editing && self.home && i == self.pane(self.tabs.active);
            let draft = self.shown().get(i).and_then(|id| self.tabs.get(*id)).map(|t| t.draft.clone());
            let s = &mut self.stages[i];
            (s.typed, s.editing) = if editing { (self.typed.clone(), true) } else { (draft.unwrap_or_default(), false) };
            s.paint(&self.gfx, &th, self.spin, hover);
            let (busy, picture) = (s.fx.busy(), s.image.is_some());
            if busy {
                self.kick();
            }
            if picture {
                if let Some(t) = self.switched.take() {
                    self.switch_ms = t.elapsed().as_secs_f64() * 1000.0;
                    app_info::log(&format!("snapshot on screen after {:.1} ms", self.switch_ms));
                }
            }
        } else {
            if !self.paint_glow(h) {
                win::paint(h, |_| ());
            }
        }
        for ms in PAINTED.with(|p| std::mem::take(&mut *p.borrow_mut())) {
            self.frames.count += 1;
            self.frames.paint_ms += ms;
            self.frames.worst_ms = self.frames.worst_ms.max(ms);
        }
    }

    pub fn nodes(&self, h: HWND) -> &[Node] {
        if h == self.main {
            return &self.nodes;
        }
        if let Some(s) = self.stages.iter().find(|s| s.hwnd == h) {
            return &s.nodes;
        }
        self.pops().find(|p| p.hwnd == h).map_or(&[], |p| &p.nodes)
    }

    // ---- small questions ----

    pub fn busy(&self) -> bool {
        self.tabs.current().is_some_and(|t| t.busy)
    }
    pub fn lite_for(&self, url: &str) -> bool {
        block::matcher::host(url).is_some_and(|h| block::rules(|r| r.page(&h).lite))
    }
    pub fn site_allowed(&self) -> bool {
        let host = self.tabs.current().and_then(|t| block::matcher::host(t.url()));
        host.is_some_and(|h| block::rules(|r| r.page(&h).allowed))
    }
    pub fn has_panel(&self) -> bool {
        self.panel.is_some() || self.finder.is_some() || self.exts.is_some()
    }
    pub fn is_card(&self, h: HWND) -> bool {
        [&self.card, &self.line, &self.carry].into_iter().flatten().any(|p| p.hwnd == h)
    }
    pub fn takes_focus(&self, h: HWND) -> bool {
        [&self.panel, &self.finder, &self.exts].into_iter().flatten().any(|p| p.hwnd == h)
    }
    pub fn decode_icon(&self, png: &[u8]) -> Option<Rc<Icon>> {
        crate::ui::wic::icon(&self.gfx.wic, png, 32).ok().map(|p| Rc::new(Icon::new(p)))
    }
    /// A test run never takes the focus, unless it has a desktop of its own to do it on.
    pub fn quiet(&self) -> bool {
        app_info::options().automation && !self.loud
    }

    // ---- focus ----

    pub fn activated(&mut self, on: bool) {
        if on {
            // Edge's one tracking switch follows the page that's looked at.
            if let Some(u) = self.tabs.current().filter(|t| !t.blank()).map(|t| t.url().to_string()) {
                self.sync_tracking(&u);
            }
            self.focus_page();
        } else {
            self.hide_card();
        }
    }

    pub fn focus_page(&mut self) {
        let edit = self.edit;
        if self.editing {
            when_ready(move || win::focus(edit));
        } else if let (false, false, Some(v)) = (self.has_panel(), self.stage().visible, self.tabs.current().and_then(|t| t.view.clone())) {
            if !self.quiet() {
                when_ready(move || v.focus());
            }
        }
    }

    /// A popup lost activation: a click outside, or another program.
    pub fn popup_left(&mut self, h: HWND) {
        let was = |p: &Option<Pop>| p.as_ref().is_some_and(|p| p.hwnd == h);
        if was(&self.panel) {
            self.close_panel();
        } else if was(&self.finder) {
            self.close_finder();
        } else if was(&self.exts) {
            self.close_exts();
        }
    }

    // ---- panels ----

    pub fn open_panel(&mut self, s: Section) {
        self.hide_card();
        self.close_finder();
        self.section = s;
        self.logins.clear();
        match s {
            Section::Passwords => self.read_logins(),
            Section::Downloads => self.download_news = false,
            _ => {}
        }
        self.panel_focus = None;
        if let Some(p) = &mut self.panel {
            p.scroll.snap(0.0);
            return self.redraw();
        }
        let mut p = self.pop(Kind::Panel);
        p.scroll.snap(0.0);
        let (h, quiet) = (p.hwnd, self.quiet());
        self.panel = Some(p);
        self.place_popups();
        self.show_pop(h, !quiet, None);
    }
    /// Draws a new popup before its window shows, so its first frame is already right.
    pub fn show_pop(&mut self, h: HWND, active: bool, focus: Option<HWND>) {
        self.step_pops(0.0, false);
        later(move || win::show(h, SW_SHOWNOACTIVATE));
        if active {
            // It shows at once; the keyboard follows as soon as the page lets go of it.
            when_ready(move || {
                if with_app(|a| a.takes_focus(h)).unwrap_or(false) {
                    win::focus(focus.unwrap_or(h));
                }
            });
        }
    }
    pub fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            self.panel_focus = None;
            self.logins.clear();
            self.login_shown = None;
            self.send_off(p);
            self.refocus();
        }
    }
    pub fn refocus(&self) {
        let main = self.main;
        if !self.quiet() && !win::is_minimized(main) {
            when_ready(move || win::focus(main));
        }
    }

    pub fn open_finder(&mut self) {
        if self.finder.is_some() {
            return self.close_finder();
        }
        self.close_panel();
        self.hide_card();
        // A finder still fading out keeps its old text, so this is always a new one.
        let p = Pop { show: Spring::part(0.0).speed(28.0), ..Pop::new(Kind::Finder, self.main) };
        self.finder_edit = win::create_edit(p.hwnd);
        win::set_font(self.finder_edit, self.font);
        let (h, e, quiet) = (p.hwnd, self.finder_edit, self.quiet());
        self.finder = Some(p);
        self.finder.iter_mut().for_each(|p| p.show.go(1.0));
        self.picked = 0;
        self.kick();
        self.place_popups();
        self.place_finder_edit();
        self.show_pop(h, !quiet, (!quiet).then_some(e));
    }
    fn place_finder_edit(&self) {
        let (e, r) = (self.finder_edit, popups::finder_edit(self.finder.as_ref().map_or(popups::FINDER_W, |p| p.rect.w)).px(self.scale));
        let alpha = if self.finder.as_ref().is_some_and(|p| p.show.done()) { 255 } else { 0 };
        if !e.is_invalid() {
            later(move || win::set_alpha(e, alpha));
            later(move || {
                win::set_pos(e, None, r, SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE);
                win::update(e);
            });
        }
    }
    pub fn close_finder(&mut self) {
        if let Some(p) = self.finder.take() {
            let e = std::mem::take(&mut self.finder_edit);
            later(move || win::show(e, SW_HIDE));
            self.send_off(p);
            self.refocus();
        }
    }

    fn toggle_debug(&mut self) {
        if let Some(p) = self.debug.take() {
            return self.send_off(p);
        }
        let p = self.pop(Kind::Debug);
        let h = p.hwnd;
        self.debug = Some(p);
        self.place_popups();
        self.show_pop(h, false, None);
        self.take_sample(true);
    }

    // ---- the sidebar ----

    /// Slides the whole sidebar over the page, from hidden or from the column of icons.
    pub fn open_peek(&mut self) {
        let away = self.settings.layout == Layout::Side && self.settings.sidebar() != Sidebar::Full;
        if self.peek.is_some() || !away || self.fullscreen {
            return;
        }
        self.hide_card();
        let mut p = self.pop(Kind::Peek);
        p.fades = false;
        let h = p.hwnd;
        self.peek = Some(p);
        self.away = None;
        self.place_popups();
        self.show_active_tab();
        self.show_pop(h, false, None);
        win::set_timer(self.main, T_WATCH, 40);
    }
    pub fn close_peek(&mut self) {
        self.drop_peek(true);
    }
    fn drop_peek(&mut self, slide: bool) {
        let Some(mut p) = self.peek.take() else { return };
        win::kill_timer(self.main, T_WATCH);
        self.hot_side = false;
        self.hot_tabs = false;
        self.pointer = None;
        let (edit, main) = (self.edit, self.main);
        let inside = self.editing && !self.home;
        // The EDIT must move out before its parent goes.
        if inside {
            later(move || {
                win::show(edit, SW_HIDE);
                win::set_parent(edit, main);
            });
        }
        p.fades = !slide;
        p.dirty.set(false);
        self.send_off(p);
        if inside && slide {
            self.editing = false;
            self.refocus();
        }
        // Back to the column of icons, which is longer or shorter.
        let to = chrome::clamp_scroll(self, self.shape(), self.scroll.to, None);
        self.scroll.go(to);
        self.redraw();
    }
    /// The pointer reached the window's left edge.
    pub fn edge_touched(&mut self) {
        if self.edge_armed && self.peek.is_none() && self.settings.layout == Layout::Side && self.settings.sidebar_hidden {
            win::set_timer(self.main, T_PEEK, 60);
        }
    }
    /// It rested there: open, unless it was only passing by.
    fn peek_if_resting(&mut self) {
        let p = win::cursor();
        let p = win::to_client(self.main, p.x, p.y);
        let (x, y, h) = (p.x as f32 / self.scale, p.y as f32 / self.scale, self.size().1);
        let near = match self.settings.sidebar() {
            Sidebar::Hidden => (-10.0..=EDGE + 2.0).contains(&x),
            _ => (0.0..chrome::FOLDED).contains(&x) && y > 40.0,
        };
        if near && (0.0..h).contains(&y) && win::pointer_is_ours(self.main) {
            self.open_peek();
        }
    }
    /// Sends the peeking sidebar back once the pointer has been away for a moment.
    fn watch_peek(&mut self) {
        let Some(p) = &self.peek else { return win::kill_timer(self.main, T_WATCH) };
        let busy = (self.editing && !self.home) || self.press.is_some() || self.menu_open || (self.quiet() && !win::test_cursor());
        let (c, r) = (win::cursor(), p.rect.px(self.scale));
        let c = win::to_client(self.main, c.x, c.y);
        // A little room past the edge, so a shaky hand doesn't send it away.
        let room = (12.0 * self.scale) as i32;
        let inside = c.x >= -room && c.x < r.right + room && c.y >= -room && c.y < r.bottom + room;
        if busy || (inside && win::pointer_is_ours(self.main)) {
            self.away = None;
        } else if self.away.get_or_insert_with(Instant::now).elapsed() >= GRACE {
            self.close_peek();
        }
    }

    // ---- the window's buttons ----

    /// The pointer is at `x`, `y` of the main window: close to the top right corner the buttons
    /// come down.
    pub fn near_corner(&mut self, x: f32, y: f32) {
        let b = chrome::buttons_rect(self.size().0);
        if self.settings.layout == Layout::Side && !self.fullscreen && !self.caps_out && x >= b.x && x <= b.right() + 2.0 && (-4.0..CORNER).contains(&y) {
            self.caps_out = true;
            self.caps_away = None;
            self.caps.go(1.0);
            self.place_popups();
            self.kick();
            win::set_timer(self.main, T_CORNER, 40);
        }
    }
    /// Sends them back once the pointer has been away for a moment.
    fn watch_corner(&mut self) {
        let c = win::cursor();
        let c = win::to_client(self.main, c.x, c.y);
        let b = chrome::buttons_rect(self.size().0).px(self.scale);
        let room = (8.0 * self.scale) as i32;
        let inside = c.x >= b.left - room && c.x < b.right + room && c.y >= -room && c.y < b.bottom + room;
        if self.caps_out && (self.menu_open || (inside && win::pointer_is_ours(self.main))) {
            self.caps_away = None;
        } else if !self.caps_out || self.caps_away.get_or_insert_with(Instant::now).elapsed() >= GRACE {
            win::kill_timer(self.main, T_CORNER);
            self.caps_away = None;
            if std::mem::take(&mut self.caps_out) {
                self.caps.go(0.0);
                self.place_popups();
                self.kick();
            }
        }
    }

    pub fn set_sidebar(&mut self, s: Sidebar) {
        let pinned = self.peek.is_some() && s == Sidebar::Full;
        let editing = self.editing && s != Sidebar::Hidden;
        self.end_edit();
        if !pinned {
            self.close_peek();
        }
        self.hide_card();
        self.settings.set_sidebar(s);
        self.save_settings();
        if s == Sidebar::Hidden {
            // Hidden by a click close to the edge: not back before the pointer has moved off.
            let p = win::cursor();
            self.edge_armed = win::to_client(self.main, p.x, p.y).x as f32 > EDGE * self.scale;
            self.hot_side = false;
        }
        self.layout();
        self.show_active_tab();
        if editing {
            self.start_edit();
        }
    }

    /// The sidebar's edge follows the pointer. Pulled in far enough it becomes the column of icons.
    fn drag_edge(&mut self, x: f32) {
        let icons = x < 110.0;
        let peek = self.peek.is_some();
        if !peek && icons != self.settings.sidebar_folded {
            self.settings.sidebar_folded = icons;
            if !icons {
                self.settings.sidebar_width = (x as i32).clamp(*SIDEBAR.start(), *SIDEBAR.end());
            }
            return self.layout();
        }
        let w = (x.round() as i32).clamp(*SIDEBAR.start(), *SIDEBAR.end());
        if (!peek && icons) || w == self.settings.sidebar_width {
            return;
        }
        self.settings.sidebar_width = w;
        if !peek && !self.is_still() {
            // Still unfolding: only change where it's heading.
            return self.layout();
        }
        self.layout_now();
    }

    // ---- hover card ----

    pub fn show_card(&mut self) {
        let Some((h, act)) = self.hover else { return };
        let Some(node) = self.nodes(h).iter().rev().find(|n| n.act == act).cloned() else { return };
        let text = match act {
            Act::Tab(id) if self.finder.as_ref().is_none_or(|f| f.hwnd != h) => {
                self.load_thumb(id);
                let Some(t) = self.tabs.get(id) else { return };
                let thumb = if t.state.has_controller() || t.snap_url.as_deref() != Some(t.url()) { None } else { t.thumb.clone() };
                CardText {
                    title: t.name(),
                    detail: chrome::describe(self, t),
                    thumb: thumb.and_then(|j| crate::ui::wic::picture(&self.gfx.wic, &j).ok()),
                }
            }
            Act::Back | Act::Forward | Act::Reload | Act::Shield | Act::Lite | Act::Key | Act::Memory | Act::NewTab | Act::CloseTab(_)
            | Act::ToggleSidebar | Act::ExtMenu | Act::Split | Act::Downloads | Act::Upgrade => {
                CardText { title: String::new(), detail: node.name.clone(), thumb: None }
            }
            _ => return,
        };
        let height = popups::card_height(self, &text);
        self.card_text = Some(text);
        if self.card.is_none() {
            let p = self.pop(Kind::Card);
            self.card = Some(p);
        }
        let (w, wh) = self.size();
        let side = self.settings.layout == Layout::Side && matches!(act, Act::Tab(_));
        let edge = if self.peek.is_some() { self.side_width() + 1.0 } else { self.page.x };
        // At the window's lower edge it goes above instead.
        let below = node.rect.bottom() + 6.0;
        let (x, y) = if side { (edge + 6.0, node.rect.y) } else { (node.rect.x, if below + height > wh - 8.0 { node.rect.y - height - 6.0 } else { below }) };
        let r = Rect::new(x.min(w - popups::CARD_W - 8.0).max(4.0), y.min(wh - height - 8.0).max(4.0), popups::CARD_W, height);
        if let Some(p) = &mut self.card {
            p.rect = r;
            p.dirty.set(true);
            let h = p.hwnd;
            self.show_pop(h, false, None);
        }
    }
    pub fn hide_card(&mut self) {
        win::kill_timer(self.main, T_CARD);
        if let Some(p) = self.card.take() {
            self.card_left = Some(Instant::now());
            self.send_off(p);
        }
    }

    // ---- actions ----

    pub fn action(&mut self, a: Action) {
        let id = self.tabs.active;
        let step = |s: &App, d: usize| {
            let n = s.tabs.list.len();
            s.tabs.index(id).map(|i| s.tabs.list[(i + d) % n].id)
        };
        match a {
            Action::NewTab => self.new_tab(None, None, true),
            Action::NewWindow => later(many::open_empty),
            Action::CloseTab => self.close_tab(id),
            Action::ReopenTab => self.reopen_tab(),
            Action::NextTab => step(self, 1).into_iter().for_each(|i| self.activate(i)),
            Action::PrevTab => step(self, self.tabs.list.len().max(1) - 1).into_iter().for_each(|i| self.activate(i)),
            Action::TabAt(8) => self.tabs.list.last().map(|t| t.id).into_iter().for_each(|i| self.activate(i)),
            Action::TabAt(n) => self.tabs.list.get(n as usize).map(|t| t.id).into_iter().for_each(|i| self.activate(i)),
            Action::FocusField => self.start_edit(),
            Action::Back => self.go(true),
            Action::Forward => self.go(false),
            Action::Reload => self.reload(),
            Action::ZoomReset => {
                if let Some(t) = self.tabs.get_mut(id) {
                    t.zoom = 1.0;
                    if let Some(v) = t.view.clone() {
                        later(move || v.set_zoom(1.0));
                    }
                }
            }
            Action::ToggleLayout => {
                let l = if self.settings.layout == Layout::Top { Layout::Side } else { Layout::Top };
                self.set_layout(l);
            }
            Action::ToggleSidebar => {
                if self.settings.layout == Layout::Side {
                    let s = match (self.settings.sidebar(), self.settings.sidebar_folded, self.peek.is_some()) {
                        // Back to what it was, or whole if that's what is showing.
                        (Sidebar::Hidden, true, false) => Sidebar::Icons,
                        (Sidebar::Hidden, ..) => Sidebar::Full,
                        _ => Sidebar::Hidden,
                    };
                    self.set_sidebar(s);
                }
            }
            Action::ToggleLite => self.toggle_lite(id),
            Action::Finder => self.open_finder(),
            Action::DebugOverlay => self.toggle_debug(),
            Action::DevTools => {
                if let Some(t) = self.tabs.get_mut(id) {
                    if let Some(v) = t.view.clone() {
                        t.devtools = true;
                        later(move || v.devtools());
                    }
                }
            }
            Action::History => self.toggle_panel(Section::History),
            Action::Downloads => self.toggle_panel(Section::Downloads),
            Action::Split => self.toggle_split(),
            Action::Settings => self.toggle_panel(Section::Settings),
            Action::Escape => {
                if self.drag.is_some() {
                    later(|| win::capture_mouse(None));
                    self.end_drag();
                    self.redraw();
                    self.kick();
                } else if self.finder.is_some() {
                    self.close_finder();
                } else if self.exts.is_some() {
                    self.close_exts();
                } else if self.panel.is_some() {
                    self.close_panel();
                } else if self.editing && self.home {
                    let e = self.edit;
                    later(move || win::set_text(e, ""));
                } else if self.editing {
                    self.end_edit();
                    self.close_peek();
                    self.refocus();
                }
            }
        }
    }

    fn toggle_panel(&mut self, s: Section) {
        if self.panel.is_some() && self.section == s {
            self.close_panel();
        } else {
            self.open_panel(s);
        }
    }

    /// Switches between top and side tabs. Only windows move; no tab changes state.
    pub fn set_layout(&mut self, l: Layout) {
        self.end_edit();
        self.close_peek();
        self.hide_card();
        self.held = None;
        self.settings.layout = l;
        self.save_settings();
        self.scroll.snap(0.0);
        self.layout();
        self.show_active_tab();
        if self.tabs.current().is_some_and(Tab::blank) {
            self.start_edit();
        }
    }

    /// Scrolls the tab list so the active tab can be seen.
    pub fn show_active_tab(&mut self) {
        let i = self.tabs.index(self.tabs.active);
        let to = chrome::clamp_scroll(self, self.shape(), self.scroll.to, i);
        self.scroll.go(to);
        self.redraw();
        self.kick();
    }

    pub fn act(&mut self, act: Act, h: HWND) {
        let id = self.tabs.active;
        let main = self.main;
        let mut save = true;
        match act {
            Act::Tab(i) => {
                self.close_finder();
                self.activate(i);
                return;
            }
            Act::CloseTab(i) => return self.close_tab(i),
            Act::NewTab => return self.action(Action::NewTab),
            Act::Back => return self.go(true),
            Act::Forward => return self.go(false),
            Act::Reload => return if self.busy() { self.stop() } else { self.reload() },
            Act::Field => return self.start_edit_in(false),
            Act::Home => return self.start_edit(),
            Act::Split => return self.toggle_split(),
            // The click that lands on its button has just closed it by taking the focus away.
            Act::ExtMenu if self.exts_left.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) => return,
            Act::ExtMenu => return self.toggle_exts(),
            Act::Downloads => return self.toggle_panel(Section::Downloads),
            Act::Upgrade => return self.upgrade(),
            Act::Key => return self.key_menu(win::cursor()),
            Act::AskAdd | Act::AskSave | Act::AskNever | Act::AskClose => return self.ask_answered(act),
            Act::LoginShow(_) | Act::LoginCopy(_) | Act::LoginRemove(_) => return self.login_act(act),
            Act::ExtOpen(i) | Act::ExtOptions(i) => {
                let Some(e) = self.extensions.get(i as usize) else { return };
                let page = if matches!(act, Act::ExtOpen(_)) { e.main_page() } else { e.options_page() };
                self.close_exts();
                return page.into_iter().for_each(|u| self.new_tab(Some(&u), Some(id), true));
            }
            Act::ExtStore => {
                self.close_exts();
                self.close_panel();
                return self.new_tab(Some(ext::STORE), None, true);
            }
            Act::ExtFile => {
                self.close_exts();
                return later(move || {
                    let f = super::pick_package(main);
                    with_app(|a| f.into_iter().for_each(|f| a.add_extension(ext::Source::File(f.into()))));
                });
            }
            Act::KeepSite => return self.current_site().into_iter().for_each(|h| self.keep_site(&h, true)),
            Act::UnkeepSite(i) => {
                let site = block::rules(|r| r.sites.kept()).into_iter().nth(i as usize);
                return site.into_iter().for_each(|h| self.keep_site(&h, false));
            }
            Act::Shield => return self.toggle_allow(),
            Act::Lite => return self.toggle_lite(id),
            Act::Memory => return self.toggle_debug(),
            Act::Minimize => return later(move || win::show(main, SW_MINIMIZE)),
            Act::Maximize => {
                let cmd = if win::is_maximized(main) { SW_RESTORE } else { SW_MAXIMIZE };
                return later(move || win::show(main, cmd));
            }
            Act::CloseWindow => return win::post(main, WM_CLOSE, 0, 0),
            Act::Revive => return self.revive_clicked(),
            Act::Edge | Act::Divider | Act::Text(_) => return,
            Act::Section(s) => return self.open_section(s),
            Act::Visit(i) => {
                if let Some(v) = self.history.visits.get(i as usize) {
                    let u = v.url.clone();
                    self.close_panel();
                    self.new_tab(Some(&u), Some(id), true);
                }
                return;
            }
            Act::Download(i) => {
                if let Some(d) = self.downloads.get(i as usize).filter(|d| d.done) {
                    let p = d.path.clone();
                    later(move || win::reveal(&p));
                }
                return;
            }
            Act::ClearHistory => {
                self.history.clear();
                save = false;
            }
            Act::Unload(i) => {
                if let Some((u, _)) = UnloadAfter::CHOICES.get(i as usize) {
                    self.settings.unload_after = *u;
                    // Counts at once for tabs that are already paused, from when they were left.
                    self.check_paused();
                }
            }
            Act::Budget(d) => {
                let b = self.settings.budget_mb.unwrap_or(600) as i32 + d;
                self.settings.budget_mb = Some(b.clamp(MIN_BUDGET as i32, 16_000) as u32);
                self.enforce_budget();
            }
            Act::BudgetOnOff => {
                self.settings.budget_mb = if self.settings.budget_mb.is_some() { None } else { Some(600) };
                self.enforce_budget();
            }
            Act::Layout(l) => return self.set_layout(l),
            Act::ToggleSidebar if self.is_peek(h) => return self.set_sidebar(Sidebar::Full),
            Act::ToggleSidebar => return self.action(Action::ToggleSidebar),
            Act::Sidebar(s) => return self.set_sidebar(s),
            Act::Theme(t) => self.set_theme(t),
            Act::LiteDefault(on) => {
                self.settings.lite_default = on;
                block::rules(|r| r.lite_default = on);
                for i in self.tabs.ids() {
                    let lite = self.tabs.get(i).is_some_and(|t| self.lite_for(t.url()));
                    self.tabs.get_mut(i).into_iter().for_each(|t| t.lite = lite);
                }
            }
            Act::RestoreTabs(on) => {
                self.settings.restore_tabs = on;
                // Off also forgets what was saved so far.
                self.save_session();
            }
            Act::AutoUpdate(on) => {
                self.settings.auto_update = on;
                self.look_for_update();
            }
            Act::SavePasswords(on) => self.settings.save_passwords = on,
            Act::StaySigned(on) => {
                self.settings.stay_signed = on;
                if on {
                    self.save_signins();
                } else {
                    crate::storage::signins::forget();
                    self.tabs.ids().into_iter().for_each(|i| _ = std::fs::remove_file(cache::session_storage(i)));
                }
            }
            Act::Update => return self.update_clicked(),
            Act::Search(i) => {
                if let Some((_, u)) = SEARCH.get(i as usize) {
                    self.settings.search = (*u).into();
                }
            }
            Act::UserList => {
                let p = app_info::user_blocklist();
                if !p.exists() {
                    let _ = std::fs::write(&p, "# One domain per line, or hosts format. Subdomains are included.\r\n# Wisp reads this file when it starts and whenever Settings opens it.\r\n");
                }
                block::rules(|r| r.load_user_list());
                later(move || win::shell_open(&p.to_string_lossy()));
                save = false;
            }
            Act::DefaultBrowser => {
                register_as_browser();
                later(|| win::shell_open("ms-settings:defaultapps"));
                save = false;
            }
            Act::ExtensionFolder => {
                later(|| win::shell_open(&app_info::extensions_dir().to_string_lossy()));
                save = false;
            }
            Act::ExtToggle(i) => self.change_extension(i as usize, false),
            Act::ExtRemove(i) => self.change_extension(i as usize, true),
        }
        if save {
            self.save_settings();
        }
        self.redraw();
    }

    // ---- menus ----

    /// Shows a menu once the app is free again; the choice comes back as an event.
    pub fn open_menu(&mut self, id: u64, at: POINT, list: Vec<MenuItem>) {
        self.hide_card();
        self.menu_open = true;
        let main = self.main;
        later(move || post(Event::Menu(id, super::menu_open(main, at, &list))));
    }

    pub fn tab_menu(&mut self, id: u64, at: POINT) {
        let Some(t) = self.tabs.get(id) else { return };
        let item = |i, text: &str, checked, enabled| MenuItem { id: i, text: text.into(), checked, enabled };
        let mut list = vec![
            item(1, "Keep alive", t.keep_alive, true),
            item(2, "Unload now", false, t.state.has_controller()),
            item(3, "Lite mode", t.lite, !t.blank()),
            item(4, "Pin", t.pinned, true),
        ];
        if let Some(h) = block::matcher::host(t.url()) {
            list.insert(1, item(6, &format!("Never unload {}", block::matcher::registrable(&h)), t.site_kept(), true));
        }
        let pair = self.split.as_ref().is_some_and(|s| s.has(id));
        list.push(item(0, "", false, true));
        if pair {
            list.push(item(8, "Back to one page", false, true));
        } else if id != self.tabs.active {
            list.push(item(7, "Open beside this page", false, true));
        }
        if self.tabs.list.len() > 1 {
            list.push(item(9, "Move to a new window", false, true));
        }
        list.push(item(5, "Close", false, true));
        self.open_menu(id, at, list);
    }

    /// A right click on "+": several tabs at once.
    pub fn new_tab_menu(&mut self, at: POINT) {
        let item = |i, text: &str, enabled| MenuItem { id: i, text: text.into(), checked: false, enabled };
        let pasted = win::clipboard(self.main).and_then(|t| super::input::many(&t));
        let mut list = vec![item(10, "New tab\tCtrl+T", true), item(31, "5 new tabs", true), item(32, "10 new tabs", true)];
        if let Some(l) = pasted {
            list.push(item(33, &format!("Open the {} copied addresses", l.len()), true));
        }
        list.push(item(0, "", true));
        list.push(item(11, "Reopen closed tab\tCtrl+Shift+T", !self.tabs.closed.is_empty()));
        self.open_menu(0, at, list);
    }

    pub fn window_menu(&mut self, at: POINT) {
        let item = |i, text: &str, enabled| MenuItem { id: i, text: text.into(), checked: false, enabled };
        let mut list = vec![
            item(10, "New tab\tCtrl+T", true),
            item(21, "New window\tCtrl+N", true),
            item(11, "Reopen closed tab\tCtrl+Shift+T", !self.tabs.closed.is_empty()),
            item(12, if self.settings.layout == Layout::Top { "Tabs down the side\tCtrl+Shift+S" } else { "Tabs across the top\tCtrl+Shift+S" }, true),
            item(20, if self.split_shown().is_some() { "Back to one page\tCtrl+Shift+E" } else { "Split screen\tCtrl+Shift+E" }, true),
            item(0, "", true),
            item(13, "History\tCtrl+H", true),
            item(14, "Downloads\tCtrl+J", true),
            item(15, "Extensions", true),
            item(19, "Passwords", true),
            item(16, "Settings\tCtrl+,", true),
            item(18, if matches!(self.update, Update::Ready(_)) { "Restart to update" } else { "Check for updates" }, !self.update.busy()),
        ];
        if self.settings.layout == Layout::Side {
            list.insert(4, item(17, if self.settings.sidebar_hidden { "Show the sidebar\tCtrl+B" } else { "Hide the sidebar\tCtrl+B" }, true));
        }
        self.open_menu(0, at, list);
    }

    pub fn menu_chosen(&mut self, id: u64, item: usize) {
        self.menu_open = false;
        match item {
            1 => self.toggle_keep_alive(id),
            2 => self.unload_now(id),
            3 => self.toggle_lite(id),
            4 => {
                let on = self.tabs.get(id).is_some_and(|t| t.pinned);
                self.tabs.set_pinned(id, !on);
                self.redraw();
            }
            5 => self.close_tab(id),
            6 => {
                let (host, on) = self.tabs.get(id).map_or((None, false), |t| (block::matcher::host(t.url()), t.site_kept()));
                host.into_iter().for_each(|h| self.keep_site(&h, !on));
            }
            7 => self.split_with(id),
            9 => self.own_window(id),
            21 => self.action(Action::NewWindow),
            8 => {
                let keep = self.split.as_ref().map_or(id, |s| if self.is_shown(id) { self.tabs.active } else { s.left });
                self.end_split(keep);
            }
            19 => self.open_panel(Section::Passwords),
            20 => self.toggle_split(),
            31 => self.new_tabs(5),
            32 => self.new_tabs(10),
            33 => {
                let list = win::clipboard(self.main).and_then(|t| super::input::many(&t)).unwrap_or_default();
                self.open_many(&list, false);
            }
            i if i >= super::extras::ACCOUNTS => self.fill_account(id, i - super::extras::ACCOUNTS),
            10 => self.action(Action::NewTab),
            11 => self.action(Action::ReopenTab),
            12 => self.action(Action::ToggleLayout),
            13 => self.open_panel(Section::History),
            14 => self.open_panel(Section::Downloads),
            15 => self.open_panel(Section::Extensions),
            16 => self.open_panel(Section::Settings),
            17 => self.action(Action::ToggleSidebar),
            18 => {
                // The answer shows at the top of Settings.
                self.open_panel(Section::Settings);
                self.update_clicked();
            }
            _ => {}
        }
    }

    // ---- time ----

    pub fn timer(&mut self, id: usize) {
        match id {
            T_SECOND => self.second(),
            T_REVIVE => {
                win::kill_timer(self.main, T_REVIVE);
                self.create_views();
            }
            T_SCROLL => {
                win::kill_timer(self.main, T_SCROLL);
                self.retry_scroll();
            }
            T_BUDGET => {
                win::kill_timer(self.main, T_BUDGET);
                self.take_sample(false);
            }
            T_CARD => {
                win::kill_timer(self.main, T_CARD);
                self.show_card();
            }
            T_PEEK => {
                win::kill_timer(self.main, T_PEEK);
                self.peek_if_resting();
            }
            T_WATCH => self.watch_peek(),
            T_CORNER => self.watch_corner(),
            T_EDIT => {
                win::kill_timer(self.main, T_EDIT);
                self.place_edit();
            }
            T_EXIT => self.exit_ready(),
            T_READY => {
                win::kill_timer(self.main, T_READY);
                // Everything is saved by then; don't stay behind for a process that hangs.
                if super::try_again() > Duration::from_secs(3) && self.exiting {
                    win::quit();
                }
            }
            _ => {}
        }
    }

    fn second(&mut self) {
        // One window counts for all.
        let lead = super::main_window() == self.main;
        if lead {
            self.seconds += 1;
            if self.seconds == 5 {
                crate::update::tidy();
            }
        }
        self.check_paused();
        self.check_captures();
        self.check_slow_revive();
        self.tidy_extras(lead);
        if self.tabs.list.iter().any(|t| t.audio || t.view.as_ref().is_some_and(|v| v.shared.downloading())) {
            self.noisy_at = self.seconds;
        }
        let active = self.tabs.active;
        if let Some(t) = self.tabs.get_mut(active).filter(|t| t.icon.is_none() && !t.busy && !t.blank() && t.icon_asks < 3) {
            if let Some(v) = t.view.clone() {
                t.icon_asks += 1;
                later(move || v.ask_icon());
            }
        }
        if lead && self.seconds.is_multiple_of(2) {
            let detail = self.debug.is_some() || self.card.is_some() || self.quiet() || self.seconds.is_multiple_of(6);
            self.take_sample(detail);
        }
        // Gently soon after an unload, thoroughly once nothing was unloaded for a while.
        if lead && self.purge_at.is_some_and(|s| self.seconds >= s) && !self.busy() {
            let deep = self.purge_deep;
            // Workers first, so what they held is dropped too.
            if let Some(v) = self.tabs.current().filter(|t| t.state == State::Live).and_then(|t| t.view.clone()) {
                later(move || v.stop_idle_workers());
            }
            self.drop_caches(deep);
            self.purge_deep = !deep;
            self.purge_at = (!deep).then_some(self.seconds + 9);
        }
        // Once all is quiet: not while a page loads, and not while something plays, where even a
        // short wait would be heard.
        if self.busy() || (self.rest_at.is_some() && self.tabs.list.iter().any(|t| t.audio)) {
            self.rest_at = Some(self.seconds + 15);
        } else if lead && self.rest_at.is_some_and(|s| self.seconds >= s) {
            self.rest_at = None;
            let shared = |p: &&budget::Measured| matches!(p.info.kind, "GPU" | "Browser" | "Utility");
            let pids: Vec<u32> = self.sample.web.iter().filter(shared).map(|p| p.info.pid).collect();
            // On a thread of its own: it takes some milliseconds.
            std::thread::spawn(move || pids.into_iter().for_each(budget::give_back));
        }
        let covered = self.stages.iter().any(|s| s.visible && !s.home);
        if lead && self.seconds.is_multiple_of(10) && !covered && self.pops().next().is_none() && self.last_frame.is_none() {
            let home = self.stages.iter().filter(|s| s.visible).map(|s| s.island(self.scale)).max_by_key(|r| r.right - r.left);
            let area = self.frame_px().iter().chain(&home).map(|r| (r.right - r.left) * (r.bottom - r.top)).sum();
            self.gfx.trim(area);
            win::trim_heaps();
        }
        if lead && self.seconds.is_multiple_of(30) {
            self.save_session();
            self.history.save();
        }
        if lead && self.seconds.is_multiple_of(120) {
            later(many::trim_cache);
        }
        // The countdown in an open tooltip.
        if self.card.is_some() && self.hover.is_some_and(|h| matches!(h.1, Act::Tab(_))) {
            self.show_card();
        }
    }

    // ---- memory ----

    /// Measures all processes; `detail` also asks which pages each renderer serves.
    pub fn take_sample(&mut self, detail: bool) {
        let EnvState::Ready(env) = &self.env else {
            self.sample = Sample::take(Vec::new());
            self.shown_mb = self.sample.total_mb();
            return later(|| _ = super::each(|a| a.redraw()));
        };
        let env = env.clone();
        later(move || {
            let mut views = Vec::new();
            if detail {
                super::each(|a| views.extend(a.tabs.list.iter().filter_map(|t| Some((t.id, t.view.clone()?)))));
            }
            if views.is_empty() {
                // Also with no page anywhere: the runtime is shutting its processes down.
                return post(Event::Sample(env.processes(), None));
            }
            let frames = views.iter().filter_map(|(id, v)| Some((*id, v.frame_id()?))).collect();
            env.processes_with_frames(move |list| post(Event::Sample(list, Some(frames))));
        });
    }

    pub fn sampled(&mut self, list: Vec<crate::web::ProcessInfo>, frames: Option<Vec<(u64, u32)>>) {
        self.sample = Sample::take(list);
        let now = self.sample.total_mb();
        self.peak_mb = self.peak_mb.max(now);
        // It wobbles by a megabyte all the time; that isn't worth painting for.
        let new = now.abs_diff(self.shown_mb) >= 2 || self.shown_mb == 0;
        if new || self.debug.is_some() {
            self.shown_mb = now;
        }
        later(move || {
            super::each(|a| a.measured(frames.as_deref(), new));
            many::enforce();
        });
    }
    fn measured(&mut self, frames: Option<&[(u64, u32)]>, new: bool) {
        if let Some(f) = frames {
            for t in &mut self.tabs.list {
                t.frame = f.iter().find(|x| x.0 == t.id && t.view.is_some()).map(|x| x.1);
                t.memory = t.frame.and_then(|f| self.sample.page_mb(f));
            }
            self.check_devtools();
        }
        if new || self.debug.is_some() {
            self.place_popups();
            self.redraw();
        }
    }

    pub fn over_budget(&self) -> bool {
        policy::over_budget(self.sample.total_mb(), self.settings.budget_mb)
    }
    pub fn enforce_budget(&self) {
        later(many::enforce);
    }
    /// One step towards the budget, then measure again. Never touches a visible tab.
    pub fn free_some(&mut self, step: Option<policy::Step>) {
        match step {
            Some(policy::Step::Suspend(id)) => {
                self.suspend(id);
                // Count it as done, so a page that refuses to suspend is unloaded next.
                self.tabs.get_mut(id).into_iter().for_each(|t| t.suspended = true);
            }
            Some(policy::Step::Unload(id)) => {
                app_info::log(&format!("over budget at {} MB, unloading tab {id}", self.sample.total_mb()));
                self.unload(id);
            }
            None => {
                self.stop_leftovers();
                return self.drop_caches(true);
            }
        }
        win::set_timer(self.main, T_BUDGET, 300);
    }

    /// Over the budget, the service workers of closed pages can't wait for the next clean-up.
    /// Stops all of them, once per round of unloads and only if one holds a renderer: the visible
    /// page's worker stops too and starts again when the page next needs it.
    fn stop_leftovers(&mut self) {
        let left = self.sample.web.iter().any(|p| p.info.kind == "Renderer" && p.info.frames.is_empty());
        if !left || self.workers_since.is_none_or(|s| self.seconds <= s) {
            return;
        }
        if let Some(v) = self.tabs.current().filter(|t| t.state == State::Live).and_then(|t| t.view.clone()) {
            self.workers_since = None;
            later(move || v.stop_workers());
        }
    }

    fn drop_caches(&mut self, hard: bool) {
        // The strong signal slows a page down, so not while it loads, and rarely when there's
        // nothing new to drop: one heavy page can be over the budget all by itself.
        let pause = if self.unloaded_at >= self.purged_hard { 10 } else { 60 };
        if hard && (self.busy() || self.seconds < self.purged_hard + pause) {
            return;
        }
        if let Some(v) = self.tabs.current().filter(|t| t.state == State::Live).and_then(|t| t.view.clone()) {
            if hard {
                self.purged_hard = self.seconds;
            }
            later(move || v.drop_caches(hard));
        }
    }

    // ---- leaving ----

    pub fn save_session(&self) {
        later(many::save_session);
    }

    /// Looks for an update, or restarts into the one that's in place.
    pub fn update_clicked(&mut self) {
        match self.update {
            Update::Ready(_) => {
                self.restart = true;
                self.begin_exit();
            }
            _ if self.update.busy() => {}
            _ => {
                self.upgrading = false;
                self.update = Update::Checking;
                super::find_update();
                self.redraw();
            }
        }
    }

    pub fn save_place(&mut self) {
        let (r, max) = win::placement(self.main);
        if !self.fullscreen {
            self.settings.window = Some([r.left, r.top, r.right, r.bottom]);
            self.settings.maximized = max;
        }
        self.settings.save();
        self.history.dirty = true;
        self.history.save();
    }

    /// Closes this window. With the last one, or for a restart, that ends Wisp.
    pub fn begin_exit(&mut self) {
        if self.exiting {
            return;
        }
        if self.restart {
            return later(|| _ = super::each(App::leave_for_good));
        }
        if super::count() > 1 {
            return self.close_window();
        }
        self.leave_for_good();
    }
    /// Captures the visible page like any tab that's left. When all windows have, Wisp ends.
    pub fn leave_for_good(&mut self) {
        if std::mem::replace(&mut self.exiting, true) {
            return;
        }
        self.end_edit();
        win::set_timer(self.main, T_EXIT, 1500);
        self.save_signins();
        self.capture_for_exit();
        self.exit_if_done();
    }
    /// Everything that was asked of the pages before they go has arrived.
    pub fn exit_if_done(&mut self) {
        if self.exiting && !self.gone && !self.signing_off && self.tabs.list.iter().all(|t| t.capture.is_none()) {
            self.exit_ready();
        }
    }
    fn exit_ready(&mut self) {
        win::kill_timer(self.main, T_EXIT);
        self.ready = true;
        later(many::finish);
    }
    /// All is saved.
    pub fn let_go(&mut self) {
        if std::mem::replace(&mut self.gone, true) {
            return;
        }
        for id in self.tabs.ids() {
            self.close_view(id);
        }
        if !self.settings.restore_tabs && !self.restart {
            cache::trim(&[]);
        }
        let main = self.main;
        when_ready(move || win::destroy(main));
    }

    pub fn edit_colors(&self, dc: WPARAM) -> LRESULT {
        win::edit_colors(dc, self.theme.text.0, self.theme.field.0, self.brush)
    }

    pub fn paused_left(&self, t: &Tab) -> Option<Duration> {
        self.settings.unload_after.remaining(t.left?.elapsed())
    }
}

thread_local! {
    /// Paint times since the last main paint; popups are drawn without a mutable app.
    static PAINTED: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

/// Adds Wisp to the list Windows offers under Default apps. Only runs from the Settings button.
fn register_as_browser() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (exe, n) = (exe.to_string_lossy().into_owned(), app_info::NAME);
    let class = format!("{n}HTML");
    let client = format!("Software\\Clients\\StartMenuInternet\\{n}");
    let caps = format!("{client}\\Capabilities");
    let command = format!("\"{exe}\" \"%1\"");
    let icon = format!("{exe},0");
    for (key, name, value) in [
        (format!("Software\\Classes\\{class}"), "", format!("{n} HTML Document")),
        (format!("Software\\Classes\\{class}\\DefaultIcon"), "", icon.clone()),
        (format!("Software\\Classes\\{class}\\shell\\open\\command"), "", command),
        (client.clone(), "", n.to_string()),
        (format!("{client}\\DefaultIcon"), "", icon),
        (format!("{client}\\shell\\open\\command"), "", format!("\"{exe}\"")),
        (caps.clone(), "ApplicationName", n.to_string()),
        (caps.clone(), "ApplicationDescription", "A tiny browser where only the tab you look at is alive".into()),
        (format!("{caps}\\URLAssociations"), "http", class.clone()),
        (format!("{caps}\\URLAssociations"), "https", class.clone()),
        (format!("{caps}\\FileAssociations"), ".html", class.clone()),
        (format!("{caps}\\FileAssociations"), ".htm", class),
        ("Software\\RegisteredApplications".into(), n, caps),
    ] {
        win::reg_write(&key, name, &value);
    }
}
