//! The life of a tab: opening, leaving, pausing, unloading, reviving, crashing.

use super::app::{App, EnvState, T_REVIVE, T_SCROLL};
use super::{later, many, make_thumbnail, post, when_ready, Event, HOST};
use crate::app_info;
use crate::block::{self, matcher};
use crate::ghost::{cache, scripts, PageState};
use crate::storage::settings::UnloadAfter;
use crate::storage::signins;
use crate::tabs::history::Go;
use crate::tabs::state::{Effect, Input, Keep, State};
use crate::tabs::{Capture, Tab};
use crate::ui::chrome::{Closing, Look};
use crate::ui::{uia, wic, win, Act, Section};
use crate::web::{Env, Failure, Popup, View, WebEvent};
use std::rc::Rc;
use std::time::Instant;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Let a slow capture hold up unloading this long at most.
const CAPTURE_MS: u128 = 1500;

impl App {
    fn keep(&self) -> Keep {
        if self.settings.unload_after == UnloadAfter::Immediately {
            Keep::Nothing
        } else {
            Keep::Paused
        }
    }

    // ---- opening and closing ----

    /// Opens a tab. With `show` it becomes the visible one; otherwise it starts as Unloaded.
    pub fn new_tab(&mut self, url: Option<&str>, after: Option<u64>, show: bool) {
        let id = self.tabs.fresh_id();
        let mut t = Tab::new(id);
        if let Some(u) = url {
            t.nav.push(u, "", None);
            t.lite = self.lite_for(u);
        }
        self.held = None;
        self.tabs.insert(t, after);
        self.tabs.touch(id);
        if show {
            self.activate(id);
        } else {
            self.redraw();
        }
    }
    /// An empty tab that isn't looked at yet.
    pub fn add_blank(&mut self, after: Option<u64>) -> u64 {
        self.new_tab(None, after, false);
        self.tabs.newest()
    }
    /// Several empty tabs at once; the first of them is shown.
    pub fn new_tabs(&mut self, n: usize) {
        let ids: Vec<u64> = (0..n).map(|_| self.add_blank(None)).collect();
        ids.first().into_iter().for_each(|i| self.activate(*i));
    }
    /// Several addresses at once: the first is shown, `here` in the tab that's open, and the others
    /// wait as Unloaded tabs behind it.
    pub fn open_many(&mut self, list: &[String], here: bool) {
        let Some((first, rest)) = list.split_first() else { return };
        if here {
            self.navigate(first);
        } else {
            self.new_tab(Some(first), None, true);
        }
        let mut after = self.tabs.active;
        for u in rest {
            self.new_tab(Some(u), Some(after), false);
            after = self.tabs.newest();
        }
    }

