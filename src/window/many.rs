//! Several windows in one Wisp, and tabs that move between them.
//!
//! Each window is an `App` of its own. What belongs to all of them, like the settings, the history
//! and Edge's environment, is handed to whichever window is working (`App::hand_over`), so there's
//! one of each and nothing has to be kept in step. A tab moves with its page: the page's window
//! gets a new parent, and nothing is loaded again.

use super::app::{App, Kind, Pop};
use super::{each, main_window, new_window, others, seat, with_app, with_window};
use super::{later, when_ready, POPUP};
use crate::app_info::options;
use crate::budget::policy::{self, Step};
use crate::ghost::cache;
use crate::storage::session::Session;
use crate::storage::settings::Layout;
use crate::tabs::state::State;
use crate::tabs::Tab;
use crate::ui::anim::Spring;
use crate::ui::chrome::{self, Closing, Look};
use crate::ui::{popups, win, Rect};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How far out of the row a tab has to be dragged to come off, and how close it goes back in.
const OFF: f32 = 24.0;
const ON: f32 = 4.0;
/// How much of the page at each side means "beside it".
const SIDE: f32 = 0.3;

/// What letting go of a tab does where it's being carried.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Over {
    /// Nothing: it stays where it was.
    Nothing,
    /// A window of its own.
    Window,
    /// Beside the page of this window, on the left or on the right.
    Left(HWND),
    Right(HWND),
    /// Among the tabs of this other window.
    Row(HWND),
}

impl Over {
    pub fn says(self) -> &'static str {
        match self {
            Over::Nothing => "",
            Over::Window => "New window",
            Over::Left(_) => "Open on the left",
            Over::Right(_) => "Open on the right",
            Over::Row(_) => "Move to this window",
        }
    }
}

/// The tinted half of the page where a carried tab would open. A plain see-through window, so it
/// needs no picture of its own.
pub struct Glow {
    pub hwnd: HWND,
    at: [Spring; 4],
    show: Spring,
}

pub enum Goal {
    New(RECT),
    /// Into this window, and there beside the page: on the right if true.
    Into(HWND, Option<bool>),
}

/// The settings changed in one window: the others follow.
pub fn follow(main: HWND) {
    others(main, App::follow);
}

/// Takes memory back, one step at a time, from whichever window has the oldest paused tab.
pub fn enforce() {
    let (mut all, mut over) = (Vec::new(), false);
    each(|a| {
        over = a.over_budget();
        all.extend(a.tabs.candidates());
    });
    if over {
        let step = policy::next_step(&all);
        let id = step.map(|s| match s {
            Step::Suspend(i) | Step::Unload(i) => i,
        });
        seat(main_window(), id).into_iter().for_each(|h| _ = with_window(h, |a| a.free_some(step)));
    }
}
pub fn unload_beyond_cap() {
    let mut all = Vec::new();
    each(|a| all.extend(a.tabs.candidates()));
    for id in policy::beyond_cap(&all) {
        seat(main_window(), Some(id)).into_iter().for_each(|h| _ = with_window(h, |a| a.unload(id)));
    }
}

/// Writes down the tabs of all windows.
pub fn save_session() {
    let (mut keep, mut resume, mut parts) = (false, false, Vec::new());
    each(|a| {
        (keep, resume) = (a.settings.restore_tabs || a.restart, a.restart);
        parts.push(a.session_part());
    });
    if !keep {
        return Session::forget();
    }
    parts.retain(|p| !p.tabs.is_empty());
    let mut parts = parts.into_iter();
    let first = parts.next().unwrap_or_default();
    Session { resume, more: parts.collect(), ..first }.save();
}
pub fn save_all() {
    with_window(main_window(), App::save_place);
    save_session();
}
pub fn trim_cache() {
    let mut ids = Vec::new();
    each(|a| ids.extend(a.tabs.ids()));
    cache::trim(&ids);
}

/// The other windows of last time.
pub fn open_saved(list: Vec<Session>) {
    for s in list {
        if let Some(h) = new_window(s.place) {
            with_window(h, |a| {
                a.appear(false);
                a.open_session(s);
            });
        }
    }
}
/// An empty window beside this one.
pub fn open_empty() {
    let Some((r, _)) = with_app(|a| win::placement(a.main)) else { return };
    let r = win::on_screen(RECT { left: r.left + 32, top: r.top + 32, right: r.right + 32, bottom: r.bottom + 32 });
    if let Some(h) = new_window(Some(([r.left, r.top, r.right, r.bottom], false))) {
        with_window(h, |a| {
            a.appear(true);
            a.new_tab(None, None, true);
        });
    }
}

