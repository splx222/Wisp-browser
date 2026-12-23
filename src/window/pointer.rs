//! Mouse, keyboard and the address field.

use super::app::{App, Press, T_CARD, T_PEEK};
use super::keys::{self, Action, Mods};
use super::{later, with_app};
use crate::app_info;
use crate::ui::chrome::{self, Drag, Face};
use crate::ui::{hit, popups, win, Act, Role};
use crate::storage::settings::{Layout, Sidebar, SIDEBAR_WIDTH};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Mouse messages of every Wisp window.
pub fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
    let done = Some(LRESULT(0));
    // Caption buttons report as non-client, in screen coordinates.
    let on_button = matches!(w.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE);
    match m {
        WM_MOUSEMOVE => {
            with_app(|a| a.pointer_moved(h, x, y))?;
            done
        }
        WM_NCMOUSEMOVE => {
            let p = win::to_client(h, x, y);
            with_app(|a| {
                a.hover_corner(h, p.x, p.y);
                a.hover_at(h, p.x, p.y);
                a.over_strip(h, p.x, p.y);
                win::track_leave(h, true);
                // Overshooting the hidden sidebar's edge lands on the window's border.
                if w.0 as u32 == HTLEFT {
                    a.edge_touched();
                }
            })?;
            None
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            with_app(|a| a.pointer_left(h))?;
            done
        }
        WM_NCLBUTTONDOWN if w.0 as u32 == HTLEFT => {
            // Resizing the window, not calling the sidebar.
            with_app(|a| win::kill_timer(a.main, T_PEEK))?;
            None
        }
        WM_LBUTTONDBLCLK if with_app(|a| a.reset_edge(h, x, y))? => done,
        WM_CAPTURECHANGED => {
            with_app(|a| a.capture_lost(h))?;
            done
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            with_app(|a| a.pressed(h, x, y))?;
            done
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_button => done,
        WM_NCLBUTTONUP if on_button => {
            let act = match w.0 as u32 {
                HTMINBUTTON => Act::Minimize,
                HTMAXBUTTON => Act::Maximize,
                _ => Act::CloseWindow,
            };
            with_app(|a| a.act(act, h))?;
            done
        }
        WM_LBUTTONUP => {
            with_app(|a| a.released(h, x, y))?;
            done
        }
        WM_MBUTTONUP => {
            with_app(|a| {
                if let Some(Act::Tab(id) | Act::CloseTab(id)) = a.under(h, x, y) {
                    a.close_under_pointer(id);
                }
            })?;
            done
        }
        WM_RBUTTONUP => {
            let p = win::to_screen(h, x, y);
            with_app(|a| match a.under(h, x, y) {
                Some(Act::Tab(id) | Act::CloseTab(id)) => a.tab_menu(id, p),
                Some(Act::NewTab) => a.new_tab_menu(p),
                _ if h == a.main || h == a.edge || a.is_peek(h) => a.window_menu(p),
                _ => {}
            })?;
            done
        }
        WM_NCRBUTTONUP if w.0 as u32 == HTCAPTION => {
            with_app(|a| a.window_menu(windows::Win32::Foundation::POINT { x, y }))?;
            done
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let d = (w.0 >> 16 & 0xffff) as i16 as f32 / 120.0;
            with_app(|a| a.wheel(h, if m == WM_MOUSEHWHEEL { -d } else { d }))?;
            done
        }
        WM_SETCURSOR => {
            let edge = with_app(|a| matches!(a.hover, Some((_, Act::Edge | Act::Divider))) || a.press.as_ref().is_some_and(|p| matches!(p.act, Act::Edge | Act::Divider)))?;
            edge.then(|| {
                win::set_size_cursor();
                LRESULT(1)
            })
        }
        _ => None,
    }
}

impl App {
    pub fn under(&self, h: HWND, x: i32, y: i32) -> Option<Act> {
        hit(self.nodes(h), x as f32 / self.scale, y as f32 / self.scale)
    }