    /// A URL from the command line, another program or a second start.
    pub fn open_from_outside(&mut self, url: &str) {
        let u = super::input::to_url(url, &self.settings.search);
        if let Some(u) = &u {
            self.new_tab(Some(u), None, true);
        }
        let main = self.main;
        if !app_info::options().automation {
            later(move || {
                if win::is_minimized(main) {
                    win::show(main, SW_RESTORE);
                }
                win::set_foreground(main);
            });
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(i) = self.tabs.index(id) else { return };
        self.hide_card();
        if self.tabs.list.len() == 1 {
            // The last tab takes the window with it, and isn't there on the next start.
            self.close_view(id);
            let t = self.tabs.list.remove(i);
            if !t.blank() && super::count() > 1 {
                self.tabs.closed.push((0, t.save()));
            }
            cache::remove(id);
            return self.begin_exit();
        }
        // Its picture stays behind and shrinks away.
        let selected = self.is_shown(id);
        let look = Look::of(&self.tabs.list[i], selected);
        if self.tabs.get(id).is_some_and(|t| t.fullscreen) {
            self.set_fullscreen(false);
        }
        self.leave_pair(id);
        self.close_view(id);
        let t = self.tabs.list.remove(i);
        let after = i.checked_sub(1).and_then(|i| self.tabs.list.get(i)).map(|t| t.id);
        self.closing.iter_mut().filter(|c| c.after == Some(id)).for_each(|c| c.after = after);
        self.closing.push(Closing { look, after, since: Instant::now() });
        if self.drag.as_ref().is_some_and(|d| d.id == id) {
            self.end_drag();
        }
        cache::remove(id);
        if !t.blank() {
            self.tabs.closed.push((i, t.save()));
            if self.tabs.closed.len() > 25 {
                self.tabs.closed.remove(0);
            }
        }
        if self.tabs.active == id {
            self.tabs.active = 0;
            self.end_edit();
            let next = self.tabs.list.get(i).or_else(|| self.tabs.list.last()).map(|t| t.id);
            next.into_iter().for_each(|n| self.activate(n));
        }
        self.show_active_tab();
    }

    /// A tab that shares the screen is about to close: the other one takes all of it.
    pub fn leave_pair(&mut self, id: u64) {
        if !self.split.as_ref().is_some_and(|s| s.has(id)) {
            return;
        }
        if !self.is_shown(id) {
            self.split = None;
            return;
        }
        if self.split.as_ref().is_some_and(|s| s.keep.is_some()) {
            self.finish_split();
            if self.split.is_none() && self.tabs.active != id {
                return;
            }
        }
        let pane = self.pane(id);
        let Some(other) = self.split.as_ref().map(|s| s.other(id)) else { return };
        if self.tabs.active == id {
            self.end_edit();
            self.tabs.active = other;
            self.update_title();
        }
        if let Some(s) = &mut self.split {
            s.keep = Some(other);
            if pane == 0 {
                s.left = 0;
                s.at.go(0.0);
            } else {
                s.right = 0;
                s.at.go(1.0);
            }
        }
        self.hide_stage(pane);
        self.place_page(true);
        self.now_visible(other);
        self.kick();
    }

    pub fn reopen_tab(&mut self) {
        if let Some((at, s)) = self.tabs.closed.pop() {
            let mut t = Tab::from_saved(s);
            t.lite = self.lite_for(t.url());
            let id = t.id;
            self.closing.retain(|c| c.look.id != id);
            self.tabs.insert(t, None);
            self.tabs.move_to(id, at);
            self.activate(id);
        }
    }

    // ---- switching ----

    /// Makes a tab the visible one and lets go of the one before.
    pub fn activate(&mut self, id: u64) {
        let old = self.tabs.active;
        if id == old || self.tabs.get(id).is_none() || self.exiting {
            return;
        }
        self.end_edit();
        self.hide_card();
        if self.fullscreen {
            self.set_fullscreen(false);
        }
        if self.split_shown().is_some_and(|s| s.keep.is_some()) {
            self.finish_split();
        }
        let before = self.shown();
        self.tabs.active = id;
        self.tabs.touch(id);
        let now = self.shown();
        if now != before {
            win::kill_timer(self.main, T_REVIVE);
            self.switched = Some(Instant::now());
            // The new tab first, so it's on screen before the old one is captured underneath.
            for i in now.iter().filter(|i| !before.contains(i)) {
                self.show_tab(*i);
            }
            if now.len() == 1 {
                self.hide_stage(1);
            }
            for i in before.iter().filter(|i| !now.contains(i)) {
                self.leave(*i);
            }
            self.place_page(true);
            self.unload_beyond_cap();
        }
        self.now_visible(id);
        self.show_active_tab();
        uia::announce(self.main, Act::Tab(id));
    }

    /// What follows the visible tab: the title, the keyboard, Edge's one tracking switch.
    fn now_visible(&mut self, id: u64) {
        self.update_title();
        let Some(t) = self.tabs.get(id) else { return };
        let (blank, url) = (t.blank(), t.url().to_string());
        if blank && !self.exiting {
            self.start_edit();
        } else {
            self.sync_tracking(&url);
            self.focus_page();
        }
        self.check_store();
    }

    pub fn show_tab(&mut self, id: u64) {
        let r = self.tab_px(id);
        let hole = self.hole(r);
        let pane = self.pane(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.left = None;
        t.audio_ended = None;
        if t.blank() {
            t.state = State::Live;
            return self.set_stage(id, false, None, false);
        }
        let was = t.state;
        let (state, effect) = was.step(Input::Activate);
        t.state = state;
        match effect {
            Effect::Resume => {
                // Still being captured: it never went to sleep, so just keep it.
                let captured = t.capture.take().is_some();
                t.suspended = false;
                if let (Some(v), Some(host)) = (t.view.clone(), t.host) {
                    when_ready(move || {
                        if was == State::WarmAudio {
                            v.set_low_memory(false);
                        } else if !captured {
                            v.resume();
                        }
                        // It may have had to wait, and something else is in front by now.
                        if many::with_tab(id, |a| a.is_shown(id)) != Some(false) {
                            win::cut(host, r, hole);
                            win::set_pos(host, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                            v.set_bounds(r.right - r.left, r.bottom - r.top);
                        }
                        v.set_visible(true);
                    });
                }
                self.hide_stage(pane);
                self.send_grip(id);
            }
            Effect::Create => {
                if t.nav.current().is_some_and(|e| e.post) {
                    // Never send a form again by ourselves.
                    t.state = was;
                    return self.set_stage(id, true, Some(("This page was a form submission.".into(), "Reload")), false);
                }
                self.set_stage(id, true, None, true);
                self.kick();
                // A short wait, so stepping through tabs with Ctrl+Tab doesn't load each one.
                win::set_timer(self.main, T_REVIVE, 60);
            }
            _ => {}
        }
    }

    /// The tab is no longer visible: capture it, then pause, keep running or unload.
    pub fn leave(&mut self, id: u64) {
        let keep = self.keep();
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.left = Some(Instant::now());
        if t.blank() {
            t.state = State::Ghost;
            return;
        }
        if !t.state.has_controller() {
            return;
        }
        if t.view.is_none() || (t.restore && t.reached.is_none() && !t.exempt()) {
            // It never came back fully; what was saved before is still right.
            t.state = State::Ghost;
            return self.close_view(id);
        }
        (t.state, _) = t.state.step(Input::Leave { exempt: t.exempt(), keep });
        if t.loaded() {
            self.save_signins();
            self.capture(id, true);
        } else {
            self.settle(id);
        }
    }

    // ---- capture ----

    /// Takes the snapshot and reads scroll and text. `settle` runs once both are in.
    fn capture(&mut self, id: u64, picture: bool) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        let Some(v) = t.view.clone() else { return };
        t.capture = Some(Capture { picture: !picture, state: false, since: Instant::now() });
        t.snap_url = if picture { None } else { t.snap_url.take() };
        let gen = t.gen;
        let stay = self.settings.stay_signed;
        later(move || {
            if stay {
                v.script(scripts::SESSION_STORAGE, move |s| cache::keep_session(id, s.as_deref()));
            }
            if picture {
                v.snapshot(move |jpeg| post(Event::Picture(id, gen, jpeg)));
            }
            v.script(scripts::CAPTURE, move |json| post(Event::State(id, gen, json)));
        });
    }

    fn got_picture(&mut self, id: u64, jpeg: Option<Vec<u8>>) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        // Back on screen already, or given up on.
        let Some(c) = &mut t.capture else { return };
        c.picture = true;
        if let Some(j) = jpeg {
            if std::fs::write(cache::snapshot(id), &j).is_ok() {
                t.snap_url = Some(t.url().to_string());
                make_thumbnail(id, j);
            }
        }
        self.settle_if_captured(id);
    }

    fn got_state(&mut self, id: u64, json: Option<String>) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        let Some(c) = &mut t.capture else { return };
        c.state = true;
        if let Some(p) = json.and_then(|j| serde_json::from_str::<PageState>(&j).ok()) {
            t.page = p;
        }
        self.settle_if_captured(id);
    }

