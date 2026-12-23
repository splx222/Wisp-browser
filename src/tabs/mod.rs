//! The tab model and the list of tabs.
#![forbid(unsafe_code)]

pub mod history;
pub mod state;

use crate::budget::policy::Candidate;
use crate::ghost::PageState;
use crate::storage::session::SavedTab;
use crate::ui::gfx::Icon;
use crate::web::View;
use history::NavList;
use state::State;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use windows::Win32::Foundation::HWND;

thread_local! {
    /// The highest id so far and a count of tab switches. One for all windows.
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static CLOCK: Cell<u64> = const { Cell::new(0) };
}

/// A snapshot and state capture that hasn't finished yet.
pub struct Capture {
    pub picture: bool,
    pub state: bool,
    pub since: Instant,
}

impl Capture {
    pub fn done(&self) -> bool {
        self.picture && self.state
    }
}

pub struct Tab {
    pub id: u64,
    pub state: State,
    /// Goes up whenever a controller is asked for or let go, so late events can be told apart.
    pub gen: u32,
    pub view: Option<Rc<View>>,
    /// Exists from the moment a controller is asked for.
    pub host: Option<HWND>,
    pub nav: NavList,
    /// Where the page is going, until its history entry arrives.
    pub loading: Option<String>,
    pub busy: bool,
    pub title: String,
    pub icon: Option<Rc<Icon>>,
    /// How often the page was asked for an icon it didn't bring by itself.
    pub icon_asks: u8,
    pub page: PageState,
    pub zoom: f64,
    pub pinned: bool,
    pub keep_alive: bool,
    pub audio: bool,
    pub audio_ended: Option<Instant>,
    pub fullscreen: bool,
    pub devtools: bool,
    pub suspended: bool,
    pub capture: Option<Capture>,
    /// The page is being revived: put scroll and text back once it's there.
    pub restore: bool,
    pub dom_ready: Option<Instant>,
    /// The restore script ran and reached this scroll position.
    pub reached: Option<f64>,
    pub left: Option<Instant>,
    pub last_used: u64,
    /// The page the snapshot file shows.
    pub snap_url: Option<String>,
    pub thumb: Option<Rc<Vec<u8>>>,
    pub blocked: u32,
    pub lite: bool,
    /// Memory of its renderers in MB, and whether they're shared.
    pub memory: Option<(u32, bool)>,
    /// Its main frame in the process list.
    pub frame: Option<u32>,
    /// Typed into an empty tab, but not sent off yet.
    pub draft: String,
    /// Saved sign-ins for the form on its page.
    pub keys: u8,
}

impl Tab {
    pub fn new(id: u64) -> Tab {
        Tab {
            id,
            state: State::Ghost,
            gen: 0,
            view: None,
            host: None,
            nav: NavList::default(),
            loading: None,
            busy: false,
            title: String::new(),
            icon: None,
            icon_asks: 0,
            page: PageState::default(),
            zoom: 1.0,
            pinned: false,
            keep_alive: false,
            audio: false,
            audio_ended: None,
            fullscreen: false,
            devtools: false,
            suspended: false,
            capture: None,
            restore: false,
            dom_ready: None,
            reached: None,
            left: None,
            last_used: 0,
            snap_url: None,
            thumb: None,
            blocked: 0,
            lite: false,
            memory: None,
            frame: None,
            draft: String::new(),
            keys: 0,
        }
    }

    pub fn url(&self) -> &str {
        self.loading.as_deref().or_else(|| self.nav.current().map(|e| e.url.as_str())).unwrap_or("")
    }

    /// A new tab nobody has typed into yet.
    pub fn blank(&self) -> bool {
        self.url().is_empty()
    }

    pub fn name(&self) -> String {
        match (&*self.title, self.url()) {
            ("", "") => "New tab".into(),
            ("", u) => crate::window::input::domain(u),
            (t, _) => t.into(),
        }
    }

    /// Must keep running when hidden.
    pub fn exempt(&self) -> bool {
        let audio = self.audio || self.audio_ended.is_some_and(|t| t.elapsed().as_secs() < 10);
        let downloading = self.view.as_ref().is_some_and(|v| v.shared.downloading());
        self.keep_alive || audio || downloading || self.fullscreen || self.devtools || self.site_kept()
    }
    /// Its site is on the list of those that are never unloaded.
    pub fn site_kept(&self) -> bool {
        crate::block::matcher::host(self.url()).is_some_and(|h| crate::block::rules(|r| r.sites.get(&h).keep))
    }

    pub fn loaded(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.shared.loaded.get())
    }

    pub fn save(&self) -> SavedTab {
        SavedTab {
            id: self.id,
            title: self.title.clone(),
            nav: self.nav.clone(),
            page: self.page.clone(),
            zoom: self.zoom,
            pinned: self.pinned,
            keep_alive: self.keep_alive,
        }
    }

    pub fn from_saved(s: SavedTab) -> Tab {
        NEXT.set(NEXT.get().max(s.id));
        Tab {
            title: s.title,
            nav: s.nav,
            page: s.page,
            zoom: if s.zoom > 0.1 { s.zoom } else { 1.0 },
            pinned: s.pinned,
            keep_alive: s.keep_alive,
            ..Tab::new(s.id)
        }
    }
}

