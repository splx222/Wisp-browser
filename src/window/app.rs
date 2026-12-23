//! The app: window layout, settings, panels, timers and what each action does.
//! Tab lifecycle lives in `views.rs`, mouse and text input in `pointer.rs`.

use super::keys::Action;
use super::{later, post, with_app, Event, POPUP, WM_FRAME};
use crate::app_info;
use crate::block;
use crate::budget::{policy, Sample};
use crate::ghost::cache;
use crate::storage::history::History;
use crate::storage::session::Session;
use crate::update::Update;
use crate::storage::settings::{ThemeChoice, ExtState, Layout, Settings, Sidebar, UnloadAfter, MIN_BUDGET, SEARCH, SIDEBAR};
use crate::tabs::state::State;
use crate::tabs::{Tab, TabList};
use crate::ui::anim::{Spring, Table, STILL};
use crate::ui::chrome::{self, Closing, Drag, Face, Shape};
use crate::ui::gfx::{Gfx, Icon, FIELD};
use crate::ui::popups::{self, CardText};
use crate::ui::stage::Stage;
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
const T_EDIT: usize = 20;
pub const T_EXIT: usize = 11;

/// How close to the window's left edge the pointer calls the hidden sidebar.
const EDGE: f32 = 6.0;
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

/// An extension folder and what became of it.
pub struct Extension {
    pub folder: String,
    pub name: String,
    pub state: ExtState,
    pub id: Option<String>,
    pub error: Option<String>,
}

pub struct Press {
    pub hwnd: HWND,
    pub act: Act,
    pub x: f32,
    pub y: f32,
    /// Where inside the thing it was pressed.
    pub grab: (f32, f32),
    pub dragging: bool,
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
    pub gfx: Gfx,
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
    pub downloads: Vec<DownloadInfo>,
    pub extensions: Vec<Extension>,
    pub ext_loaded: bool,
    /// What Edge's tracking prevention is set to; unknown until the first page.
    pub tracking: Option<bool>,
    /// When to ask the browser to drop the caches of closed pages.
    pub purge_at: Option<u64>,
    pub purge_deep: bool,
    pub purged_hard: u64,
    /// A tab was unloaded at this second; its service worker may still hold a renderer.
    pub workers_since: Option<u64>,

    pub stage: Stage,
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
            Kind::Card => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            Kind::Debug => WS_EX_NOACTIVATE,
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
}

impl App {
    pub fn new(class: &str) -> Option<App> {
        let settings = Settings::load();
        block::rules(|r| r.load(settings.lite_default));
        let r = settings
            .window
            .map(|[left, top, right, bottom]| RECT { left, top, right, bottom })
            .filter(|r| r.right - r.left >= 300 && r.bottom - r.top >= 200 && win::on_a_monitor(r))
            .unwrap_or(RECT { left: CW_USEDEFAULT, ..Default::default() });
        let main = win::create(class, app_info::NAME, WS_OVERLAPPEDWINDOW & !WS_SYSMENU | WS_CLIPCHILDREN, WS_EX_APPWINDOW, r, None);
        if main.is_invalid() {
            return None;
        }
        let theme = Theme::of(settings.theme);
        STILL.store(!win::animations_on(), Relaxed);
        let edge = win::create(POPUP, "", WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE, RECT::default(), Some(main));
        // As good as invisible, but not to the mouse.
        win::set_alpha(edge, 1);
        Some(App {
            main,
            gfx: Gfx::new().ok()?,
            theme,
            themes: (theme, theme),
            theme_mix: Spring::part(1.0).speed(20.0),
            restyle: false,
            scheme: None,
            mica: win::style_frame(main, theme.dark),
            scale: win::dpi(main) as f32 / 96.0,
            maximized: settings.maximized,
            runtime: crate::web::runtime_version().unwrap_or_default(),
            settings,
            history: History::load(),
            tabs: TabList::default(),
            env: EnvState::None,
            sample: Sample::take(Vec::new()),
            peak_mb: 0,
            downloads: Vec::new(),
            extensions: Vec::new(),
            ext_loaded: false,
            tracking: None,
            purge_at: None,
            purge_deep: false,
            purged_hard: 0,
            workers_since: None,
            stage: Stage::new(main),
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
            edge_to: None,
            edge,
            edge_armed: true,
            closing: Vec::new(),
            drag: None,
            held: None,
            leaving: Vec::new(),
            last_frame: None,
            manual: false,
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
            restart: false,
            update: Update::Idle,
            script_result: None,
        })
    }

