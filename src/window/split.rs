//! Which tabs are on screen, and where: one, or two side by side.
//!
//! Two tabs that share the screen stay a pair. Looking at a third tab puts both to rest like any
//! other tab that's left, and going back to either brings both back.

use super::app::App;
use super::later;
use crate::ui::anim::Spring;
use crate::ui::stage::Stage;
use crate::ui::win;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};

/// The gap between the two pages, which is also what's dragged.
const GAP: f32 = 6.0;

pub struct Split {
    pub left: u64,
    pub right: u64,
    /// How much of the width the left page has.
    pub ratio: f32,
    /// Where the gap is right now, from 0 to 1.
    pub at: Spring,
    /// On its way to a single page: the tab that stays.
    pub keep: Option<u64>,
    /// On its way in, the right page slides off the left one.
    pub uncovers: bool,
}

impl Split {
    pub fn new(left: u64, right: u64, ratio: f32) -> Split {
        Split { left, right, ratio, at: Spring::part(ratio).speed(24.0), keep: None, uncovers: false }
    }
    pub fn has(&self, id: u64) -> bool {
        self.left == id || self.right == id
    }
    pub fn other(&self, id: u64) -> u64 {
        if self.left == id { self.right } else { self.left }
    }
}

impl App {
    /// The pair, if it's what's on screen.
    pub fn split_shown(&self) -> Option<&Split> {
        self.split.as_ref().filter(|s| s.has(self.tabs.active))
    }
    /// The tabs on screen, from left to right.
    pub fn shown(&self) -> Vec<u64> {
        match self.split_shown() {
            Some(s) => [s.left, s.right].into_iter().filter(|i| *i != 0).collect(),
            None => vec![self.tabs.active],
        }
    }
    pub fn is_shown(&self, id: u64) -> bool {
        id == self.tabs.active || self.split_shown().is_some_and(|s| s.has(id))
    }
    /// 0 for the left or only page, 1 for the right one.
    pub fn pane(&self, id: u64) -> usize {
        usize::from(self.split_shown().is_some_and(|s| s.right == id))
    }
    pub fn stage(&self) -> &Stage {
        &self.stages[self.pane(self.tabs.active)]
    }
    pub fn is_stage(&self, h: HWND) -> bool {
        self.stages.iter().any(|s| s.hwnd == h)
    }

    /// Where a page is right now, in pixels. While the gap moves on its own, a page that grows
    /// already has its final size, so that it's laid out only once.
    pub fn pane_px(&self, pane: usize) -> RECT {
        let all = self.page_px();
        let Some(s) = self.split_shown() else { return all };
        let w = (all.right - all.left) as f32;
        if self.fullscreen {
            let there = pane == self.pane(self.tabs.active);
            return if there { all } else { RECT { left: all.right, right: all.right + w as i32 / 2, ..all } };
        }
        let half = GAP * self.scale / 2.0;
        let cut = |x: f32| (w * x).round();
        let moving = !s.at.done();
        if pane == 0 {
            let width = if moving && !s.uncovers { w } else { cut(s.ratio) - half.round() };
            return RECT { right: all.left + width as i32, ..all };
        }
        // The gap closes on the way to the left edge.
        let from = cut(s.at.x) + (half * (s.at.x / s.ratio).min(1.0)).round();
        let width = if moving && (s.at.to == 0.0 || s.uncovers) { w } else { w - cut(s.ratio) - half.round() };
        let left = all.left + from as i32;
        RECT { left, right: if moving { left + width as i32 } else { all.right.max(left) }, ..all }
    }
    pub fn tab_px(&self, id: u64) -> RECT {
        let r = self.pane_px(self.pane(id));
        RECT { top: if self.below_strip(id) { self.grip().min(r.bottom) } else { r.top }, ..r }
    }
    /// A Lite page runs no scripts, so it can't tell when its top is dragged. It starts below a
    /// strip of the frame instead.
    fn below_strip(&self, id: u64) -> bool {
        self.grip() > 0 && self.tabs.get(id).is_some_and(|t| t.lite && !t.blank())
    }
    /// That strip, in pixels.
    pub fn strip_px(&self) -> RECT {
        let on = self.shown().iter().any(|i| self.below_strip(*i));
        let r = self.page_px();
        if on { RECT { bottom: self.grip(), ..r } } else { RECT::default() }
    }

    /// The gap between the pages.
    pub fn divider_px(&self) -> RECT {
        if self.split_shown().is_none() || self.fullscreen {
            return RECT::default();
        }
        let r = self.pane_px(1);
        RECT { left: r.left - (GAP * self.scale).round() as i32, right: r.left, ..r }
    }
    pub fn on_divider(&self, h: HWND, x: i32) -> bool {
        let r = self.divider_px();
        h == self.main && r.right > r.left && x >= r.left - 1 && x < r.right + 1
    }