    /// What can be dragged there without being a button.
    fn grabbable(&self, h: HWND, x: i32) -> Option<Act> {
        if self.on_edge(h, x) {
            Some(Act::Edge)
        } else {
            self.on_divider(h, x).then_some(Act::Divider)
        }
    }
    /// The pointer is on the frame: above an empty tab that's the strip that moves the window.
    fn over_strip(&mut self, h: HWND, x: i32, y: i32) {
        let r = self.page_px();
        let on = h == self.main && x >= r.left && (y as f32) < chrome::GRIP * self.scale && self.under(h, x, y).is_none();
        self.strip_hover(on);
    }

    /// The sidebar edge isn't a button, so `hit` skips it; it only counts for dragging.
    fn on_edge(&self, h: HWND, x: i32) -> bool {
        let there = h == self.main && self.settings.layout == Layout::Side && !self.settings.sidebar_hidden && !self.fullscreen;
        (there || self.is_peek(h)) && (x as f32 / self.scale - self.shape_in(h).w).abs() < 5.0
    }

    /// Screen point to a hit-test code for the custom frame.
    pub fn nc_hit(&self, x: i32, y: i32) -> u32 {
        let p = win::to_client(self.main, x, y);
        let (cx, cy) = (p.x as f32 / self.scale, p.y as f32 / self.scale);
        let c = win::client(self.main);
        if self.fullscreen {
            return HTCLIENT;
        }
        if cy < 5.0 && !self.maximized {
            return match p.x {
                x if x < 12 => HTTOPLEFT,
                x if x > c.right - 12 => HTTOPRIGHT,
                _ => HTTOP,
            };
        }
        match self.under(self.main, p.x, p.y) {
            Some(Act::Minimize) => HTMINBUTTON,
            Some(Act::Maximize) => HTMAXBUTTON,
            Some(Act::CloseWindow) => HTCLOSE,
            Some(_) => HTCLIENT,
            None if self.grabbable(self.main, p.x).is_some() => HTCLIENT,
            None => {
                let s = self.shape_in(self.main);
                let caption = match s.face {
                    Face::Top => cy < chrome::STRIP,
                    Face::Side => cy < chrome::GRIP || (cx < s.w && s.fold > 0.0),
                };
                if caption {
                    HTCAPTION
                } else {
                    HTCLIENT
                }
            }
        }
    }

    /// Things moved, so the resting pointer may be over something else.
    pub fn hover_again(&mut self) {
        if let (Some((h, x, y)), None) = (self.pointer, &self.press) {
            self.hover_at(h, x, y);
        }
    }

    /// Only for a pointer that really moves there, not for one that things move under.
    pub fn hover_corner(&mut self, h: HWND, x: i32, y: i32) {
        let p = win::to_screen(h, x, y);
        let p = win::to_client(self.main, p.x, p.y);
        self.near_corner(p.x as f32 / self.scale, p.y as f32 / self.scale);
    }

    pub fn hover_at(&mut self, h: HWND, x: i32, y: i32) {
        self.pointer = Some((h, x, y));
        let now = self.under(h, x, y).or_else(|| self.grabbable(h, x)).map(|a| (h, a));
        let (cx, cy) = (x as f32 / self.scale, y as f32 / self.scale);
        let peek = self.is_peek(h);
        let side = self.settings.layout == Layout::Side && ((h == self.main && cx < self.page.x) || peek);
        let hot = match self.settings.layout {
            Layout::Top => h == self.main && cy < chrome::STRIP,
            Layout::Side => (h == self.main && cx < self.page.x && cy > 76.0) || (peek && cy > 76.0),
        };
        if !hot && self.held.take().is_some() {
            self.redraw();
        }
        if now != self.hover || hot != self.hot_tabs || side != self.hot_side {
            self.hot_side = side;
            let same_tab = matches!((now, self.hover), (Some((_, Act::Tab(a))), Some((_, Act::Tab(b)))) if a == b);
            if !same_tab {
                self.hide_card();
                if now.is_some() {
                    // Going from one to the next, the tooltip comes along.
                    let soon = self.card_left.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                    win::set_timer(self.main, T_CARD, if soon { 120 } else { 500 });
                }
            }
            let gap = |h: Option<(HWND, Act)>| matches!(h, Some((_, Act::Divider)));
            if gap(now) != gap(self.hover) {
                win::invalidate(self.main, Some(self.divider_px()));
            }
            self.hover = now;
            self.hot_tabs = hot;
            if self.is_stage(h) {
                win::invalidate(h, None);
            }
            self.redraw();
        }
        // Resting on the folded column opens it.
        let icons = self.settings.layout == Layout::Side && self.settings.sidebar() == Sidebar::Icons;
        if h == self.main && icons && self.peek.is_none() && cx < chrome::FOLDED && cy > 40.0 && now != Some((h, Act::Edge)) {
            win::set_timer(self.main, T_PEEK, 180);
        }
    }