    fn settle_if_captured(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        if t.capture.as_ref().is_some_and(Capture::done) {
            t.capture = None;
            if self.exiting {
                self.exit_if_done();
            } else {
                self.settle(id);
            }
        }
    }

    pub fn check_captures(&mut self) {
        let late: Vec<u64> =
            self.tabs.list.iter().filter(|t| t.capture.as_ref().is_some_and(|c| c.since.elapsed().as_millis() > CAPTURE_MS)).map(|t| t.id).collect();
        for id in late {
            app_info::log(&format!("capture of tab {id} timed out"));
            self.tabs.get_mut(id).into_iter().for_each(|t| t.capture = None);
            self.settle(id);
        }
    }

    pub fn capture_for_exit(&mut self) {
        for id in self.shown() {
            if self.tabs.get(id).is_some_and(|t| t.view.is_some() && t.loaded() && t.state == State::Live && !t.blank()) {
                self.capture(id, true);
            }
        }
    }

    /// Brings the WebView in line with a hidden tab's state.
    fn settle(&mut self, id: u64) {
        let Some(t) = self.tabs.get(id) else { return };
        match (t.state, t.view.clone(), t.host) {
            (State::Warm, Some(_), _) => self.suspend(id),
            (State::WarmAudio, Some(v), Some(host)) => when_ready(move || {
                v.set_visible(false);
                win::show(host, SW_HIDE);
                v.set_low_memory(true);
            }),
            (State::Ghost | State::Crashed, _, _) => self.close_view(id),
            _ => {}
        }
        self.redraw();
    }

    /// Hides a paused tab's page and suspends it.
    pub fn suspend(&mut self, id: u64) {
        let Some(t) = self.tabs.get(id) else { return };
        if t.capture.is_some() || t.state != State::Warm {
            return;
        }
        let (Some(v), Some(host), gen) = (t.view.clone(), t.host, t.gen) else { return };
        when_ready(move || {
            v.set_visible(false);
            win::show(host, SW_HIDE);
            v.suspend(move |ok| post(Event::Suspended(id, gen, ok)));
        });
    }

    // ---- unloading ----

    /// Unloads a paused tab. Live and exempt tabs ignore this.
    pub fn unload(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        let (s, e) = t.state.step(Input::Unload { exempt: t.exempt() });
        t.state = s;
        // While it's still being captured, `settle` closes it at the end.
        if e == Effect::Close && t.capture.is_none() {
            self.close_view(id);
        }
        self.redraw();
    }

