//! The life of a tab: opening, leaving, pausing, unloading, reviving, crashing.

use super::app::{App, EnvState, T_REVIVE, T_SCROLL};
use super::{later, make_thumbnail, post, Event, HOST};
use crate::app_info;
use crate::block::{self, matcher};
use crate::budget::policy;
use crate::ghost::{cache, scripts, PageState};
use crate::storage::settings::{ExtState, UnloadAfter};
use crate::tabs::history::Go;
use crate::tabs::state::{Effect, Input, Keep, State};
use crate::tabs::{Capture, Tab};
use crate::ui::chrome::{Closing, Look};
use crate::ui::{uia, wic, win, Act};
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
        // One empty tab is enough.
        if url.is_none() {
            if let Some(id) = self.tabs.list.iter().find(|t| t.blank()).map(|t| t.id) {
                self.activate(id);
                return self.start_edit();
            }
        }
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
            if url.is_none() {
                self.start_edit();
            }
        } else {
            self.redraw();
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
            self.tabs.list.clear();
            cache::remove(id);
            return self.begin_exit();
        }
        // Its picture stays behind and shrinks away.
        let selected = self.tabs.active == id;
        let look = Look::of(&self.tabs.list[i], selected);
        self.close_view(id);
        if self.tabs.get(id).is_some_and(|t| t.fullscreen) {
            self.set_fullscreen(false);
        }
        let t = self.tabs.list.remove(i);
        let after = i.checked_sub(1).and_then(|i| self.tabs.list.get(i)).map(|t| t.id);
        self.closing.iter_mut().filter(|c| c.after == Some(id)).for_each(|c| c.after = after);
        self.closing.push(Closing { look, after, since: Instant::now() });
        if self.drag.as_ref().is_some_and(|d| d.id == id) {
            (self.drag, self.press) = (None, None);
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
        win::kill_timer(self.main, T_REVIVE);
        self.switched = Some(Instant::now());
        self.tabs.active = id;
        self.tabs.touch(id);
        // The new tab first, so it's on screen before the old one is captured underneath.
        self.show_tab(id);
        self.leave(old);
        self.unload_beyond_cap();
        self.update_title();
        self.show_active_tab();
        uia::announce(self.main, Act::Tab(id));
    }

    fn show_tab(&mut self, id: u64) {
        let r = self.page_px();
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.left = None;
        t.audio_ended = None;
        if t.blank() {
            t.state = State::Live;
            return self.set_stage(false, None, false);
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
                    later(move || {
                        if was == State::WarmAudio {
                            v.set_low_memory(false);
                        } else if !captured {
                            v.resume();
                        }
                        win::set_pos(host, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                        v.set_bounds(r.right - r.left, r.bottom - r.top);
                        v.set_visible(true);
                    });
                }
                let url = t.url().to_string();
                self.sync_tracking(&url);
                self.hide_stage();
                self.focus_page();
            }
            Effect::Create => {
                if t.nav.current().is_some_and(|e| e.post) {
                    // Never send a form again by ourselves.
                    t.state = was;
                    return self.set_stage(true, Some(("This page was a form submission.".into(), "Reload")), false);
                }
                self.set_stage(true, None, true);
                self.kick();
                // A short wait, so stepping through tabs with Ctrl+Tab doesn't load each one.
                win::set_timer(self.main, T_REVIVE, 60);
            }
            _ => {}
        }
    }

    /// The tab is no longer visible: capture it, then pause, keep running or unload.
    fn leave(&mut self, id: u64) {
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
        later(move || {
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
                self.finish_exit();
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

    pub fn capture_active_for_exit(&mut self) -> bool {
        let id = self.tabs.active;
        let ready = self.tabs.get(id).is_some_and(|t| t.view.is_some() && t.loaded() && t.state == State::Live && !t.blank());
        if ready {
            self.capture(id, true);
        }
        ready
    }

    /// Brings the WebView in line with a hidden tab's state.
    fn settle(&mut self, id: u64) {
        let Some(t) = self.tabs.get(id) else { return };
        match (t.state, t.view.clone(), t.host) {
            (State::Warm, Some(_), _) => self.suspend(id),
            (State::WarmAudio, Some(v), Some(host)) => later(move || {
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
        later(move || {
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
        let visible = id == self.tabs.active;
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
        let active = self.tabs.active;
        let Some(t) = self.tabs.get_mut(id) else { return };
        let (v, host) = (t.view.take(), t.host.take());
        if v.is_none() && host.is_none() {
            return;
        }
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
        if id == active && !t.state.has_controller() && !self.exiting {
            let note = if t.state == State::Crashed { "Page crashed, click to reload." } else { "Unloaded, uses no memory." };
            self.set_stage(true, Some((note.into(), "Reload")), false);
        }
        later(move || {
            if let Some(v) = v {
                v.close();
            }
            if let Some(h) = host {
                win::destroy(h);
            }
        });
    }

    fn unload_beyond_cap(&mut self) {
        for id in policy::beyond_cap(&self.tabs.candidates()) {
            self.unload(id);
        }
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
    pub fn create_view_for_active(&mut self) {
        let id = self.tabs.active;
        let r = self.page_px();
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
                later(move || {
                    win::show(host, SW_SHOWNA);
                    env.create_view(host, id, gen, move |v| post(Event::View(id, gen, v)));
                });
            }
        }
    }

    fn got_view(&mut self, id: u64, gen: u32, view: Option<View>) {
        let r = self.page_px();
        let back = self.theme.page.0;
        let wanted = self.tabs.get(id).is_some_and(|t| t.gen == gen && t.host.is_some());
        let Some(v) = view.map(Rc::new) else {
            if wanted {
                self.close_view(id);
                self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
                self.env = EnvState::None;
                self.set_stage(true, Some(("The page couldn't be started.".into(), "Retry")), false);
            }
            return;
        };
        if !wanted {
            // The tab was closed or left while the controller was on its way.
            return later(move || v.close());
        }
        let stage = self.stage.hwnd;
        let mut folders = Vec::new();
        if !std::mem::replace(&mut self.ext_loaded, true) {
            folders = self.extensions.iter().map(|e| e.folder.clone()).collect();
        }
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
            for f in folders {
                let path = app_info::extensions_dir().join(&f);
                v.add_extension(&path.to_string_lossy(), move |r| post(Event::Extension(f, r)));
            }
            if !v.navigate(&url) {
                post(Event::Web(id, gen, WebEvent::NavCompleted { ok: false, canceled: false, status: "That address isn't valid".into() }));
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
        if id == self.tabs.active {
            self.fade_stage();
            win::set_timer(self.main, T_SCROLL, 500);
        }
        self.redraw();
    }

    pub fn retry_scroll(&mut self) {
        let Some(t) = self.tabs.current() else { return };
        if let (true, Some(reached), Some(v)) = (t.restore, t.reached, t.view.clone()) {
            let js = scripts::retry_scroll(&t.page, reached);
            later(move || v.script(&js, |_| ()));
        }
    }

    /// Some pages never finish loading. Four seconds after the document is ready is enough.
    pub fn check_slow_revive(&mut self) {
        let id = self.tabs.active;
        if self.tabs.get(id).is_some_and(|t| t.state == State::Reviving && t.dom_ready.is_some_and(|d| d.elapsed().as_secs() >= 4)) {
            self.restore_page(id);
        }
    }

    // ---- the stage ----

    /// Covers the page area: the snapshot if there is one, plus a spinner or a note.
    fn set_stage(&mut self, picture: bool, note: Option<(String, &'static str)>, spinner: bool) {
        let r = self.page_px();
        let id = self.tabs.active;
        let ok = picture && self.tabs.get(id).is_some_and(|t| t.snap_url.as_deref() == Some(t.url()));
        self.stage.image = if ok {
            let to = if self.theme.dark { 0 } else { 255 };
            wic::snapshot(&self.gfx.wic, &cache::snapshot(id).to_string_lossy(), r.right - r.left, to, 0.15)
        } else {
            None
        };
        (self.stage.note, self.stage.spinner, self.stage.visible, self.stage.since) = (note, spinner, true, Instant::now());
        self.stage.show.snap(1.0);
        self.stage.fx.clear();
        let h = self.stage.hwnd;
        later(move || {
            win::set_alpha(h, 255);
            win::set_pos(h, Some(HWND_TOP), r, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            win::invalidate(h, None);
        });
    }

    pub fn hide_stage(&mut self) {
        self.stage.visible = false;
        self.stage.image = None;
        self.stage.note = None;
        self.stage.spinner = false;
        self.stage.nodes.clear();
        let h = self.stage.hwnd;
        later(move || win::show(h, SW_HIDE));
    }

    /// Cross-fades from what covers the page to the page.
    pub fn fade_stage(&mut self) {
        if !self.stage.visible {
            return self.focus_page();
        }
        self.stage.spinner = false;
        self.stage.show.go(0.0);
        if self.stage.show.x == 0.0 {
            self.hide_stage();
            self.focus_page();
        }
        self.kick();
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
    fn sync_tracking(&mut self, url: &str) {
        let on = !matcher::host(url).is_some_and(|h| block::rules(|r| r.page(&h).allowed));
        let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) else { return };
        if self.tracking.replace(on) != Some(on) {
            later(move || v.set_tracking_prevention(on));
        }
    }

    /// The choice counts for the whole site, and only for new loads: reload its tabs that run.
    fn site_changed(&mut self, host: &str) {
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
                self.create_view_for_active();
            }
            Event::Env(None) => {
                (self.env, self.scheme) = (EnvState::None, None);
                let id = self.tabs.active;
                self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
                self.set_stage(true, Some(("WebView2 couldn't start.".into(), "Retry")), false);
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
            Event::Update(u) => {
                app_info::log(&format!("update: {u:?}"));
                self.update = u;
                self.redraw();
            }
            Event::Sample(list, frames) => self.sampled(list, frames),
            Event::Extension(folder, r) => self.got_extension(&folder, r),
            Event::Menu(id, item) => self.menu_chosen(id, item),
            Event::Script(s) => self.script_result = Some(s),
        }
    }

    fn got_extension(&mut self, folder: &str, r: Result<String, String>) {
        let Some(e) = self.extensions.iter_mut().find(|e| e.folder == folder) else { return };
        match r {
            Ok(id) => {
                let off = e.state == ExtState::Off;
                e.id = Some(id.clone());
                if let (true, Some(v)) = (off, self.tabs.list.iter().find_map(|t| t.view.clone())) {
                    later(move || v.change_extension(&id, Some(false)));
                }
            }
            Err(m) => e.error = Some(m),
        }
    }

    fn web_event(&mut self, id: u64, e: WebEvent) {
        let visible = id == self.tabs.active;
        let Some(t) = self.tabs.get_mut(id) else { return };
        match e {
            WebEvent::NavStarting(url) => {
                t.busy = true;
                t.blocked = 0;
                t.loading = Some(url.clone());
                t.dom_ready = None;
                let lite = self.lite_for(&url);
                self.tabs.get_mut(id).into_iter().for_each(|t| t.lite = lite);
                if visible {
                    self.sync_tracking(&url);
                }
            }
            WebEvent::ContentLoading => {
                t.icon_asks = 0;
                // Pages expect white paper unless they say otherwise, in dark mode too.
                if let Some(v) = t.view.clone() {
                    later(move || v.set_background(0xffffff));
                }
                // A first visit has no snapshot to fade from: show the page as it arrives.
                if visible && t.state == State::Reviving && !t.restore {
                    (t.state, _) = t.state.step(Input::Loaded);
                    self.fade_stage();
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
                if visible {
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
                for id in self.tabs.ids() {
                    self.crash(id);
                }
            }
            WebEvent::Download(d) => {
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
        let visible = id == self.tabs.active;
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.busy = false;
        if canceled {
            // A download, a stop, or a newer navigation: the page underneath stays.
            t.loading = None;
        }
        if t.state != State::Reviving {
            if visible && self.stage.visible && self.stage.note.is_none() && self.stage.show.done() {
                self.fade_stage();
            }
            return;
        }
        if ok || (canceled && t.loaded()) {
            self.restore_page(id);
        } else if visible && !canceled {
            // Keep the snapshot and offer another try.
            self.close_view(id);
            self.tabs.get_mut(id).into_iter().for_each(|t| t.state = State::Ghost);
            self.set_stage(true, Some((status, "Retry")), false);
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
        let r = self.page_px();
        let main = self.main;
        let Some(t) = self.tabs.get_mut(id) else { return later(move || p.refuse()) };
        t.gen += 1;
        let gen = t.gen;
        let host = win::create(HOST, "", WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, WINDOW_EX_STYLE(0), r, Some(main));
        t.host = Some(host);
        self.controllers_made += 1;
        let (back, stage) = (self.theme.page.0, self.stage.hwnd);
        later(move || {
            win::show(host, SW_SHOWNA);
            env.create_view(host, id, gen, move |v| {
                let Some(v) = v else {
                    p.refuse();
                    return post(Event::View(id, gen, None));
                };
                super::with_app(|a| {
                    let v = Rc::new(v);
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
                            v.close();
                        }),
                    }
                });
            });
        });
    }
}