    fn pointer_moved(&mut self, h: HWND, x: i32, y: i32) {
        win::track_leave(h, false);
        if h == self.edge {
            return self.edge_touched();
        }
        if self.press.is_none() {
            self.hover_corner(h, x, y);
        }
        if h == self.corner {
            return;
        }
        let (cx, cy) = (x as f32 / self.scale, y as f32 / self.scale);
        self.pointer = Some((h, x, y));
        let Some(p) = &mut self.press else { return self.hover_at(h, x, y) };
        if p.hwnd != h {
            return;
        }
        let moved = (cx - p.x).abs() + (cy - p.y).abs() > 6.0;
        p.dragging |= moved;
        match (p.act, p.dragging) {
            (Act::Edge, _) => {
                // Once per frame is enough; the mouse reports far more often.
                self.edge_to = Some(cx - p.grab.0);
                self.kick();
            }
            (Act::Divider, _) => {
                self.divider_to = Some(cx - p.grab.0);
                self.kick();
            }
            (Act::Tab(id), true) => {
                let grab = p.grab;
                self.drag_tab(id, grab, (cx, cy));
            }
            _ => {}
        }
    }

    /// Along its row a tab takes the place it's over; pulled out of it, it's carried away.
    pub fn drag_tab(&mut self, id: u64, grab: (f32, f32), at: (f32, f32)) {
        self.hide_card();
        let out = self.drag.as_ref().and_then(|d| d.out);
        self.drag = Some(Drag { id, grab, at, out });
        if !self.carry() {
            self.drag_to_slot();
        }
        self.redraw();
        self.kick();
    }

    /// Gives the dragged tab the place it's over; the others make room.
    pub fn drag_to_slot(&mut self) {
        let Some(d) = &self.drag else { return };
        let (id, to) = (d.id, chrome::drop_index(self, self.shape(), d));
        to.into_iter().for_each(|i| _ = self.tabs.move_to(id, i));
    }

    /// Something else took the mouse, e.g. another program came to the front.
    fn capture_lost(&mut self, h: HWND) {
        if self.press.as_ref().is_some_and(|p| p.hwnd == h) {
            self.end_drag();
            self.redraw();
        }
    }

    /// Closes a tab with the mouse. The others keep their width until the pointer leaves, so the
    /// next close button comes to rest under it.
    fn close_under_pointer(&mut self, id: u64) {
        if self.settings.layout == Layout::Top {
            self.held = Some(chrome::tab_width(self, self.shape()));
        }
        self.close_tab(id);
    }

    /// A double click on the sidebar's edge gives it back its usual width.
    fn reset_edge(&mut self, h: HWND, x: i32, y: i32) -> bool {
        let free = self.under(h, x, y).is_none();
        if let (true, true, Some(s)) = (free, self.on_divider(h, x), &mut self.split) {
            s.ratio = 0.5;
            s.at.go(0.5);
            self.place_page(true);
            self.kick();
            return true;
        }
        let on = free && self.on_edge(h, x);
        if on {
            self.settings.sidebar_width = SIDEBAR_WIDTH;
            self.settings.sidebar_folded &= self.is_peek(h);
            self.save_settings();
            self.layout();
        }
        on
    }

    fn pointer_left(&mut self, h: HWND) {
        if h == self.edge {
            self.edge_armed = true;
            return;
        }
        if self.pointer.is_some_and(|p| p.0 == h) {
            self.pointer = None;
        }
        if h == self.main {
            self.strip_hover(false);
        }
        if self.hover.is_none_or(|x| x.0 == h) {
            if matches!(self.hover, Some((_, Act::Divider))) {
                win::invalidate(self.main, Some(self.divider_px()));
            }
            self.hover = None;
            self.hot_tabs = false;
            self.hot_side = false;
            self.held = None;
            self.hide_card();
            if self.is_stage(h) {
                win::invalidate(h, None);
            }
            self.redraw();
        }
    }

