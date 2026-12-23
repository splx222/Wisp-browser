//! What's around the pages: extensions, saved sign-ins, the small question card, the strip that
//! moves the window, updates and the list of sites that are never unloaded.

use super::app::{App, Kind};
use super::{later, post, Event};
use crate::app_info::{self, options};
use crate::block::{self, matcher};
use crate::ext::{self, Extension, Source};
use crate::ghost::scripts;
use crate::storage::settings::{ExtState, Layout};
use crate::storage::vault::{self, Login};
use crate::storage::{history, signins};
use crate::ui::popups::Ask;
use crate::ui::win::{self, MenuItem};
use crate::ui::{chrome, Act, Rect, Section};
use crate::update::Update;
use crate::web::View;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTTOP};

/// What the card over the page is about.
pub enum Asked {
    Store(Source),
    Login(Login),
    Note,
}

/// Menu items for accounts start here.
pub const ACCOUNTS: usize = 1000;

impl App {
    fn any_view(&self) -> Option<Rc<View>> {
        self.tabs.current().and_then(|t| t.view.clone()).or_else(|| self.tabs.list.iter().find_map(|t| t.view.clone()))
    }

    // ---- the card ----

    pub fn ask(&mut self, ask: Ask, about: Asked, secs: u64) {
        self.asked = Some((ask, about));
        self.ask_until = self.seconds + secs;
        if self.ask.is_none() {
            let p = self.pop(Kind::Ask);
            self.ask = Some(p);
        }
        self.place_popups();
        if let Some(p) = &mut self.ask {
            p.fx.clear();
            p.redraw();
            let h = p.hwnd;
            self.show_pop(h, false, None);
        }
    }
    pub fn note(&mut self, title: &str, detail: &str) {
        self.ask(Ask { title: title.into(), detail: detail.into(), buttons: Vec::new() }, Asked::Note, 6);
    }
    pub fn close_ask(&mut self) {
        if let Some(p) = self.ask.take() {
            // The text stays until it has faded; what it was about goes now.
            if let Some(a) = &mut self.asked {
                a.1 = Asked::Note;
            }
            self.send_off(p);
        }
    }

    pub fn ask_answered(&mut self, act: Act) {
        let Some((_, about)) = &mut self.asked else { return };
        let about = std::mem::replace(about, Asked::Note);
        match (act, about) {
            (Act::AskAdd, Asked::Store(s)) => self.add_extension(s),
            (Act::AskSave, Asked::Login(l)) => {
                let site = l.site.clone();
                if vault::put(l) {
                    self.close_ask();
                } else {
                    self.note("The password couldn't be saved.", "");
                }
                self.count_keys(&site);
            }
            (Act::AskNever, Asked::Login(l)) => {
                block::rules(|r| {
                    r.sites.change(&l.site, |s| s.no_passwords = true);
                    r.sites.save();
                });
                self.close_ask();
            }
            (_, Asked::Store(s)) => {
                self.store_seen = Some(s);
                self.close_ask();
            }
            _ => self.close_ask(),
        }
    }

    // ---- extensions ----

    pub fn find_extensions(&mut self) {
        let Ok(dir) = std::fs::read_dir(app_info::extensions_dir()) else { return };
        for e in dir.flatten() {
            self.read_extension(&e.file_name().to_string_lossy());
        }
        self.extensions.sort_by_key(|e| e.name.to_lowercase());
    }
    /// Puts a folder on the list, instead of what was there under its name.
    fn read_extension(&mut self, folder: &str) -> bool {
        let state = self.settings.extensions.get(folder).copied().unwrap_or(ExtState::On);
        if state == ExtState::Removed || folder.ends_with(".new") {
            return false;
        }
        let Some((mut e, icon)) = Extension::read(&app_info::extensions_dir().join(folder), state) else { return false };
        e.icon = icon.and_then(|i| self.decode_icon(&i));
        self.extensions.retain(|x| x.folder != folder);
        self.extensions.push(e);
        true
    }