    /// Restores the session as ghosts, wakes only the last active tab, and shows the window.
    pub fn start(&mut self) {
        let opt = app_info::options();
        self.make_font();
        self.find_extensions();
        let mut session = Session::load();
        if !self.settings.restore_tabs && !session.resume {
            session = Session::default();
        }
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
        cache::trim(&self.tabs.ids());
        let last = self.tabs.list.get(session.active).map(|t| t.id);

        let (main, max) = (self.main, self.settings.maximized);
        later(move || {
            if opt.automation {
                // Behind everything, without taking the focus.
                win::show(main, SW_SHOWNOACTIVATE);
                win::set_pos(main, Some(HWND_BOTTOM), RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else {
                win::show(main, if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
            }
            // The first WM_NCCALCSIZE came before we could answer it our way.
            win::set_pos(main, None, RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        });
        self.layout_now();
        match (opt.urls.is_empty(), last) {
            (true, Some(id)) => self.activate(id),
            (true, None) => self.new_tab(None, None, true),
            (false, _) => opt.urls.iter().for_each(|u| self.open_from_outside(u)),
        }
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
    fn is_still(&self) -> bool {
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
        self.strip.go(strip);
        self.side.go(side);
        if at_once {
            self.strip.snap(strip);
            self.side.snap(side);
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
        self.place_page(true);
        self.place_popups();
        self.place_edit();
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
    /// The part of the window left for the page right now.
    fn page_now(&self) -> Rect {
        let ((x, y), (w, h)) = (self.origin(), self.size());
        Rect::new(x, y, (w - x).max(0.0), (h - y).max(0.0))
    }

    /// Moves the page and the stage along; with `size` also lays the page out again.
    fn place_page(&self, size: bool) {
        let r = self.page_px();
        let stage = self.stage.hwnd;
        let view = self.tabs.current().and_then(|t| Some((t.host?, t.view.clone())));
        let keep = if size { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | keep;
        later(move || {
            win::set_pos(stage, None, r, flags);
            if size {
                win::invalidate(stage, None);
            }
            if let Some((host, view)) = view {
                win::set_pos(host, None, r, flags);
                if let (true, Some(v)) = (size, view) {
                    v.set_bounds(r.right - r.left, r.bottom - r.top);
                }
            }
        });
    }

    /// The frame has arrived: the page gets its final size, and what's out of sight is forgotten.
    fn arrived(&mut self) {
        self.travel = None;
        self.forget_hidden();
        self.place_page(true);
        if let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) {
            later(move || v.moved());
        }
        self.place_popups();
        self.place_edit();
        self.redraw();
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
        if let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) {
            later(move || v.moved());
        }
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
        for h in [self.edit, self.finder_edit, self.stage.hwnd] {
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
    fn frame_px(&self) -> [RECT; 2] {
        let (c, (x, y)) = (win::client(self.main), self.origin());
        let p = |v: f32| (v * self.scale).round() as i32;
        [RECT { left: p(x), top: 0, right: c.right, bottom: p(y) }, RECT { left: 0, top: 0, right: p(x), bottom: c.bottom }]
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
        for r in self.frame_px() {
            if r.right > r.left && r.bottom > r.top {
                win::invalidate(self.main, Some(r));
            }
        }
    }
    fn pops(&self) -> impl Iterator<Item = &Pop> {
        [&self.panel, &self.finder, &self.card, &self.debug, &self.peek].into_iter().flatten()
    }

    // ---- movement ----

    /// Keeps frames coming as long as something moves.
    pub fn kick(&self) {
        if !self.manual {
            win::clock_start(self.main, WM_FRAME);
        }
    }

    /// One refresh of the screen.
    pub fn frame(&mut self) {
        let now = Instant::now();
        let gap = self.last_frame.replace(now).map(|t| (now - t).as_secs_f32());
        if let Some(g) = gap.filter(|_| self.frames.gaps.len() < 5000) {
            self.frames.gaps.push(g * 1000.0);
        }
        // After a hiccup things carry on from where they were rather than leaping ahead.
        if !self.advance(gap.unwrap_or(0.007).min(0.034)) {
            win::clock_stop();
            self.last_frame = None;
        }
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
        if let Some(d) = self.drag.as_ref().filter(|_| self.press.as_ref().is_some_and(|p| p.dragging)) {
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
        paint |= self.fx_strip.step(dt) | self.fx_side.step(dt);
        if self.closing.iter().any(|c| c.since.elapsed() > Duration::from_millis(700)) {
            self.closing.retain(|c| c.since.elapsed() <= Duration::from_millis(700));
            paint = true;
        }
        busy |= self.spin(dt, &mut paint);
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
            if self.stage.visible && self.stage.spinner {
                win::invalidate(self.stage.hwnd, Some(self.stage.island(self.scale)));
            }
            if let Some(p) = [&self.finder, &self.peek].into_iter().flatten().next() {
                p.dirty.set(true);
            }
        }
        true
    }

    fn step_stage(&mut self, dt: f32) -> bool {
        if !self.stage.visible {
            return false;
        }
        let fx = self.stage.fx.step(dt);
        if fx {
            win::invalidate(self.stage.hwnd, Some(self.stage.island(self.scale)));
        }
        if !self.stage.show.step(dt) {
            return fx;
        }
        let (h, a) = (self.stage.hwnd, (self.stage.show.x * 255.0).round() as u8);
        if self.stage.show.x == 0.0 {
            self.hide_stage();
            self.focus_page();
        } else {
            later(move || win::set_alpha(h, a));
        }
        true
    }

    fn step_pops(&mut self, dt: f32, frame_moved: bool) -> bool {
        let mut busy = false;
        for i in 0..5 {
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
        for i in 0..5 {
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
            let i = match p.kind {
                Kind::Panel => 0,
                Kind::Finder => 1,
                Kind::Card => 2,
                Kind::Debug => 3,
                Kind::Peek => 4,
            };
            if p.show.to > 0.0 && self.pop_slot(i).is_none() {
                *self.pop_slot(i) = Some(p);
            } else {
                self.leaving.push(p);
            }
        }
        out
    }
    fn pop_slot(&mut self, i: usize) -> &mut Option<Pop> {
        match i {
            0 => &mut self.panel,
            1 => &mut self.finder,
            2 => &mut self.card,
            3 => &mut self.debug,
            _ => &mut self.peek,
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
            Kind::Panel => end = panels::draw(self, c, self.section, scroll),
            Kind::Finder => popups::draw_finder(self, c, &win::text(self.finder_edit), self.picked),
            Kind::Debug => popups::draw_debug(self, c),
            Kind::Card => {
                if let Some(t) = &self.card_text {
                    popups::draw_card(self, c, t);
                }
            }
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
    fn pop(&mut self, kind: Kind) -> Pop {
        let mut p = match self.leaving.iter().position(|p| p.kind == kind) {
            Some(i) => self.leaving.remove(i),
            None => Pop::new(kind, self.main),
        };
        win::click_through(p.hwnd, kind == Kind::Card);
        p.show.go(1.0);
        p.dirty.set(true);
        self.kick();
        p
    }
    /// Lets a popup slide or fade away. It ignores the mouse from now on.
    fn send_off(&mut self, mut p: Pop) {
        win::click_through(p.hwnd, true);
        p.show.go(0.0);
        self.leaving.push(p);
        self.hover = self.hover.filter(|h| h.0 == self.main || h.0 == self.stage.hwnd);
        self.kick();
    }
    pub fn panel_slides(&self) -> bool {
        self.page.w >= 560.0
    }

    pub fn place_popups(&mut self) {
        let g = self.page_now();
        let panel = if self.panel_slides() {
            Rect::new(g.right() - panels::WIDTH, g.y, panels::WIDTH, g.h)
        } else {
            // Too narrow to slide in: a centred card.
            let w = panels::WIDTH.min(g.w - 16.0);
            Rect::new(g.x + (g.w - w) / 2.0, g.y + 8.0, w, g.h - 16.0)
        };
        let w = popups::FINDER_W.min(g.w - 16.0);
        let finder = Rect::new(g.x + (g.w - w) / 2.0, g.y + 48.0, w, popups::finder_height(popups::FINDER_MAX));
        let debug = Rect::new(g.x + 8.0, g.y + 8.0, popups::DEBUG_W.min(g.w - 16.0), popups::debug_height(self));
        let peek = Rect::new(0.0, 0.0, self.side_width() + 1.0, self.size().1);
        for (i, r) in [(0, panel), (1, finder), (3, debug), (4, peek)] {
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
        // The strip that notices the pointer.
        let on = self.settings.layout == Layout::Side && self.settings.sidebar_hidden && !self.fullscreen;
        let r = Rect::new(0.0, 0.0, EDGE, self.size().1).px(self.scale);
        let o = win::to_screen(self.main, 0, 0);
        let (h, show) = (self.edge, if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW });
        later(move || win::set_pos(h, None, RECT { left: o.x, top: o.y, right: o.x + r.right, bottom: o.y + r.bottom }, SWP_NOZORDER | SWP_NOACTIVATE | show));
    }

    /// Puts the EDIT control over the field's text.
    pub fn place_edit(&mut self) {
        let edit = self.edit;
        let up = self.peek.as_ref().filter(|p| p.show.done());
        let here = match &self.peek {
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
        let parent = self.peek.as_ref().map_or(self.main, |p| p.hwnd);
        let s = self.shape();
        let t = chrome::field_layout(self, chrome::field_rect(s.face, s.w)).text;
        let r = Rect::new(t.x - 1.0, t.y + (t.h - 18.0) / 2.0, t.w, 18.0).px(self.scale);
        let focus = on && !self.quiet() && !self.has_panel() && win::is_active(self.main);
        later(move || {
            if on {
                win::set_parent(edit, parent);
                win::set_alpha(edit, alpha);
                win::set_pos(edit, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                if focus {
                    win::focus(edit);
                }
            } else {
                win::show(edit, SW_HIDE);
            }
        });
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
            let ([top, side], (x, y), (w, hh)) = (self.frame_px(), self.origin(), self.size());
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
            });
            self.nodes = nodes;
            self.log_paint(t);
            if self.fx_strip.busy() || self.fx_side.busy() {
                self.kick();
            }
        } else if h == self.stage.hwnd {
            let hover = self.hover.filter(|x| x.0 == h).map(|x| x.1);
            self.stage.paint(&self.gfx, &th, self.spin, hover);
            if self.stage.fx.busy() {
                self.kick();
            }
            if self.stage.image.is_some() {
                if let Some(t) = self.switched.take() {
                    self.switch_ms = t.elapsed().as_secs_f64() * 1000.0;
                    app_info::log(&format!("snapshot on screen after {:.1} ms", self.switch_ms));
                }
            }
        } else {
            win::paint(h, |_| ());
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
        if h == self.stage.hwnd {
            return &self.stage.nodes;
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
        self.panel.is_some() || self.finder.is_some()
    }
    pub fn is_card(&self, h: HWND) -> bool {
        self.card.as_ref().is_some_and(|p| p.hwnd == h)
    }
    pub fn takes_focus(&self, h: HWND) -> bool {
        [&self.panel, &self.finder].into_iter().flatten().any(|p| p.hwnd == h)
    }
    pub fn decode_icon(&self, png: &[u8]) -> Option<Rc<Icon>> {
        crate::ui::wic::icon(&self.gfx.wic, png, 32).ok().map(|p| Rc::new(Icon::new(p)))
    }
    fn quiet(&self) -> bool {
        app_info::options().automation
    }

    // ---- focus ----

    pub fn activated(&mut self, on: bool) {
        if on {
            self.focus_page();
        } else {
            self.hide_card();
        }
    }

    pub fn focus_page(&mut self) {
        let edit = self.edit;
        if self.editing {
            later(move || win::focus(edit));
        } else if let (false, false, Some(v)) = (self.has_panel(), self.stage.visible, self.tabs.current().and_then(|t| t.view.clone())) {
            if !self.quiet() {
                later(move || v.focus());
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
        }
    }

    // ---- panels ----

    pub fn open_panel(&mut self, s: Section) {
        self.hide_card();
        self.close_finder();
        self.section = s;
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
    fn show_pop(&mut self, h: HWND, active: bool, focus: Option<HWND>) {
        self.step_pops(0.0, false);
        later(move || {
            win::show(h, if active { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if let Some(e) = focus {
                win::focus(e);
            }
        });
    }
    pub fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            self.panel_focus = None;
            self.send_off(p);
            self.refocus();
        }
    }
    fn refocus(&self) {
        let main = self.main;
        if !self.quiet() && !win::is_minimized(main) {
            later(move || {
                win::focus(main);
            });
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
        // The EDIT must move out before its parent goes.
        later(move || {
            win::show(edit, SW_HIDE);
            win::set_parent(edit, main);
        });
        p.fades = !slide;
        p.dirty.set(false);
        self.send_off(p);
        if self.editing && slide {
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
            _ => (0.0..chrome::FOLDED).contains(&x) && y > 92.0,
        };
        if near && (0.0..h).contains(&y) && win::pointer_is_ours(self.main) {
            self.open_peek();
        }
    }
    /// Sends the peeking sidebar back once the pointer has been away for a moment.
    fn watch_peek(&mut self) {
        let Some(p) = &self.peek else { return win::kill_timer(self.main, T_WATCH) };
        let busy = self.editing || self.press.is_some() || self.menu_open || (self.quiet() && !win::test_cursor());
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

    pub fn set_sidebar(&mut self, s: Sidebar) {
        let pinned = self.peek.is_some() && s == Sidebar::Full;
        let editing = self.editing && s != Sidebar::Hidden;
        self.end_edit();
        if !pinned {
            self.close_peek();
        }
        self.hide_card();
        self.settings.set_sidebar(s);
        self.settings.save();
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
            Act::Back | Act::Forward | Act::Reload | Act::Shield | Act::Lite | Act::Memory | Act::NewTab | Act::CloseTab(_) => {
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
        let (x, y) = if side { (edge + 6.0, node.rect.y) } else { (node.rect.x, node.rect.bottom() + 6.0) };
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
            Action::Settings => self.toggle_panel(Section::Settings),
            Action::Escape => {
                if self.finder.is_some() {
                    self.close_finder();
                } else if self.panel.is_some() {
                    self.close_panel();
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
        self.settings.save();
        self.scroll.snap(0.0);
        self.layout();
        self.show_active_tab();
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
            Act::Field => return self.start_edit(),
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
            Act::Edge | Act::Text(_) => return,
            Act::Section(s) => return self.open_panel(s),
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
            self.settings.save();
        }
        if h == self.stage.hwnd {
            win::invalidate(h, None);
        }
        self.redraw();
    }

    // ---- menus ----

    /// Shows a menu once the app is free again; the choice comes back as an event.
    fn open_menu(&mut self, id: u64, at: POINT, list: Vec<MenuItem>) {
        self.hide_card();
        self.menu_open = true;
        let main = self.main;
        later(move || post(Event::Menu(id, win::menu(main, at, &list))));
    }

    pub fn tab_menu(&mut self, id: u64, at: POINT) {
        let Some(t) = self.tabs.get(id) else { return };
        let item = |i, text: &str, checked, enabled| MenuItem { id: i, text: text.into(), checked, enabled };
        let list = vec![
            item(1, "Keep alive", t.keep_alive, true),
            item(2, "Unload now", false, t.state.has_controller()),
            item(3, "Lite mode", t.lite, !t.blank()),
            item(4, "Pin", t.pinned, true),
            item(0, "", false, true),
            item(5, "Close", false, true),
        ];
        self.open_menu(id, at, list);
    }

    pub fn window_menu(&mut self, at: POINT) {
        let item = |i, text: &str, enabled| MenuItem { id: i, text: text.into(), checked: false, enabled };
        let mut list = vec![
            item(10, "New tab\tCtrl+T", true),
            item(11, "Reopen closed tab\tCtrl+Shift+T", !self.tabs.closed.is_empty()),
            item(12, if self.settings.layout == Layout::Top { "Tabs down the side\tCtrl+Shift+S" } else { "Tabs across the top\tCtrl+Shift+S" }, true),
            item(0, "", true),
            item(13, "History\tCtrl+H", true),
            item(14, "Downloads\tCtrl+J", true),
            item(15, "Extensions", true),
            item(16, "Settings\tCtrl+,", true),
            item(18, if matches!(self.update, Update::Ready(_)) { "Restart to update" } else { "Check for updates" }, !self.update.busy()),
        ];
        if self.settings.layout == Layout::Side {
            list.insert(3, item(17, if self.settings.sidebar_hidden { "Show the sidebar\tCtrl+B" } else { "Hide the sidebar\tCtrl+B" }, true));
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

    // ---- extensions ----

    fn find_extensions(&mut self) {
        let Ok(dir) = std::fs::read_dir(app_info::extensions_dir()) else { return };
        for e in dir.flatten() {
            let Ok(text) = std::fs::read_to_string(e.path().join("manifest.json")) else { continue };
            let folder = e.file_name().to_string_lossy().into_owned();
            let manifest: BTreeMap<String, serde_json::Value> =
                serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
            let name = manifest.get("name").and_then(|n| n.as_str()).filter(|n| !n.starts_with("__MSG_"));
            let state = self.settings.extensions.get(&folder).copied().unwrap_or(ExtState::On);
            if state != ExtState::Removed {
                self.extensions.push(Extension { name: name.unwrap_or(&folder).into(), folder, state, id: None, error: None });
            }
        }
    }

    fn change_extension(&mut self, i: usize, remove: bool) {
        let Some(e) = self.extensions.get_mut(i) else { return };
        e.state = match (remove, e.state) {
            (true, _) => ExtState::Removed,
            (_, ExtState::On) => ExtState::Off,
            _ => ExtState::On,
        };
        self.settings.extensions.insert(e.folder.clone(), e.state);
        let (id, on) = (e.id.clone(), e.state == ExtState::On);
        if let (Some(id), Some(v)) = (id, self.tabs.list.iter().find_map(|t| t.view.clone())) {
            later(move || v.change_extension(&id, (!remove).then_some(on)));
        }
        if remove {
            self.extensions.remove(i);
        }
    }

    // ---- time ----

    pub fn timer(&mut self, id: usize) {
        match id {
            T_SECOND => self.second(),
            T_REVIVE => {
                win::kill_timer(self.main, T_REVIVE);
                self.create_view_for_active();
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
            T_EDIT => {
                win::kill_timer(self.main, T_EDIT);
                self.place_edit();
            }
            T_EXIT => self.finish_exit(),
            _ => {}
        }
    }

    fn second(&mut self) {
        self.seconds += 1;
        if self.seconds == 5 {
            crate::update::tidy();
        }
        self.check_paused();
        self.check_captures();
        self.check_slow_revive();
        let active = self.tabs.active;
        if let Some(t) = self.tabs.get_mut(active).filter(|t| t.icon.is_none() && !t.busy && !t.blank() && t.icon_asks < 3) {
            if let Some(v) = t.view.clone() {
                t.icon_asks += 1;
                later(move || v.ask_icon());
            }
        }
        if self.seconds.is_multiple_of(2) {
            let detail = self.debug.is_some() || self.card.is_some() || self.quiet() || self.seconds.is_multiple_of(6);
            self.take_sample(detail);
        }
        // Gently soon after an unload, thoroughly once nothing was unloaded for a while.
        if self.purge_at.is_some_and(|s| self.seconds >= s) && !self.busy() {
            let deep = self.purge_deep;
            self.drop_caches(deep);
            self.purge_deep = !deep;
            self.purge_at = (!deep).then_some(self.seconds + 9);
        }
        if self.seconds.is_multiple_of(10) && !self.stage.visible && self.pops().next().is_none() && self.last_frame.is_none() {
            let area = self.frame_px().iter().map(|r| (r.right - r.left) * (r.bottom - r.top)).sum();
            self.gfx.trim(area);
            win::trim_heaps();
        }
        if self.seconds.is_multiple_of(30) {
            self.save_session();
            self.history.save();
        }
        if self.seconds.is_multiple_of(120) {
            cache::trim(&self.tabs.ids());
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
            return self.redraw();
        };
        let env = env.clone();
        if !self.tabs.list.iter().any(|t| t.view.is_some()) {
            // No page anywhere: the runtime is shutting its processes down.
            return later(move || post(Event::Sample(env.processes(), None)));
        }
        if !detail {
            return later(move || post(Event::Sample(env.processes(), None)));
        }
        let views: Vec<_> = self.tabs.list.iter().filter_map(|t| Some((t.id, t.view.clone()?))).collect();
        later(move || {
            let frames = views.iter().filter_map(|(id, v)| Some((*id, v.frame_id()?))).collect();
            env.processes_with_frames(move |list| post(Event::Sample(list, Some(frames))));
        });
    }

    pub fn sampled(&mut self, list: Vec<crate::web::ProcessInfo>, frames: Option<Vec<(u64, u32)>>) {
        let before = self.sample.total_mb();
        self.sample = Sample::take(list);
        self.peak_mb = self.peak_mb.max(self.sample.total_mb());
        if let Some(f) = frames {
            for t in &mut self.tabs.list {
                t.frame = f.iter().find(|x| x.0 == t.id && t.view.is_some()).map(|x| x.1);
                t.memory = t.frame.and_then(|f| self.sample.page_mb(f));
            }
            self.check_devtools();
        }
        self.enforce_budget();
        if self.sample.total_mb() != before || self.debug.is_some() {
            self.place_popups();
            self.redraw();
        }
    }

    /// One step towards the budget, then measure again. Never touches the live tab.
    pub fn enforce_budget(&mut self) {
        if !policy::over_budget(self.sample.total_mb(), self.settings.budget_mb) {
            return;
        }
        match policy::next_step(&self.tabs.candidates()) {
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

    /// The service worker of a closed page keeps its renderer for another 30 s. Stops them, once
    /// per round of unloads and only if such a renderer exists: the visible page's worker stops
    /// too and starts again when the page next needs it.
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
        if hard && self.seconds < self.purged_hard + 10 {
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

    pub fn save_session(&mut self) {
        if !self.settings.restore_tabs && !self.restart {
            return Session::forget();
        }
        // Empty tabs aren't saved, so they don't count for the place of the visible one either.
        let kept = |t: &&Tab| t.nav.current().is_some();
        let s = Session {
            resume: self.restart,
            active: self.tabs.list.iter().take_while(|t| t.id != self.tabs.active).filter(kept).count(),
            tabs: self.tabs.list.iter().filter(kept).map(Tab::save).collect(),
        };
        s.save();
    }

    /// Looks for an update, or restarts into the one that's in place.
    fn update_clicked(&mut self) {
        match self.update {
            Update::Ready(_) => {
                self.restart = true;
                self.begin_exit();
            }
            _ if self.update.busy() => {}
            _ => {
                self.update = Update::Checking;
                super::find_update();
                self.redraw();
            }
        }
    }

    pub fn save_all(&mut self) {
        let (r, max) = win::placement(self.main);
        if !self.fullscreen {
            self.settings.window = Some([r.left, r.top, r.right, r.bottom]);
            self.settings.maximized = max;
        }
        self.settings.save();
        self.save_session();
        self.history.dirty = true;
        self.history.save();
    }

    /// Captures the visible page like any tab that's left, then saves and quits.
    pub fn begin_exit(&mut self) {
        if std::mem::replace(&mut self.exiting, true) {
            return;
        }
        self.end_edit();
        win::set_timer(self.main, T_EXIT, 1500);
        if !self.capture_active_for_exit() {
            self.finish_exit();
        }
    }

    pub fn finish_exit(&mut self) {
        win::kill_timer(self.main, T_EXIT);
        self.save_all();
        for id in self.tabs.ids() {
            self.close_view(id);
        }
        if !self.settings.restore_tabs && !self.restart {
            cache::trim(&[]);
        }
        let main = self.main;
        later(move || win::destroy(main));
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