    /// "Unload now" from the menu; works on any tab, even the visible one.
    pub fn unload_now(&mut self, id: u64) {
        let visible = self.is_shown(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        let was = t.state;
        let (s, e) = was.step(Input::ForceUnload);
        if e != Effect::Close {
            return;
        }
        t.state = s;
        t.left = Some(Instant::now());
        if visible && t.loaded() && t.view.is_some() {
            self.capture(id, true);
        } else if was == State::WarmAudio && t.view.is_some() && t.capture.is_none() {
            // It kept running, so scroll and text may have changed since the snapshot.
            self.capture(id, false);
        } else if t.capture.is_none() {
            self.close_view(id);
        }
        self.redraw();
    }

    /// Lets go of a tab's controller, if it has one. This is what frees the memory.
    pub fn close_view(&mut self, id: u64) {
        let shown = self.is_shown(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        let (v, host) = (t.view.take(), t.host.take());
        if v.is_none() && host.is_none() {
            return;
        }
        self.unloaded_at = self.seconds;
        self.rest_at = Some(self.seconds + 15);
        (self.purge_at, self.purge_deep) = (Some(self.seconds + 3), false);
        self.workers_since.get_or_insert(self.seconds);
        t.gen += 1;
        t.nav.detach();
        t.capture = None;
        t.loading = None;
        t.busy = false;
        t.audio = false;
        t.audio_ended = None;
        t.fullscreen = false;
        t.devtools = false;
        t.suspended = false;
        t.restore = false;
        t.memory = None;
        t.frame = None;
        t.keys = 0;
        if shown && !t.state.has_controller() && !self.exiting {
            let note = if t.state == State::Crashed { "Page crashed, click to reload." } else { "Unloaded, uses no memory." };
            self.set_stage(id, true, Some((note.into(), "Reload")), false);
        }
        when_ready(move || {
            // Off the screen at once; closing it may have to wait a moment.
            host.into_iter().for_each(|h| win::show(h, SW_HIDE));
            let gone = move || host.into_iter().for_each(win::destroy);
            match v {
                Some(v) => v.close(gone),
                None => gone(),
            }
        });
    }

    /// All windows together keep only so many paused tabs.
    pub fn unload_beyond_cap(&self) {
        later(many::unload_beyond_cap);
    }

    /// Runs every second, and at once when "Unload after" changes.
    pub fn check_paused(&mut self) {
        let keep = self.keep();
        for id in self.tabs.ids() {
            let Some(t) = self.tabs.get(id) else { continue };
            match t.state {
                State::Warm if self.paused_left(t).is_some_and(|d| d.is_zero()) => self.unload(id),
                State::WarmAudio if !t.exempt() && t.capture.is_none() => {
                    let Some(t) = self.tabs.get_mut(id) else { continue };
                    (t.state, _) = t.state.step(Input::LostExempt { keep });
                    t.left = Some(Instant::now());
                    if let Some(v) = t.view.clone() {
                        later(move || v.set_low_memory(false));
                    }
                    self.capture(id, false);
                    self.unload_beyond_cap();
                }
                _ => {}
            }
        }
    }

    pub fn toggle_keep_alive(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.keep_alive ^= true;
        if t.keep_alive {
            let (s, e) = t.state.step(Input::BecameExempt);
            t.state = s;
            if e == Effect::LowMemory && t.capture.is_none() {
                t.suspended = false;
                if let Some(v) = t.view.clone() {
                    later(move || {
                        v.resume();
                        v.set_low_memory(true);
                    });
                }
            }
        }
        self.check_paused();
        self.redraw();
    }

    pub fn check_devtools(&mut self) {
        let Some(v) = self.tabs.list.iter().find(|t| t.devtools).and_then(|t| t.view.clone()) else { return };
        if self.seconds.is_multiple_of(4) && !win::devtools_open(v.browser_pid()) {
            self.tabs.list.iter_mut().for_each(|t| t.devtools = false);
        }
    }

    // ---- reviving ----

    /// The button on the stage.
    pub fn revive_clicked(&mut self) {
        let id = self.tabs.active;
        self.close_view(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        // The user asked for it, so load the address again (as a plain request, not the form).
        t.nav.current_mut().into_iter().for_each(|e| e.post = false);
        if t.state.has_controller() {
            t.state = State::Ghost;
        }
        self.show_tab(id);
        self.redraw();
    }

    /// Asks for a controller for the visible tab, making the environment first if needed.
    pub fn create_views(&mut self) {
        self.shown().into_iter().for_each(|id| self.create_view(id));
    }
    fn create_view(&mut self, id: u64) {
        let r = self.tab_px(id);
        let main = self.main;
        let Some(t) = self.tabs.get_mut(id) else { return };
        if t.view.is_some() || t.host.is_some() || t.state != State::Reviving {
            return;
        }
        match &self.env {
            EnvState::None => {
                self.env = EnvState::Creating;
                later(|| Env::create(|e| post(Event::Env(e))));
            }
            EnvState::Creating => {}
            EnvState::Ready(env) => {
                t.gen += 1;
                let (env, gen) = (env.clone(), t.gen);
                let host = win::create(HOST, "", WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, WINDOW_EX_STYLE(0), r, Some(main));
                t.host = Some(host);
                self.controllers_made += 1;
                let hole = self.hole(r);
                later(move || {
                    win::cut(host, r, hole);
                    win::show(host, SW_SHOWNA);
                    env.create_view(host, id, gen, move |v| post(Event::View(id, gen, v)));
                });
            }
        }
    }

    fn got_view(&mut self, id: u64, gen: u32, view: Option<View>) {
        let r = self.tab_px(id);
        let back = self.theme.page.0;
        let wanted = self.tabs.get(id).is_some_and(|t| t.gen == gen && t.host.is_some());
        let Some(v) = view.map(Rc::new) else {
            if wanted {
                self.close_view(id);
                self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
                self.env = EnvState::None;
                self.set_stage(id, true, Some(("The page couldn't be started.".into(), "Retry")), false);
            }
            return;
        };
        if !wanted {
            // The tab was closed or left while the controller was on its way.
            return when_ready(move || v.close(|| ()));
        }
        let stage = self.stages[self.pane(id)].hwnd;
        self.load_extensions(&v);
        let grip = self.grip();
        // A new browser process has forgotten the cookies that end with it.
        let pid = v.browser_pid();
        let cookies = (self.settings.stay_signed && std::mem::replace(&mut self.signed_into, pid) != pid).then(signins::kept).flatten();
        let session = if self.settings.stay_signed { cache::kept_session(id) } else { None };
        let Some(t) = self.tabs.get_mut(id) else { return };
        let url = t.url().to_string();
        t.view = Some(v.clone());
        t.busy = true;
        t.nav.pending = true;
        t.restore = t.page != PageState::default() || t.snap_url.is_some();
        t.dom_ready = None;
        t.reached = None;
        let zoom = t.zoom;
        self.sync_tracking(&url);
        self.sync_scheme();
        later(move || {
            win::set_pos(stage, Some(HWND_TOP), RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            v.set_background(back);
            v.set_bounds(r.right - r.left, r.bottom - r.top);
            v.set_visible(true);
            if (zoom - 1.0).abs() > 0.001 {
                v.set_zoom(zoom);
            }
            v.set_grip(grip);
            if let Some(s) = session {
                v.first_script(&scripts::session_storage(&s));
            }
            let go = {
                let v = v.clone();
                move || {
                    if !v.navigate(&url) {
                        post(Event::Web(id, gen, WebEvent::NavCompleted { ok: false, canceled: false, status: "That address isn't valid".into() }));
                    }
                }
            };
            match cookies {
                Some(c) => signins::put_back(&v, c, go),
                None => go(),
            }
        });
    }

    /// Puts scroll and text back once the page is there, then fades the snapshot away.
    fn restore_page(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        if t.reached.is_some() {
            return;
        }
        let gen = t.gen;
        // Text only goes back to the site it was typed on.
        let now = matcher::host(t.url());
        let then = t.snap_url.as_deref().map(matcher::host);
        let same = then.is_none_or(|h| h == now);
        let page = if same { t.page.clone() } else { PageState::default() };
        t.reached = Some(0.0);
        match t.view.clone() {
            Some(v) if t.restore => later(move || {
                v.script(&scripts::restore(&page), move |r| {
                    post(Event::Restored(id, gen, r.and_then(|s| s.parse().ok()).unwrap_or(0.0)));
                });
            }),
            _ => self.revived(id),
        }
    }

    fn revived(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        (t.state, _) = t.state.step(Input::Loaded);
        if self.is_shown(id) {
            self.fade_stage(id);
            win::set_timer(self.main, T_SCROLL, 500);
        }
        self.redraw();
    }

    pub fn retry_scroll(&mut self) {
        for t in self.shown().into_iter().filter_map(|id| self.tabs.get(id)) {
            if let (true, Some(reached), Some(v)) = (t.restore, t.reached, t.view.clone()) {
                let js = scripts::retry_scroll(&t.page, reached);
                later(move || v.script(&js, |_| ()));
            }
        }
    }

    /// Some pages never finish loading. Four seconds after the document is ready is enough.
    pub fn check_slow_revive(&mut self) {
        for id in self.shown() {
            if self.tabs.get(id).is_some_and(|t| t.state == State::Reviving && t.dom_ready.is_some_and(|d| d.elapsed().as_secs() >= 4)) {
                self.restore_page(id);
            }
        }
    }

    // ---- the stage ----

    /// Covers the page area: the snapshot if there is one, plus a spinner or a note.
    fn set_stage(&mut self, id: u64, picture: bool, note: Option<(String, &'static str)>, spinner: bool) {
        let r = self.tab_px(id);
        let home = self.tabs.get(id).is_some_and(Tab::blank);
        let pane = self.pane(id);
        let ok = picture && self.tabs.get(id).is_some_and(|t| t.snap_url.as_deref() == Some(t.url()));
        let image = if ok {
            let to = if self.theme.dark { 0 } else { 255 };
            wic::snapshot(&self.gfx.wic, &cache::snapshot(id).to_string_lossy(), r.right - r.left, to, 0.15)
        } else {
            None
        };
        let s = &mut self.stages[pane];
        // From one empty tab to the next nothing moves.
        if !(home && s.home && s.visible) {
            s.fx.clear();
        }
        (s.image, s.note, s.spinner, s.home, s.visible, s.since) = (image, note, spinner, home, true, Instant::now());
        s.show.snap(1.0);
        let h = s.hwnd;
        self.kick();
        let hole = self.hole(r);
        later(move || {
            win::cut(h, r, hole);
            win::set_alpha(h, 255);
            win::set_pos(h, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            win::invalidate(h, None);
        });
    }

    pub fn hide_stage(&mut self, pane: usize) {
        let s = &mut self.stages[pane];
        (s.visible, s.image, s.note, s.spinner, s.home) = (false, None, None, false, false);
        s.nodes.clear();
        let h = s.hwnd;
        later(move || win::show(h, SW_HIDE));
    }

    /// Cross-fades from what covers the page to the page.
    pub fn fade_stage(&mut self, id: u64) {
        let pane = self.pane(id);
        let s = &mut self.stages[pane];
        if s.visible {
            s.spinner = false;
            s.show.go(0.0);
            if s.show.x == 0.0 {
                self.hide_stage(pane);
            }
            self.kick();
        }
        if id == self.tabs.active {
            self.focus_page();
        }
    }

    // ---- moving within a tab ----

    /// Sends the visible tab to a URL.
    pub fn navigate(&mut self, url: &str) {
        // Also when it wasn't typed: a history entry opened from a blank tab, with its field still open.
        self.end_edit();
        let id = self.tabs.active;
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.page = PageState::default();
        t.restore = false;
        if let (true, Some(v)) = (t.state.has_controller(), t.view.clone()) {
            t.loading = Some(url.to_string());
            t.busy = true;
            let (u, gen) = (url.to_string(), t.gen);
            later(move || {
                if !v.navigate(&u) {
                    post(Event::Web(id, gen, WebEvent::NavCompleted { ok: false, canceled: true, status: String::new() }));
                }
            });
        } else {
            self.close_view(id);
            let lite = self.lite_for(url);
            let Some(t) = self.tabs.get_mut(id) else { return };
            t.nav.push(url, "", None);
            (t.title, t.icon, t.snap_url, t.lite, t.state) = (String::new(), None, None, lite, State::Ghost);
            t.draft.clear();
            self.show_tab(id);
        }
        self.update_title();
        self.redraw();
    }

    pub fn go(&mut self, back: bool) {
        let id = self.tabs.active;
        let Some(t) = self.tabs.get_mut(id) else { return };
        let Some(go) = t.nav.go(back) else { return };
        t.page = PageState::default();
        t.restore = false;
        match t.view.clone().filter(|_| t.state.has_controller()) {
            Some(v) => {
                t.busy = true;
                t.loading = Some(t.nav.current().map_or(String::new(), |e| e.url.clone()));
                later(move || match go {
                    Go::Native(n) => v.go_native(n),
                    Go::Url(u) => {
                        v.navigate(&u);
                    }
                });
            }
            None => {
                (t.icon, t.state) = (None, State::Ghost);
                t.title = t.nav.current().map_or(String::new(), |e| e.title.clone());
                self.show_tab(id);
            }
        }
        self.redraw();
    }

    pub fn reload(&mut self) {
        match self.tabs.current().map(|t| (t.view.clone(), t.state, t.blank())) {
            Some((_, _, true)) | None => {}
            Some((Some(v), s, _)) if s.has_controller() => later(move || v.reload()),
            _ => self.revive_clicked(),
        }
    }
    pub fn stop(&mut self) {
        if let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) {
            later(move || v.stop());
        }
    }

    pub fn toggle_lite(&mut self, id: u64) {
        let Some(t) = self.tabs.get(id) else { return };
        let Some(host) = matcher::host(t.url()) else { return };
        let on = !t.lite;
        block::rules(|r| {
            let default = r.lite_default;
            r.sites.change(&host, |s| s.lite = (on != default).then_some(on));
            r.sites.save();
        });
        self.site_changed(&host);
    }

    pub fn toggle_allow(&mut self) {
        let Some(host) = self.tabs.current().and_then(|t| matcher::host(t.url())) else { return };
        block::rules(|r| {
            r.sites.change(&host, |s| s.allow ^= true);
            r.sites.save();
        });
        self.site_changed(&host);
    }

    /// "Allow this site" must also hold back Edge's tracking prevention, or the big ad networks stay
    /// blocked. That's one switch for all tabs, so it follows the site in the visible one.
    pub fn sync_tracking(&mut self, url: &str) {
        let on = !matcher::host(url).is_some_and(|h| block::rules(|r| r.page(&h).allowed));
        let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) else { return };
        if self.tracking.replace(on) != Some(on) {
            later(move || v.set_tracking_prevention(on));
        }
    }

    /// The choice counts for the whole site, and only for new loads: reload its tabs that run.
    fn site_changed(&mut self, host: &str) {
        self.follow_site(host);
        let (main, host) = (self.main, host.to_string());
        later(move || super::others(main, |a| a.follow_site(&host)));
    }
    fn follow_site(&mut self, host: &str) {
        let site = matcher::registrable(host);
        let active = self.tabs.active;
        for id in self.tabs.ids() {
            let Some(t) = self.tabs.get(id) else { continue };
            let same = matcher::host(t.url()).is_some_and(|h| matcher::registrable(&h) == site);
            if !same {
                continue;
            }
            let lite = self.lite_for(t.url());
            let Some(t) = self.tabs.get_mut(id) else { continue };
            let flipped = std::mem::replace(&mut t.lite, lite) != lite;
            if id == active {
                let url = t.url().to_string();
                self.sync_tracking(&url);
            }
            let Some(t) = self.tabs.get_mut(id) else { continue };
            match t.state {
                State::Warm => self.unload(id),
                // A reload would keep the old renderer, and with it most of its memory.
                s if flipped && id == active && s.has_controller() => {
                    (t.page, t.snap_url) = (PageState::default(), None);
                    self.close_view(id);
                    self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
                    self.show_tab(id);
                }
                s if s.has_controller() => {
                    if let Some(v) = t.view.clone() {
                        later(move || v.reload());
                    }
                }
                _ => {}
            }
        }
        self.redraw();
    }

    pub fn update_title(&self) {
        let t = self.tabs.current().map(Tab::name).unwrap_or_default();
        let (main, name) = (self.main, app_info::NAME);
        later(move || win::set_text(main, &format!("{t} \u{2013} {name}")));
    }

    /// The snapshot thumbnail of a restored tab is made the first time it's needed.
    pub fn load_thumb(&mut self, id: u64) {
        if let Some(t) = self.tabs.get_mut(id) {
            if t.thumb.is_none() && t.snap_url.is_some() {
                t.thumb = std::fs::read(cache::snapshot(id)).ok().and_then(|j| wic::thumbnail(&j, 320).ok()).map(Rc::new);
            }
        }
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        if on == self.fullscreen {
            return;
        }
        self.fullscreen = on;
        self.close_panel();
        self.close_finder();
        self.close_peek();
        self.hide_card();
        let main = self.main;
        if on {
            self.before_fullscreen = Some((win::style(main), win::window_rect(main)));
            let r = win::monitor(main).0;
            later(move || {
                win::set_style(main, WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN);
                win::set_pos(main, None, r, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
            });
        } else if let Some((style, r)) = self.before_fullscreen.take() {
            later(move || {
                win::set_style(main, style);
                win::set_pos(main, None, r, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
            });
        }
    }

    // ---- events ----

    pub fn event(&mut self, e: Event) {
        // Anything about a controller that's gone, or from before it was replaced, is stale.
        let stale = |s: &App, id: u64, gen: u32| s.tabs.get(id).is_none_or(|t| t.gen != gen);
        match e {
            Event::Env(Some(env)) => {
                self.env = EnvState::Ready(env);
                later(|| _ = super::each(App::create_views));
            }
            Event::Env(None) => {
                (self.env, self.scheme) = (EnvState::None, None);
                later(|| _ = super::each(App::env_failed));
            }
            Event::View(id, gen, v) => self.got_view(id, gen, v),
            Event::Web(id, gen, WebEvent::NewWindow { popup, .. }) if stale(self, id, gen) => {
                popup.into_iter().for_each(|p| later(move || p.refuse()));
            }
            Event::Web(id, gen, _) | Event::Picture(id, gen, _) | Event::State(id, gen, _) | Event::Suspended(id, gen, _) | Event::Restored(id, gen, _)
                if stale(self, id, gen) => {}
            Event::Web(id, _, e) => self.web_event(id, e),
            Event::Picture(id, _, j) => self.got_picture(id, j),
            Event::State(id, _, s) => self.got_state(id, s),
            Event::Suspended(id, _, ok) => {
                app_info::log(&format!("tab {id} suspended: {ok}"));
                self.tabs.get_mut(id).into_iter().for_each(|t| t.suspended = ok && t.state == State::Warm);
            }
            Event::Restored(id, _, y) => {
                self.tabs.get_mut(id).into_iter().for_each(|t| t.reached = Some(y));
                self.revived(id);
            }
            Event::Thumb(id, j) => self.tabs.get_mut(id).into_iter().for_each(|t| t.thumb = Some(Rc::new(j.clone()))),
            Event::Update(u) => self.update_said(u),
            Event::ExtensionAdded(r) => self.extension_added(r),
            Event::SignedOff => {
                self.signing_off = false;
                later(|| _ = super::each(App::exit_if_done));
            }
            Event::Sample(list, frames) => self.sampled(list, frames),
            Event::Extension(folder, r) => self.got_extension(&folder, r),
            Event::Menu(id, item) => self.menu_chosen(id, item),
            Event::Script(s) => self.script_result = Some(s),
        }
    }

    fn env_failed(&mut self) {
        for id in self.shown() {
            if self.tabs.get(id).is_some_and(|t| t.state == State::Reviving) {
                self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
                self.set_stage(id, true, Some(("WebView2 couldn't start.".into(), "Retry")), false);
            }
        }
    }

    fn web_event(&mut self, id: u64, e: WebEvent) {
        let visible = id == self.tabs.active;
        let shown = self.is_shown(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        match e {
            WebEvent::Focused => return self.page_focused(id),
            WebEvent::Strip(on) => return self.strip_hover(on && shown),
            WebEvent::Drag(y) => return self.strip_drag(id, y),
            WebEvent::Form(site) => return self.form_seen(id, &site),
            WebEvent::Login(site, user, password) => return self.login_sent(site, user, password),
            WebEvent::NavStarting(url) => {
                t.busy = true;
                t.blocked = 0;
                t.loading = Some(url.clone());
                t.dom_ready = None;
                let lite = self.lite_for(&url);
                let changed = self.tabs.get_mut(id).is_some_and(|t| std::mem::replace(&mut t.lite, lite) != lite);
                if changed && shown {
                    self.place_page(true);
                }
                if visible {
                    self.sync_tracking(&url);
                }
            }
            WebEvent::ContentLoading => {
                t.icon_asks = 0;
                t.keys = 0;
                // Pages expect white paper unless they say otherwise, in dark mode too.
                if let Some(v) = t.view.clone() {
                    later(move || {
                        v.set_background(0xffffff);
                        v.drop_first_script();
                    });
                }
                // A first visit has no snapshot to fade from: show the page as it arrives.
                if shown && t.state == State::Reviving && !t.restore {
                    (t.state, _) = t.state.step(Input::Loaded);
                    self.fade_stage(id);
                }
            }
            WebEvent::DomLoaded => t.dom_ready = Some(Instant::now()),
            WebEvent::NavCompleted { ok, canceled, status } => self.nav_completed(id, ok, canceled, status),
            WebEvent::History(list, at) => {
                let before = t.nav.current().map(|e| e.url.clone());
                t.nav.sync(&list, at);
                let post_page = t.view.as_ref().is_some_and(|v| v.shared.post.get());
                let Some(e) = t.nav.current_mut() else { return };
                e.post = post_page;
                let (url, title) = (e.url.clone(), e.title.clone());
                if before.as_deref() != Some(&url) || t.loading.is_some() {
                    self.history.visit(&url, &title);
                }
                if let Some(t) = self.tabs.get_mut(id) {
                    if !t.busy {
                        t.loading = None;
                    }
                }
                if visible {
                    self.check_store();
                }
            }
            WebEvent::Title(s) => {
                let url = t.nav.current().map(|e| e.url.clone()).unwrap_or_default();
                t.nav.current_mut().into_iter().for_each(|e| e.title.clone_from(&s));
                t.title.clone_from(&s);
                self.history.set_title(&url, &s);
                if visible {
                    self.update_title();
                }
            }
            WebEvent::Favicon(png) => {
                let icon = self.decode_icon(&png);
                if icon.is_some() {
                    let _ = std::fs::write(cache::favicon(id), &png);
                }
                if let Some(t) = self.tabs.get_mut(id) {
                    t.icon = icon;
                }
            }
            WebEvent::Audio(on) => {
                t.audio_ended = (t.audio && !on).then(Instant::now);
                t.audio = on;
                if on {
                    let (s, e) = t.state.step(Input::BecameExempt);
                    t.state = s;
                    if let (Effect::LowMemory, Some(v)) = (e, t.view.clone()) {
                        t.suspended = false;
                        later(move || {
                            v.resume();
                            v.set_low_memory(true);
                        });
                    }
                }
            }
            WebEvent::Fullscreen(on) => {
                t.fullscreen = on;
                if shown {
                    self.page_focused(id);
                    self.set_fullscreen(on);
                }
            }
            WebEvent::NewWindow { url, popup, background, allowed } => {
                if !allowed {
                    // A popup nobody clicked for.
                } else if background {
                    self.new_tab(Some(&url), Some(id), false);
                } else {
                    self.open_popup(id, &url, popup);
                }
            }
            WebEvent::Failed(Failure::Renderer) => self.crash(id),
            WebEvent::Failed(Failure::Browser) => {
                self.env = EnvState::None;
                // All at once, so nobody's late news ends the next one.
                later(|| _ = super::each(|a| a.tabs.ids().into_iter().for_each(|id| a.crash(id))));
            }
            WebEvent::Download(d) => {
                self.download_news = !(self.panel.is_some() && self.section == Section::Downloads);
                match self.downloads.iter_mut().rev().find(|x| x.path == d.path && !x.done && !x.failed) {
                    Some(x) => *x = d,
                    None => self.downloads.push(d),
                }
            }
            WebEvent::Zoom(z) => t.zoom = z,
            WebEvent::Shortcut(a) => return self.action(a),
            WebEvent::Blocked => t.blocked = t.view.as_ref().map_or(0, |v| v.shared.blocked.get()),
            WebEvent::CloseRequested => return self.close_tab(id),
        }
        self.redraw();
    }

    fn nav_completed(&mut self, id: u64, ok: bool, canceled: bool, status: String) {
        self.rest_at = Some(self.seconds + 15);
        let visible = self.is_shown(id);
        let pane = self.pane(id);
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.busy = false;
        if canceled {
            // A download, a stop, or a newer navigation: the page underneath stays.
            t.loading = None;
        }
        if t.state != State::Reviving {
            let s = &self.stages[pane];
            if visible && s.visible && s.note.is_none() && s.show.done() {
                self.fade_stage(id);
            }
            return;
        }
        if ok || (canceled && t.loaded()) {
            self.restore_page(id);
        } else if visible && !canceled {
            // Keep the snapshot and offer another try.
            self.close_view(id);
            self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
            self.set_stage(id, true, Some((status, "Retry")), false);
        } else if visible {
            self.revived(id);
        }
    }

    /// The renderer died: the tab becomes a ghost with its last snapshot and a note.
    fn crash(&mut self, id: u64) {
        let Some(t) = self.tabs.get_mut(id) else { return };
        let (s, e) = t.state.step(Input::Crash);
        if e == Effect::Close && !t.blank() {
            t.state = s;
            app_info::log(&format!("tab {id} crashed"));
            self.close_view(id);
        }
    }

    /// `window.open` after a click: the new page keeps its link to the one that opened it.
    fn open_popup(&mut self, from: u64, url: &str, popup: Option<Popup>) {
        // The opener link needs both pages in one browser process at once, so the new tab's
        // controller is made right away and handed over.
        let (Some(p), EnvState::Ready(env)) = (popup, &self.env) else {
            return self.new_tab(Some(url), Some(from), true);
        };
        let env = env.clone();
        self.new_tab(Some(url), Some(from), true);
        win::kill_timer(self.main, T_REVIVE);
        let id = self.tabs.active;
        let r = self.tab_px(id);
        let main = self.main;
        let Some(t) = self.tabs.get_mut(id) else { return later(move || p.refuse()) };
        t.gen += 1;
        let gen = t.gen;
        let host = win::create(HOST, "", WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, WINDOW_EX_STYLE(0), r, Some(main));
        t.host = Some(host);
        self.controllers_made += 1;
        let (back, stage) = (self.theme.page.0, self.stages[self.pane(id)].hwnd);
        let hole = self.hole(r);
        later(move || {
            win::cut(host, r, hole);
            win::show(host, SW_SHOWNA);
            env.create_view(host, id, gen, move |v| {
                let Some(v) = v else {
                    p.refuse();
                    return post(Event::View(id, gen, None));
                };
                let v = Rc::new(v);
                many::with_tab(id, |a| {
                    match a.tabs.get_mut(id).filter(|t| t.gen == gen) {
                        Some(t) => {
                            t.view = Some(v.clone());
                            t.busy = true;
                            t.nav.pending = true;
                            later(move || {
                                win::set_pos(stage, Some(HWND_TOP), RECT::default(), SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                                v.set_background(back);
                                v.set_bounds(r.right - r.left, r.bottom - r.top);
                                v.set_visible(true);
                                p.attach(&v);
                            });
                        }
                        None => later(move || {
                            p.refuse();
                            v.close(|| ());
                        }),
                    }
                });
            });
        });
    }
}