    /// Hands the engine the folders it hasn't seen yet. Needs a page, any page.
    pub fn load_extensions(&mut self, v: &Rc<View>) {
        for e in self.extensions.iter_mut().filter(|e| !e.given) {
            e.given = true;
            let (v, f) = (v.clone(), e.folder.clone());
            later(move || {
                let path = app_info::extensions_dir().join(&f);
                v.add_extension(&path.to_string_lossy(), move |r| post(Event::Extension(f, r)));
            });
        }
    }
    pub fn got_extension(&mut self, folder: &str, r: Result<String, String>) {
        let new = self.ext_new.take_if(|n| n == folder).is_some();
        let Some(e) = self.extensions.iter_mut().find(|e| e.folder == folder) else { return };
        let name = e.name.clone();
        match r {
            Ok(id) => {
                let off = e.state == ExtState::Off;
                e.id = Some(id.clone());
                e.error = None;
                let reach = e.reach;
                if let (true, Some(v)) = (off, self.any_view()) {
                    later(move || v.change_extension(&id, Some(false)));
                }
                if new {
                    self.note(&format!("{name} is added"), &format!("{reach}. Pages that are open need a reload."));
                }
            }
            Err(m) => {
                let text = format!("Didn't load: {m}");
                e.error = Some(text.clone());
                if new {
                    self.note(&name, &text);
                }
            }
        }
    }

    pub fn add_extension(&mut self, from: Source) {
        self.ask(Ask { title: "Adding the extension\u{2026}".into(), detail: String::new(), buttons: Vec::new() }, Asked::Note, 120);
        super::add_extension(from, self.runtime.clone());
    }
    /// It's unpacked, or it didn't work.
    pub fn extension_added(&mut self, r: Result<String, &'static str>) {
        match r {
            Ok(folder) => {
                self.settings.extensions.remove(&folder);
                self.save_settings();
                if !self.read_extension(&folder) {
                    return self.note("That isn't an extension Wisp can open.", "");
                }
                match self.any_view() {
                    Some(v) => {
                        self.ext_new = Some(folder);
                        self.load_extensions(&v);
                    }
                    None => self.note("The extension is added", "It starts with the next page you open."),
                }
            }
            Err(why) => self.note("The extension wasn't added", why),
        }
        self.place_popups();
        self.redraw();
    }