    fn pressed(&mut self, h: HWND, x: i32, y: i32) {
        self.hide_card();
        let (cx, cy) = (x as f32 / self.scale, y as f32 / self.scale);
        if h == self.edge {
            self.edge_armed = true;
            return self.open_peek();
        }
        if self.is_peek(h) && !app_info::options().automation && !win::is_active(self.main) {
            // The sidebar doesn't take the focus itself; bring the window along.
            let main = self.main;
            later(move || win::set_foreground(main));
        }
        // The other one of two pages, while a stage covers it.
        if let Some(id) = self.stages.iter().position(|s| s.hwnd == h).and_then(|i| self.shown().get(i).copied()) {
            self.page_focused(id);
        }
        let Some(act) = self.under(h, x, y).or_else(|| self.grabbable(h, x)) else {
            // An empty spot at the top of the peeking sidebar or a panel moves the window, like the
            // caption does.
            let main = self.main;
            let top = self.panel_tops() && self.panel.as_ref().is_some_and(|p| p.hwnd == h);
            if (self.is_peek(h) && cy < 36.0) || (top && cy < chrome::GRIP) {
                later(move || super::drag_window(main, HTCAPTION));
            } else if self.editing && !self.home {
                self.end_edit();
            }
            return;
        };
        // Where on the thing it was grabbed, so dragging starts without a jump.
        let grab = match act {
            Act::Edge => (cx - self.shape_in(h).w, 0.0),
            Act::Divider => (cx - self.page.x - self.page.w * self.split.as_ref().map_or(0.5, |s| s.ratio), 0.0),
            _ => self.nodes(h).iter().find(|n| n.act == act).map_or((0.0, 0.0), |n| (cx - n.rect.x, cy - n.rect.y)),
        };
        self.press = Some(Press { hwnd: h, act, x: cx, y: cy, grab, dragging: false, was: self.tabs.active });
        later(move || win::capture_mouse(Some(h)));
        // Tabs switch on press, like in every browser; everything else acts on release.
        if let (Act::Tab(id), false) = (act, self.finder.is_some()) {
            self.activate(id);
        }
    }

    fn released(&mut self, h: HWND, x: i32, y: i32) {
        later(|| win::capture_mouse(None));
        let Some(p) = self.press.take() else { return };
        if self.drop_carried() || self.drag.take().is_some() {
            // It glides from the pointer into its place.
            self.redraw();
            self.kick();
        }
        let same = p.hwnd == h && self.under(h, x, y) == Some(p.act);
        match p.act {
            Act::Edge => {
                self.save_settings();
                self.hover_at(h, x, y);
            }
            Act::Divider => {
                self.hover_at(h, x, y);
                win::invalidate(self.main, Some(self.divider_px()));
            }
            Act::CloseTab(id) if same => self.close_under_pointer(id),
            Act::Tab(_) if self.finder.is_none() => {}
            a if same && !p.dragging => self.act(a, h),
            _ => {}
        }
    }

    fn wheel(&mut self, h: HWND, d: f32) {
        if let Some(p) = self.panel.as_mut().filter(|p| p.hwnd == h) {
            p.scroll.go((p.scroll.to - d * 80.0).clamp(0.0, (p.content - p.rect.h).max(0.0)));
            self.kick();
        } else if h == self.main || self.is_peek(h) {
            let to = chrome::clamp_scroll(self, self.shape_in(h), self.scroll.to - d * 80.0, None);
            self.scroll.go(to);
            self.hide_card();
            self.kick();
        }
    }

    // ---- keyboard ----

    /// Sees every key pressed in Wisp's own windows. Returns whether it was used.
    pub fn key(&mut self, h: HWND, vk: u16) -> bool {
        let m = Mods::now();
        let k = VIRTUAL_KEY(vk);
        if h == self.edit && self.editing && self.field_key(k, m) {
            return true;
        }
        if h == self.finder_edit && self.finder.is_some() && self.finder_key(k) {
            return true;
        }
        if (h == self.edit || h == self.finder_edit) && k == VK_BACK && m.ctrl {
            delete_word(h);
            return true;
        }
        if [&self.panel, &self.exts].into_iter().flatten().any(|p| p.hwnd == h) && self.panel_key(h, k, m) {
            return true;
        }
        if k == VK_ESCAPE && (self.drag.is_some() || self.has_panel() || self.editing) {
            self.action(Action::Escape);
            return true;
        }
        match keys::shortcut(vk, m) {
            Some(a) => {
                self.action(a);
                true
            }
            None => false,
        }
    }