    /// Opens a tab beside the visible page, on the chosen side. Of two pages, the one on the other
    /// side stays.
    pub fn split_on(&mut self, id: u64, right: bool) {
        if self.fullscreen || self.tabs.get(id).is_none() {
            return;
        }
        if let Some(s) = self.split_shown().filter(|s| s.keep.is_none()) {
            if s.has(id) {
                if (s.right == id) != right {
                    self.swap_sides();
                }
                return self.activate(id);
            }
            let stay = if right { s.left } else { s.right };
            self.split.iter_mut().for_each(|s| s.keep = Some(stay));
            self.finish_split();
        }
        if right {
            return self.split_with(id);
        }
        let base = self.tabs.active;
        self.split_with(id);
        if base == id || self.split_shown().is_none() {
            return;
        }
        // The page that was there makes way to the right and shows the new one underneath.
        self.swap_sides();
        if let Some(s) = &mut self.split {
            (s.uncovers, s.ratio) = (true, 0.5);
            s.at.snap(0.0);
            s.at.go(0.5);
        }
        self.place_page(true);
        let stage = self.stages[1].hwnd;
        let host = self.tabs.get(base).and_then(|t| t.host);
        later(move || {
            let up = |h| win::set_pos(h, Some(HWND_TOP), RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            host.into_iter().for_each(up);
            up(stage);
        });
        self.kick();
    }
    fn swap_sides(&mut self) {
        let Some(s) = &mut self.split else { return };
        std::mem::swap(&mut s.left, &mut s.right);
        s.ratio = 1.0 - s.ratio;
        s.at.snap(s.ratio);
        self.stages.swap(0, 1);
        self.place_page(true);
        self.place_edit();
        self.redraw();
    }

    /// Opens a tab beside the visible one.
    pub fn split_with(&mut self, id: u64) {
        let active = self.tabs.active;
        if self.split_shown().is_some() {
            self.finish_split();
        }
        let active = if self.tabs.get(active).is_some() { active } else { self.tabs.active };
        if id == active || self.tabs.get(id).is_none() || self.fullscreen {
            return;
        }
        let mut s = Split::new(active, id, 0.5);
        s.at.snap(1.0);
        s.at.go(0.5);
        self.split = Some(s);
        self.tabs.touch(id);
        self.show_tab(id);
        self.activate(id);
        self.unload_beyond_cap();
        self.place_page(true);
        self.show_active_tab();
        self.kick();
    }

    /// Back to one page, `keep`. The other glides out of the window and rests like any tab.
    pub fn end_split(&mut self, keep: u64) {
        if self.split_shown().is_none() {
            // Not on screen: it only stops being a pair.
            self.split = None;
            return self.redraw();
        }
        if let Some(s) = &mut self.split {
            (s.keep, s.uncovers) = (Some(keep), false);
            s.at.go(if s.left == keep { 1.0 } else { 0.0 });
        }
        if self.tabs.active != keep {
            self.activate(keep);
        }
        self.place_page(true);
        self.kick();
    }

    /// The one that goes is out of sight, or something else needs the place at once.
    pub fn finish_split(&mut self) {
        let Some(keep) = self.split_shown().map(|s| s.keep.unwrap_or(self.tabs.active)) else { return };
        let Some(s) = self.split.take() else { return };
        if s.right == keep {
            self.stages.swap(0, 1);
        }
        self.tabs.active = keep;
        self.hide_stage(1);
        self.leave(s.other(keep));
        self.unload_beyond_cap();
        self.place_page(true);
        self.place_edit();
        self.redraw();
    }

    /// Moves the gap on by a frame. Returns whether it moved.
    pub fn step_split(&mut self, dt: f32) -> bool {
        if let Some(x) = self.divider_to.take() {
            let r = self.page;
            if let Some(s) = self.split.as_mut().filter(|s| s.keep.is_none()) {
                s.ratio = ((x - r.x) / r.w.max(1.0)).clamp(0.2, 0.8);
                s.at.snap(s.ratio);
            }
            self.place_page(true);
            self.place_edit();
            return true;
        }
        let Some(s) = &mut self.split else { return false };
        if !s.at.step(dt) {
            // Ended before it had begun: there's nothing left to move.
            if s.keep.is_some() {
                self.finish_split();
            }
            return false;
        }
        let (done, ending) = (s.at.done(), s.keep.is_some());
        match (done, ending) {
            (true, true) => self.finish_split(),
            (true, false) => {
                self.split.iter_mut().for_each(|s| s.uncovers = false);
                self.place_page(true);
                self.place_edit();
            }
            _ => self.place_page(false),
        }
        true
    }
    pub fn split_still(&self) -> bool {
        self.split_shown().is_none_or(|s| s.at.done())
    }

    /// The other of the two pages was clicked.
    pub fn page_focused(&mut self, id: u64) {
        if self.menu_open || id == self.tabs.active || !self.is_shown(id) || self.split.as_ref().is_some_and(|s| s.keep.is_some()) {
            return;
        }
        self.page_took_focus = true;
        self.activate(id);
        self.page_took_focus = false;
    }

    /// The split command: a second page beside this one, or back to one.
    pub fn toggle_split(&mut self) {
        let id = self.tabs.active;
        match self.split_shown() {
            Some(s) if s.keep.is_none() => self.end_split(id),
            Some(_) => {}
            None => {
                let new = self.add_blank(Some(id));
                self.split_with(new);
            }
        }
    }

    /// Puts a page's window and its stage to `r`, with the hole for the window's buttons.
    pub fn put(&self, h: HWND, r: RECT, flags: windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS, top: bool) {
        let hole = self.hole(r);
        later(move || {
            win::cut(h, r, hole);
            win::set_pos(h, top.then_some(windows::Win32::UI::WindowsAndMessaging::HWND_TOP), r, flags);
        });
    }
}