/// Once every window has what it wanted from its pages: save, then let go of all of them.
pub fn finish() {
    let (mut ready, mut open) = (true, false);
    each(|a| {
        ready &= a.ready || a.gone;
        open |= !a.gone;
    });
    if ready && open {
        save_all();
        each(App::let_go);
    }
}

/// Moves a tab with its page to another window or into a new one.
pub fn move_tab(id: u64, goal: Goal) {
    let Some(from) = seat(main_window(), Some(id)) else { return };
    let sole = with_window(from, |a| a.tabs.list.len() == 1).unwrap_or(true);
    if let (true, Goal::New(r)) = (sole, &goal) {
        // It has a window of its own already.
        let r = *r;
        if !with_window(from, |a| a.maximized).unwrap_or(true) {
            win::set_pos(from, None, r, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        return;
    }
    // The window first: if there can't be one, the tab stays.
    let (to, beside) = match goal {
        Goal::New(r) => match new_window(Some(([r.left, r.top, r.right, r.bottom], false))) {
            Some(h) => {
                with_window(h, |a| a.appear(true));
                (h, None)
            }
            None => return,
        },
        Goal::Into(h, beside) => (h, beside),
    };
    let Some(t) = with_window(from, |a| a.give_away(id)).flatten() else { return };
    if let Some(h) = t.host {
        win::set_parent(h, to);
    }
    let mut t = Some(t);
    with_window(to, |a| t.take().into_iter().for_each(|t| a.adopt(t, beside)));
    if sole {
        with_window(from, App::close_window);
    }
    if !options().automation {
        win::set_foreground(to);
    }
    save_session();
}

/// Finds out what's under the tab that's being carried. A step of its own, because it may be
/// another window.
fn look_below() {
    let Some(Some((from, id, sole, p))) = with_app(|a| {
        let d = a.drag.as_ref()?;
        let p = win::to_screen(a.main, (d.at.0 * a.scale) as i32, (d.at.1 * a.scale) as i32);
        Some((a.main, d.id, a.tabs.list.len() == 1, p))
    }) else {
        return;
    };
    let below = window_below(from, p);
    let (over, area) = match below {
        Some(h) => with_window(h, |a| a.drop_spot(p, h == from, sole, id)).unwrap_or((Over::Nothing, None)),
        None => (Over::Window, None),
    };
    with_window(from, |a| a.carried(over, area));
}
/// Our window that's visible at this place of the screen.
fn window_below(from: HWND, p: POINT) -> Option<HWND> {
    let mut list = Vec::new();
    each(|a| list.push(a.main));
    if options().automation {
        // Behind everything else, so Windows wouldn't name it. The newest is in front.
        let inside = |h: &HWND| {
            let r = win::window_rect(*h);
            p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
        };
        return list.iter().rev().find(|h| **h != from && inside(h)).or_else(|| list.iter().find(|h| **h == from && inside(h))).copied();
    }
    let h = win::root_at(p);
    list.contains(&h).then_some(h)
}

impl App {
    /// Swaps what belongs to all windows with another one, which carries on with it.
    pub fn hand_over(&mut self, to: &mut App) {
        macro_rules! swap {
            ($($f:ident),*) => { $(std::mem::swap(&mut self.$f, &mut to.$f);)* };
        }
        swap!(runtime, settings, history, env, sample, peak_mb, shown_mb, downloads, extensions, ext_new, copied, signed_into, signing_off);
        swap!(download_news, upgrading, tracking, scheme, purge_at, purge_deep, rest_at, purged_hard, unloaded_at, workers_since);
        swap!(controllers_made, seconds, noisy_at, restart, update, script_result);
        std::mem::swap(&mut self.tabs.closed, &mut to.tabs.closed);
    }

    /// Saves the settings and tells the other windows.
    pub fn save_settings(&self) {
        self.settings.save();
        let main = self.main;
        later(move || follow(main));
    }
    pub fn laid(&self) -> (Layout, bool, bool, i32) {
        let s = &self.settings;
        (s.layout, s.sidebar_hidden, s.sidebar_folded, s.sidebar_width)
    }
    fn follow(&mut self) {
        if self.laid != self.laid() {
            let new = self.laid.0 != self.settings.layout;
            self.end_edit();
            self.close_peek();
            self.hide_card();
            self.held = None;
            if new {
                self.scroll.snap(0.0);
            }
            self.layout();
            self.show_active_tab();
            if self.tabs.current().is_some_and(Tab::blank) {
                self.start_edit();
            }
        }
        for i in self.tabs.ids() {
            let lite = self.tabs.get(i).is_some_and(|t| self.lite_for(t.url()));
            self.tabs.get_mut(i).into_iter().for_each(|t| t.lite = lite);
        }
        self.retheme();
        self.redraw();
    }

    /// This window's part of the session file. Empty tabs aren't saved, so they don't count for the
    /// place of the visible one either.
    fn session_part(&self) -> Session {
        let kept = |t: &&Tab| t.nav.current().is_some();
        let at = |id: u64| self.tabs.list.iter().filter(kept).position(|t| t.id == id);
        let (r, max) = if let (true, Some((_, r))) = (self.fullscreen, self.before_fullscreen) { (r, false) } else { win::placement(self.main) };
        Session {
            split: self.split.as_ref().filter(|s| s.keep.is_none()).and_then(|s| Some((at(s.left)?, at(s.right)?, s.ratio))),
            resume: false,
            active: self.tabs.list.iter().take_while(|t| t.id != self.tabs.active).filter(kept).count(),
            tabs: self.tabs.list.iter().filter(kept).map(Tab::save).collect(),
            place: Some(([r.left, r.top, r.right, r.bottom], max)),
            more: Vec::new(),
        }
    }

    /// Closes this window and its tabs while others stay open. Reopen brings the tabs back.
    pub fn close_window(&mut self) {
        if std::mem::replace(&mut self.gone, true) {
            return;
        }
        self.exiting = true;
        super::one_less();
        self.end_edit();
        self.end_drag();
        for (i, t) in self.tabs.list.iter().enumerate().filter(|t| !t.1.blank()) {
            self.tabs.closed.push((i, t.save()));
        }
        let extra = self.tabs.closed.len().saturating_sub(25);
        self.tabs.closed.drain(..extra);
        for id in self.tabs.ids() {
            self.close_view(id);
            cache::remove(id);
        }
        self.tabs.list.clear();
        let main = self.main;
        later(move || {
            win::show(main, SW_HIDE);
            save_session();
        });
        when_ready(move || win::destroy(main));
    }

    // ---- giving and taking a tab ----

    /// Takes a tab out with its page still running.
    fn give_away(&mut self, id: u64) -> Option<Tab> {
        self.hide_card();
        self.end_drag();
        if self.tabs.get(id)?.fullscreen {
            self.set_fullscreen(false);
        }
        if self.tabs.get(id)?.state == State::Reviving {
            // Half loaded: it starts again over there.
            self.close_view(id);
            self.tabs.get_mut(id)?.state = State::Ghost;
        }
        let look = Look::of(self.tabs.get(id)?, self.is_shown(id));
        self.leave_pair(id);
        let i = self.tabs.index(id)?;
        let mut t = self.tabs.list.remove(i);
        t.capture = None;
        let after = i.checked_sub(1).and_then(|i| self.tabs.list.get(i)).map(|t| t.id);
        self.closing.push(Closing { look, after, since: Instant::now() });
        if self.tabs.active == id {
            self.tabs.active = 0;
            self.end_edit();
            let next = self.recent(id).or_else(|| self.tabs.list.first().map(|t| t.id));
            next.into_iter().for_each(|n| self.activate(n));
        }
        self.show_active_tab();
        Some(t)
    }

    /// Takes in a tab from another window: as the visible one, or beside the visible page.
    fn adopt(&mut self, mut t: Tab, beside: Option<bool>) {
        let id = t.id;
        if t.state == State::Live {
            // It ran all the time. To this window it's one that did so in the background.
            t.state = State::WarmAudio;
        }
        self.held = None;
        self.tabs.insert(t, None);
        match beside {
            Some(right) if self.tabs.get(self.tabs.active).is_some() => self.split_on(id, right),
            _ => self.activate(id),
        }
        self.send_grip(id);
        self.tell_moved();
        self.redraw();
    }

    /// The tab that was looked at last before this one.
    pub fn recent(&self, not: u64) -> Option<u64> {
        self.tabs.list.iter().filter(|t| t.id != not).max_by_key(|t| t.last_used).map(|t| t.id)
    }

    // ---- carrying a tab ----

    /// The pointer moved with a tab: is it still in its row, or being carried away?
    /// Returns whether it's off.
    pub fn carry(&mut self) -> bool {
        let Some(d) = &self.drag else { return false };
        let (id, (x, y), was) = (d.id, d.at, d.out.is_some());
        let far = if was { ON } else { OFF };
        let (w, h) = self.size();
        let gone = x < -far || y < -far || x > w + far || y > h + far;
        let off = gone
            || match self.settings.layout {
                Layout::Top => y > chrome::STRIP + far,
                Layout::Side => x > if self.peek.is_some() { self.side_width() } else { self.page.x } + far,
            };
        match (was, off) {
            (false, true) => self.lift(id),
            (true, false) => {
                self.lay_down();
                self.activate(id);
            }
            _ => {}
        }
        if off {
            later(look_below);
        }
        off
    }
    /// It comes off the row. The page shows what it would open beside: where the user was before
    /// taking the tab.
    fn lift(&mut self, id: u64) {
        if let Some(d) = &mut self.drag {
            d.out = Some(Over::Nothing);
        }
        if self.tabs.active == id && self.split_shown().is_none() {
            let was = self.press.as_ref().map(|p| p.was).filter(|w| *w != id && self.tabs.get(*w).is_some());
            was.or_else(|| self.recent(id)).into_iter().for_each(|b| self.activate(b));
        }
        let p = self.pop(Kind::Carry);
        let h = p.hwnd;
        self.carry = Some(p);
        self.place_carry();
        self.show_pop(h, false, None);
    }
    fn place_carry(&mut self) {
        let Some(d) = &self.drag else { return };
        let r = Rect::new(d.at.0 - 22.0, d.at.1 - 16.0, popups::CARRY.0, popups::CARRY.1);
        // All of it stays on the screen, also with the pointer at the edge.
        let at = r.px(self.scale);
        let o = win::to_screen(self.main, 0, 0);
        let on = win::on_screen(RECT { left: at.left + o.x, top: at.top + o.y, right: at.right + o.x, bottom: at.bottom + o.y });
        let r = Rect { x: (on.left - o.x) as f32 / self.scale, y: (on.top - o.y) as f32 / self.scale, ..r };
        if let Some(p) = &mut self.carry {
            p.rect = r;
            Pop::redraw(p);
        }
        self.kick();
    }
    /// The picture and the tint go; the tab stays with the pointer or falls back into its place.
    fn lay_down(&mut self) {
        if let Some(d) = &mut self.drag {
            d.out = None;
        }
        self.carry.take().into_iter().for_each(|p| self.send_off(p));
        self.glow_at(None);
        self.redraw();
    }
    pub fn end_drag(&mut self) {
        if self.drag.as_ref().is_some_and(|d| d.out.is_some()) {
            self.lay_down();
        }
        (self.drag, self.press) = (None, None);
    }

    /// What dropping a tab at this place of the screen would do, and the part of it to tint.
    fn drop_spot(&self, p: POINT, own: bool, sole: bool, id: u64) -> (Over, Option<RECT>) {
        let p = win::to_client(self.main, p.x, p.y);
        let r = self.page_px();
        if p.x < r.left || p.y < r.top {
            return (if own { Over::Nothing } else { Over::Row(self.main) }, None);
        }
        let alone = own && (sole || self.tabs.active == id && self.split_shown().is_none());
        let x = (p.x - r.left) as f32 / (r.right - r.left).max(1) as f32;
        let right = x > 1.0 - SIDE;
        if alone || self.fullscreen {
            return (Over::Nothing, None);
        }
        if x >= SIDE && !right {
            return (Over::Window, None);
        }
        let mut half = if self.split_shown().is_some() { self.pane_px(usize::from(right)) } else { r };
        if self.split_shown().is_none() {
            let mid = (r.left + r.right) / 2;
            half = if right { RECT { left: mid, ..r } } else { RECT { right: mid, ..r } };
        }
        let o = win::to_screen(self.main, 0, 0);
        let half = RECT { left: half.left + o.x, top: half.top + o.y, right: half.right + o.x, bottom: half.bottom + o.y };
        (if right { Over::Right(self.main) } else { Over::Left(self.main) }, Some(half))
    }
    fn carried(&mut self, over: Over, area: Option<RECT>) {
        let Some(d) = self.drag.as_mut().filter(|d| d.out.is_some()) else { return };
        d.out = Some(over);
        self.glow_at(area);
        self.place_carry();
    }

    /// Let go: returns whether the tab was carried somewhere.
    pub fn drop_carried(&mut self) -> bool {
        let Some((d, over)) = self.drag.as_ref().and_then(|d| Some((d, d.out?))) else { return false };
        let (id, main) = (d.id, self.main);
        let p = win::to_screen(main, (d.at.0 * self.scale) as i32, (d.at.1 * self.scale) as i32);
        let (r, _) = win::placement(main);
        let (left, top) = (p.x - ((d.grab.0 + 16.0) * self.scale) as i32, p.y - (20.0 * self.scale) as i32);
        let r = win::on_screen(RECT { left, top, right: left + r.right - r.left, bottom: top + r.bottom - r.top });
        self.lay_down();
        self.drag = None;
        match over {
            Over::Nothing => self.activate(id),
            Over::Left(h) | Over::Right(h) if h == main => self.split_on(id, matches!(over, Over::Right(_))),
            Over::Left(h) | Over::Right(h) => later(move || move_tab(id, Goal::Into(h, Some(matches!(over, Over::Right(_)))))),
            Over::Row(h) => later(move || move_tab(id, Goal::Into(h, None))),
            Over::Window => later(move || move_tab(id, Goal::New(r))),
        }
        true
    }
    /// "Move to a new window" from the menu.
    pub fn own_window(&mut self, id: u64) {
        let (r, _) = win::placement(self.main);
        let r = win::on_screen(RECT { left: r.left + 32, top: r.top + 32, right: r.right + 32, bottom: r.bottom + 32 });
        later(move || move_tab(id, Goal::New(r)));
    }

    // ---- the tint ----

    fn glow_at(&mut self, area: Option<RECT>) {
        let Some(r) = area else {
            self.glow.iter_mut().for_each(|g| g.show.go(0.0));
            return self.kick();
        };
        let to = [r.left, r.top, r.right, r.bottom].map(|v| v as f32);
        let g = self.glow.get_or_insert_with(|| {
            let ex = WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
            Glow { hwnd: win::create(POPUP, "", WS_POPUP, ex, r, Some(self.main)), at: to.map(|v| Spring::length(v).speed(24.0)), show: Spring::part(0.0).speed(24.0) }
        });
        for (s, v) in g.at.iter_mut().zip(to) {
            // From one side to the other it glides; out of nothing it's there at once.
            if g.show.x == 0.0 {
                s.snap(v);
            }
            s.go(v);
        }
        g.show.go(1.0);
        self.kick();
    }
    pub fn step_glow(&mut self, dt: f32) -> bool {
        let below = self.carry.as_ref().map(|p| p.hwnd);
        let Some(g) = &mut self.glow else { return false };
        let moved = g.at.iter_mut().fold(false, |m, s| s.step(dt) | m) | g.show.step(dt);
        if !moved && g.show.x > 0.0 {
            return false;
        }
        let (h, a, [l, t, r, b]) = (g.hwnd, (g.show.x * 70.0) as u8, g.at.map(|s| s.x.round() as i32));
        if g.show.x == 0.0 && g.show.done() {
            self.glow = None;
            later(move || win::destroy(h));
            return false;
        }
        later(move || {
            win::set_alpha(h, a);
            // Under the tab that's carried.
            let z = if below.is_some() { SWP_NOACTIVATE } else { SWP_NOACTIVATE | SWP_NOZORDER };
            win::set_pos(h, below, RECT { left: l, top: t, right: r, bottom: b }, z | SWP_SHOWWINDOW);
        });
        moved
    }
    pub fn paint_glow(&self, h: HWND) -> bool {
        let on = self.glow.as_ref().is_some_and(|g| g.hwnd == h);
        if on {
            let c = self.theme.accent.0;
            win::paint(h, |dc| win::fill(WPARAM(dc.0 as usize), win::client(h), c));
        }
        on
    }
}

/// For callbacks that only know a tab.
pub fn with_tab<R>(id: u64, f: impl FnOnce(&mut App) -> R) -> Option<R> {
    with_window(seat(main_window(), Some(id))?, f)
}