    fn panel_key(&mut self, h: HWND, k: VIRTUAL_KEY, m: Mods) -> bool {
        match k {
            VK_TAB if !m.ctrl => {
                let list: Vec<_> = self.nodes(h).iter().filter(|n| n.role != Role::Text).map(|n| (n.act, n.rect)).collect();
                if list.is_empty() {
                    return true;
                }
                let at = self.panel_focus.and_then(|f| list.iter().position(|n| n.0 == f));
                let i = match (at, m.shift) {
                    (None, _) => 0,
                    (Some(i), false) => (i + 1) % list.len(),
                    (Some(i), true) => (i + list.len() - 1) % list.len(),
                };
                self.panel_focus = Some(list[i].0);
                let r = list[i].1;
                if let Some(p) = self.panel.as_mut().filter(|p| p.hwnd == h) {
                    // Bring it into view, below the panel's heading.
                    let room = p.rect.h;
                    if r.bottom() > room - 8.0 {
                        p.scroll.go(p.scroll.x + r.bottom() - room + 40.0);
                    } else if r.y < 56.0 && r.y != 10.0 {
                        p.scroll.go((p.scroll.x + r.y - 80.0).max(0.0));
                    }
                }
            }
            VK_RETURN | VK_SPACE => {
                if let Some(a) = self.panel_focus {
                    self.act(a, h);
                }
            }
            VK_DOWN => self.wheel(h, -1.0),
            VK_UP => self.wheel(h, 1.0),
            VK_NEXT => self.wheel(h, -8.0),
            VK_PRIOR => self.wheel(h, 8.0),
            _ => return false,
        }
        self.redraw();
        true
    }

    fn finder_key(&mut self, k: VIRTUAL_KEY) -> bool {
        let found: Vec<u64> = popups::find(self, &win::text(self.finder_edit)).iter().take(popups::FINDER_MAX).map(|t| t.id).collect();
        let n = found.len().max(1);
        match k {
            VK_DOWN => self.picked = (self.picked + 1) % n,
            VK_UP => self.picked = (self.picked + n - 1) % n,
            VK_RETURN => {
                let id = found.get(self.picked).copied();
                self.close_finder();
                id.into_iter().for_each(|i| self.activate(i));
            }
            VK_ESCAPE => self.close_finder(),
            _ => return false,
        }
        self.redraw();
        true
    }

    // ---- the address field ----

    pub fn start_edit(&mut self) {
        self.start_edit_in(true);
    }
    /// An empty tab has its field in the middle of the page (`middle`), all others in the frame.
    pub fn start_edit_in(&mut self, middle: bool) {
        if self.fullscreen {
            return;
        }
        self.close_panel();
        self.close_finder();
        self.close_exts();
        self.hide_card();
        let blank = self.tabs.current().is_none_or(|t| t.blank());
        self.home = middle && blank;
        if !self.home {
            self.open_peek();
        }
        let url = self.tabs.current().map(|t| if blank { t.draft.clone() } else { t.url().to_string() }).unwrap_or_default();
        let first = !std::mem::replace(&mut self.editing, true);
        if first {
            self.typed.clone_from(&url);
            self.completions.clear();
        }
        self.redraw_stages();
        let e = self.edit;
        if first {
            later(move || win::set_text(e, &url));
        }
        self.place_edit();
        super::when_ready(move || {
            win::focus(e);
            // Backwards, so a long address shows its beginning. What was typed is carried on with.
            let end = win::text(e).encode_utf16().count() as i32;
            win::select(e, end, if blank { end } else { 0 });
        });
        self.redraw();
    }