    pub fn change_extension(&mut self, i: usize, remove: bool) {
        let Some(e) = self.extensions.get_mut(i) else { return };
        e.state = match (remove, e.state) {
            (true, _) => ExtState::Removed,
            (_, ExtState::On) => ExtState::Off,
            _ => ExtState::On,
        };
        self.settings.extensions.insert(e.folder.clone(), e.state);
        let (id, on, folder) = (e.id.clone(), e.state == ExtState::On, e.folder.clone());
        if let (Some(id), Some(v)) = (id, self.any_view()) {
            later(move || v.change_extension(&id, (!remove).then_some(on)));
        }
        if remove {
            self.extensions.remove(i);
            // From a store, so there's nothing of the user's own in it.
            if folder.len() == 32 && folder.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
                let _ = std::fs::remove_dir_all(app_info::extensions_dir().join(folder));
            }
            self.place_popups();
        }
    }

    /// On the store page of an extension: offer to add it.
    pub fn check_store(&mut self) {
        let now = self.tabs.current().and_then(|t| ext::in_store(t.url()));
        let about = match &self.asked {
            Some((_, Asked::Store(s))) if self.ask.is_some() => Some(s.clone()),
            _ => None,
        };
        if now.is_none() {
            self.store_seen = None;
        }
        if now == about {
            return;
        }
        if about.is_some() {
            self.close_ask();
        }
        let Some(s) = now else { return };
        let have = match &s {
            Source::Chrome(id) | Source::Edge(id) => self.extensions.iter().any(|e| e.folder == *id),
            Source::File(_) => true,
        };
        if have || self.store_seen.as_ref() == Some(&s) || (self.ask.is_some() && about.is_none()) {
            return;
        }
        self.store_seen = Some(s.clone());
        let ask = Ask {
            title: "Add this extension to Wisp?".into(),
            detail: "Wisp gets it from this store and switches it on. The store's own button is for other browsers.".into(),
            buttons: vec![("Add to Wisp", Act::AskAdd), ("Not now", Act::AskClose)],
        };
        self.ask(ask, Asked::Store(s), u64::MAX / 2);
    }

    pub fn toggle_exts(&mut self) {
        if self.exts.is_some() {
            return self.close_exts();
        }
        self.close_panel();
        self.close_finder();
        self.hide_card();
        // It would lie on top of the list.
        if matches!(self.asked, Some((_, Asked::Note))) {
            self.close_ask();
        }
        let p = self.pop(Kind::Exts);
        let h = p.hwnd;
        self.exts = Some(p);
        self.place_popups();
        let active = !self.quiet();
        self.show_pop(h, active, None);
    }
    pub fn close_exts(&mut self) {
        if let Some(p) = self.exts.take() {
            self.exts_left = Some(std::time::Instant::now());
            self.send_off(p);
            self.refocus();
        }
    }
    /// Under its button, wherever that is.
    pub fn exts_rect(&self) -> Rect {
        let (w, h) = self.size();
        let tall = crate::ui::popups::exts_height(self);
        let r = match self.settings.layout {
            Layout::Top => Rect::new(w - crate::ui::popups::EXTS_W - 8.0, chrome::TOP + 2.0, crate::ui::popups::EXTS_W, tall),
            Layout::Side => Rect::new(8.0, 40.0, crate::ui::popups::EXTS_W, tall),
        };
        Rect { x: r.x.max(8.0), w: r.w.min(w - 16.0), h: r.h.min(h - r.y - 8.0), ..r }
    }

    // ---- sign-ins ----

    /// A sign-in was sent off on a page.
    pub fn login_sent(&mut self, site: String, user: String, password: String) {
        if !self.settings.save_passwords || block::rules(|r| r.sites.get(&site).no_passwords) {
            return;
        }
        let known = vault::find(&site);
        let new = Login { site, user, password, used: history::now() };
        if known.iter().any(|l| l.user == new.user && l.password == new.password) {
            vault::put(new);
            return;
        }
        let who = if new.user.is_empty() { new.site.clone() } else { format!("{} on {}", new.user, new.site) };
        let title = if known.iter().any(|l| l.user == new.user) { "Save the new password?" } else { "Save this password?" };
        let ask = Ask {
            title: title.into(),
            detail: format!("{who}. It stays on this PC, encrypted for your Windows account."),
            buttons: vec![("Save", Act::AskSave), ("Not now", Act::AskClose), ("Never here", Act::AskNever)],
        };
        self.ask(ask, Asked::Login(new), 90);
    }

    fn count_keys(&mut self, site: &str) {
        let n = vault::find(site).len().min(99) as u8;
        for t in &mut self.tabs.list {
            if t.view.is_some() && vault::site(t.url()).as_deref() == Some(site) {
                t.keys = n;
            }
        }
        self.redraw();
    }

    /// A page has a password field: fill in what was used there last.
    pub fn form_seen(&mut self, id: u64, site: &str) {
        if !self.settings.save_passwords {
            return;
        }
        let list = vault::find(site);
        let Some(t) = self.tabs.get_mut(id) else { return };
        t.keys = list.len().min(99) as u8;
        if let (Some(l), Some(v)) = (list.first(), t.view.clone()) {
            let js = scripts::fill(site, &l.user, &l.password, false);
            later(move || v.script(&js, |_| ()));
        }
    }

    /// The accounts saved for the visible site.
    pub fn key_menu(&mut self, at: POINT) {
        let Some(site) = self.tabs.current().and_then(|t| vault::site(t.url())) else { return };
        let mut list: Vec<MenuItem> = vault::find(&site)
            .iter()
            .enumerate()
            .map(|(i, l)| MenuItem { id: ACCOUNTS + i, text: if l.user.is_empty() { "(no name)".into() } else { l.user.replace('&', "&&") }, checked: false, enabled: true })
            .collect();
        list.push(MenuItem { id: 0, text: String::new(), checked: false, enabled: true });
        list.push(MenuItem { id: 19, text: "Manage passwords".into(), checked: false, enabled: true });
        self.open_menu(self.tabs.active, at, list);
    }
    pub fn fill_account(&mut self, id: u64, i: usize) {
        let Some(t) = self.tabs.get(id) else { return };
        let (Some(site), Some(v)) = (vault::site(t.url()), t.view.clone()) else { return };
        if let Some(l) = vault::find(&site).into_iter().nth(i) {
            let js = scripts::fill(&site, &l.user, &l.password, true);
            later(move || v.script(&js, |_| ()));
            vault::put(Login { used: history::now(), ..l });
        }
    }

    /// The names for the list in the panel; the passwords stay in the file.
    pub fn read_logins(&mut self) {
        self.login_shown = None;
        self.logins = vault::load().into_iter().map(|l| (l.site.clone(), l.user.clone())).collect();
    }
    fn password_of(&self, i: usize) -> Option<String> {
        let (site, user) = self.logins.get(i)?;
        vault::load().into_iter().find(|l| l.site == *site && l.user == *user).map(|l| l.password)
    }
    pub fn login_act(&mut self, act: Act) {
        match act {
            Act::LoginShow(i) => {
                let i = i as usize;
                let again = self.login_shown.take().is_some_and(|s| s.0 == i);
                self.login_shown = if again { None } else { self.password_of(i).map(|p| (i, p)) };
            }
            Act::LoginCopy(i) => {
                if let Some(p) = self.password_of(i as usize) {
                    let n = win::copy_secret(self.main, &p);
                    self.copied = Some((i as usize, n, self.seconds + 30));
                }
            }
            Act::LoginRemove(i) => {
                if let Some((site, user)) = self.logins.get(i as usize).cloned() {
                    vault::forget(&site, &user);
                    self.read_logins();
                    self.count_keys(&site);
                }
            }
            _ => {}
        }
        self.redraw();
    }

    // ---- staying signed in ----

    /// Puts cookies aside that would end with the browser. At the end, Wisp waits for it.
    pub fn save_signins(&mut self) {
        if !self.settings.stay_signed {
            return;
        }
        let Some(v) = self.any_view() else { return };
        self.signing_off = self.exiting && !self.gone;
        later(move || {
            v.ask("Storage.getCookies", "{}", |json| {
                signins::keep(&json);
                post(Event::SignedOff);
            });
        });
    }

    // ---- the strip along the top ----

    /// How many pixels of the page's top move the window. None where the frame is above the page.
    pub fn grip(&self) -> i32 {
        if self.settings.layout == Layout::Side && !self.fullscreen { (chrome::GRIP * self.scale).round() as i32 } else { 0 }
    }
    pub fn send_grip(&self, id: u64) {
        if let Some(v) = self.tabs.get(id).and_then(|t| t.view.clone()) {
            let px = self.grip();
            later(move || v.set_grip(px));
        }
    }
    pub fn grip_changed(&mut self) {
        let now = self.grip();
        if std::mem::replace(&mut self.grip_said, now) != now {
            self.shown().into_iter().for_each(|id| self.send_grip(id));
            if now == 0 {
                self.strip_hover(false);
            }
        }
    }
    /// Shows how far down it reaches while the pointer is in it.
    pub fn strip_hover(&mut self, on: bool) {
        match (on && self.grip() > 0, self.line.is_some()) {
            (true, false) => {
                let p = self.pop(Kind::Line);
                let h = p.hwnd;
                self.line = Some(p);
                self.place_popups();
                self.show_pop(h, false, None);
            }
            (false, true) => {
                let p = self.line.take();
                p.into_iter().for_each(|p| self.send_off(p));
            }
            _ => {}
        }
    }
    pub fn strip_drag(&mut self, id: u64, y: f32) {
        self.strip_hover(false);
        if self.grip() == 0 || !self.is_shown(id) || y > self.grip() as f32 {
            return;
        }
        app_info::log("the strip is dragged");
        // A page can claim anything, but not hold the button down.
        if !win::mouse_down() && !options().automation {
            return;
        }
        let (main, top) = (self.main, y < 5.0 * self.scale && !self.maximized);
        later(move || super::drag_window(main, if top { HTTOP } else { HTCAPTION }));
    }
    /// Whether an empty part of the stage belongs to that strip.
    pub fn stage_moves(&self, h: HWND, x: i32, y: i32) -> bool {
        let p = win::to_client(h, x, y);
        self.is_stage(h) && p.y < self.grip() && self.under(h, p.x, p.y).is_none()
    }

    // ---- never unload ----

    pub fn keep_site(&mut self, host: &str, on: bool) {
        block::rules(|r| {
            r.sites.change(host, |s| s.keep = on);
            r.sites.save();
        });
        self.check_paused();
        self.redraw();
    }
    pub fn current_site(&self) -> Option<String> {
        self.tabs.current().and_then(|t| matcher::host(t.url())).map(|h| matcher::registrable(&h).to_string())
    }

    // ---- updates ----

    /// Once after the start and once a day, unless that's switched off.
    pub fn look_for_update(&mut self) {
        let test = options().automation && options().update_from.is_none();
        if self.settings.auto_update && !test && !self.update.busy() && !matches!(self.update, Update::Ready(_)) {
            super::look_for_update();
        }
    }
    /// The arrow: get it, put it in place and start it, all in one click.
    pub fn upgrade(&mut self) {
        match self.update {
            Update::Available(_) => {
                self.upgrading = true;
                super::find_update();
            }
            Update::Ready(_) => self.update_clicked(),
            _ => {}
        }
    }
    pub fn update_said(&mut self, u: Update) {
        app_info::log(&format!("update: {u:?}"));
        self.update = u;
        let ready = matches!(self.update, Update::Ready(_));
        if !self.update.busy() && std::mem::take(&mut self.upgrading) {
            // Not in the middle of a song or a download; then the arrow waits for another click.
            let quiet = self.noisy_at == 0 || self.seconds > self.noisy_at + 2;
            if ready && quiet {
                return self.update_clicked();
            }
            if let Update::Failed(why) = &self.update {
                let why = why.clone();
                self.note("The update didn't work", &why);
            }
        }
        // The arrow, in every window.
        later(|| {
            super::each(|a| {
                a.place_edit();
                a.redraw();
            });
        });
    }

    // ---- every second ----

    /// `lead`: this window also does what's needed only once.
    pub fn tidy_extras(&mut self, lead: bool) {
        if self.ask.is_some() && self.seconds > self.ask_until {
            self.close_ask();
        }
        if let Some((_, n, until)) = self.copied {
            if self.seconds >= until {
                // Only if it's still ours.
                if win::clipboard_number() == n {
                    win::copy_secret(self.main, "");
                }
                self.copied = None;
                self.redraw();
            }
        }
        if self.line.is_some() && !self.quiet() && !win::pointer_is_ours(self.main) {
            self.strip_hover(false);
        }
        if lead && (self.seconds == 12 || self.seconds.is_multiple_of(86_400)) {
            self.look_for_update();
        }
        if lead && self.seconds.is_multiple_of(60) {
            self.save_signins();
        }
    }

    pub fn open_section(&mut self, s: Section) {
        self.close_exts();
        self.open_panel(s);
    }
}