/// All tabs, pinned ones first, and which one is visible.
#[derive(Default)]
pub struct TabList {
    pub list: Vec<Tab>,
    pub active: u64,
    /// Closed tabs and where they stood, newest last.
    pub closed: Vec<(usize, SavedTab)>,
    /// The id given out last here.
    newest: u64,
}

impl TabList {
    pub fn get(&self, id: u64) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }
    pub fn current(&self) -> Option<&Tab> {
        self.get(self.active)
    }
    pub fn index(&self, id: u64) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }
    pub fn ids(&self) -> Vec<u64> {
        self.list.iter().map(|t| t.id).collect()
    }
    fn pinned(&self) -> usize {
        self.list.iter().filter(|t| t.pinned).count()
    }

    pub fn fresh_id(&mut self) -> u64 {
        let top = self.list.iter().map(|t| t.id).chain(self.closed.iter().map(|t| t.1.id)).max().unwrap_or(0);
        self.newest = NEXT.get().max(top) + 1;
        NEXT.set(self.newest);
        self.newest
    }

    /// The id given out last.
    pub fn newest(&self) -> u64 {
        self.newest
    }

    /// Marks a tab as the most recently used one.
    pub fn touch(&mut self, id: u64) {
        let c = CLOCK.get() + 1;
        CLOCK.set(c);
        if let Some(t) = self.get_mut(id) {
            t.last_used = c;
        }
    }

    /// Inserts next to the tab it came from, or at the end; never among the pinned ones.
    pub fn insert(&mut self, tab: Tab, after: Option<u64>) {
        let at = after.and_then(|a| self.index(a)).map_or(self.list.len(), |i| i + 1);
        let (lo, hi) = if tab.pinned { (0, self.pinned()) } else { (self.pinned(), self.list.len()) };
        self.list.insert(at.clamp(lo, hi), tab);
    }

    /// Moves a tab, keeping pinned tabs together at the start.
    pub fn move_to(&mut self, id: u64, to: usize) -> bool {
        let Some(from) = self.index(id) else { return false };
        let p = self.pinned();
        let (lo, hi) = if self.list[from].pinned { (0, p - 1) } else { (p, self.list.len() - 1) };
        let to = to.clamp(lo, hi);
        if from != to {
            let t = self.list.remove(from);
            self.list.insert(to, t);
        }
        from != to
    }

    pub fn set_pinned(&mut self, id: u64, on: bool) {
        let Some(i) = self.index(id) else { return };
        let mut t = self.list.remove(i);
        t.pinned = on;
        let at = self.pinned();
        self.list.insert(at, t);
    }

    pub fn candidates(&self) -> Vec<Candidate> {
        self.list
            .iter()
            .map(|t| Candidate {
                id: t.id,
                warm: t.state == State::Warm,
                suspended: t.suspended,
                exempt: t.exempt(),
                last_used: t.last_used,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: u64, pinned: &[u64]) -> TabList {
        let mut l = TabList::default();
        for id in 1..=n {
            l.list.push(Tab { pinned: pinned.contains(&id), ..Tab::new(id) });
        }
        l
    }

    #[test]
    fn pinned_tabs_stay_in_front() {
        let mut l = list(5, &[1, 2]);
        assert!(l.move_to(5, 0));
        assert_eq!(l.ids(), [1, 2, 5, 3, 4]);
        l.move_to(1, 4);
        assert_eq!(l.ids(), [2, 1, 5, 3, 4]);
        l.set_pinned(4, true);
        assert_eq!(l.ids(), [2, 1, 4, 5, 3]);
        l.set_pinned(2, false);
        assert_eq!(l.ids(), [1, 4, 2, 5, 3]);
        l.insert(Tab::new(9), Some(1));
        assert_eq!(l.ids(), [1, 4, 9, 2, 5, 3]);
        l.insert(Tab::new(10), None);
        assert_eq!(l.ids().last(), Some(&10));
    }

    #[test]
    fn ids_never_repeat() {
        let mut l = list(3, &[]);
        l.closed.push((0, SavedTab { id: 8, ..Default::default() }));
        assert_eq!(l.fresh_id(), 9);
        assert_eq!(l.fresh_id(), 10);
    }

    #[test]
    fn saving_keeps_what_a_ghost_needs() {
        let mut t = Tab::new(3);
        t.nav.push("https://x.org/a", "X", Some(1));
        t.page.y = 500.0;
        t.keep_alive = true;
        let b = Tab::from_saved(t.save());
        assert_eq!((b.url(), b.page.y, b.keep_alive, b.state), ("https://x.org/a", 500.0, true, State::Ghost));
    }
}