    pub fn end_edit(&mut self) {
        if std::mem::replace(&mut self.editing, false) {
            self.completions.clear();
            let typed = std::mem::take(&mut self.typed);
            let id = self.tabs.active;
            if let Some(t) = self.tabs.get_mut(id).filter(|t| t.blank()) {
                t.draft = typed;
            }
            self.place_edit();
            self.home = false;
            self.redraw_stages();
            self.redraw();
        }
    }
    fn redraw_stages(&self) {
        for s in self.stages.iter().filter(|s| s.visible && s.home) {
            win::invalidate(s.hwnd, None);
        }
    }

    /// The EDIT lost the focus: a click elsewhere, or another window.
    pub fn edit_left(&mut self) {
        // A blank tab keeps its field open; there's nothing else to look at.
        if self.editing && !self.home {
            self.end_edit();
        }
    }

    fn field_key(&mut self, k: VIRTUAL_KEY, m: Mods) -> bool {
        match k {
            VK_RETURN => self.commit_edit(&win::text(self.edit)),
            // The field has one line; several addresses at once become several tabs.
            VK_V if m.ctrl && !m.shift && !m.alt => {
                let Some(list) = win::clipboard(self.main).and_then(|t| super::input::many(&t)) else { return false };
                let here = self.tabs.current().is_some_and(|t| t.blank());
                self.end_edit();
                self.open_many(&list, here);
            }
            VK_ESCAPE => self.action(Action::Escape),
            VK_DOWN | VK_UP if !self.completions.is_empty() => {
                let n = self.completions.len();
                self.completion = if k == VK_DOWN { (self.completion + 1) % n } else { (self.completion + n - 1) % n };
                self.show_completion();
            }
            VK_TAB if !m.ctrl => {
                let e = self.edit;
                later(move || win::select(e, i32::MAX, i32::MAX));
            }
            _ => return false,
        }
        true
    }

    pub fn commit_edit(&mut self, text: &str) {
        if let Some(list) = super::input::many(text) {
            self.end_edit();
            self.close_peek();
            return self.open_many(&list, true);
        }
        let Some(url) = super::input::to_url(text, &self.settings.search) else { return };
        self.end_edit();
        self.close_peek();
        self.navigate(&url);
        self.focus_page();
    }

    pub fn edit_changed(&mut self) {
        if self.finder.is_some() {
            self.picked = 0;
            self.place_popups();
            return self.redraw();
        }
        if !self.editing {
            return;
        }
        let now = win::text(self.edit);
        let shown = self.completions.get(self.completion).map(|c| completed(&self.typed, c));
        if Some(&now) == shown.as_ref() || now == self.typed {
            return;
        }
        let grew = now.chars().count() > self.typed.chars().count() && now.starts_with(&self.typed) || self.typed.is_empty();
        let replaced = !now.is_empty() && now.chars().count() == 1;
        self.typed.clone_from(&now);
        self.completions.clear();
        self.completion = 0;
        // Complete while typing, never while deleting. Non-ASCII input may still be composing.
        if (grew || replaced) && now.is_ascii() {
            let open: Vec<String> = self.tabs.list.iter().map(|t| t.url().to_string()).collect();
            self.completions = self.history.complete(&now, &open);
            self.show_completion();
        }
    }

    /// Fills in the rest of the best match, selected, so typing on simply replaces it.
    fn show_completion(&self) {
        let Some(c) = self.completions.get(self.completion) else { return };
        let (e, full, n) = (self.edit, completed(&self.typed, c), self.typed.len() as i32);
        later(move || {
            win::set_text(e, &full);
            win::select(e, n, -1);
        });
    }
}

/// What was typed, in the user's own spelling, plus the rest of the match.
fn completed(typed: &str, full: &str) -> String {
    format!("{typed}{}", full.get(typed.len()..).unwrap_or(""))
}

/// Ctrl+Backspace, which a plain EDIT doesn't know.
fn delete_word(h: HWND) {
    let units: Vec<u16> = win::text(h).encode_utf16().collect();
    let (from, to) = win::selection(h);
    let mut i = from as usize;
    if from == to {
        let sep = |c: u16| char::from_u32(c.into()).is_some_and(|c| " /.:?&=-".contains(c));
        while i > 0 && sep(units[i - 1]) {
            i -= 1;
        }
        while i > 0 && !sep(units[i - 1]) {
            i -= 1;
        }
    }
    later(move || {
        win::select(h, i as i32, to as i32);
        win::replace_selection(h);
    });
}
