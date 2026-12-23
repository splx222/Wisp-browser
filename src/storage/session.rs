use crate::ghost::PageState;
use crate::tabs::history::NavList;
use serde::{Deserialize, Serialize};

pub const FILE: &str = "session.json";

/// One tab as it's written to disk: ghost state only, never a password or card field.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    /// Names the snapshot files.
    pub id: u64,
    pub title: String,
    pub nav: NavList,
    pub page: PageState,
    pub zoom: f64,
    pub pinned: bool,
    pub keep_alive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Saved for a restart after an update: comes back even if tabs normally don't.
    pub resume: bool,
    pub active: usize,
    /// The two tabs that share the screen and how much of it the left one has.
    pub split: Option<(usize, usize, f32)>,
    pub tabs: Vec<SavedTab>,
}

impl Session {
    pub fn load() -> Self {
        let mut s: Session = super::load(FILE);
        s.tabs.retain(|t| t.nav.current().is_some());
        s.active = s.active.min(s.tabs.len().saturating_sub(1));
        s
    }
    pub fn save(&self) {
        super::save(FILE, self);
    }
    pub fn forget() {
        super::remove(FILE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ghost::Field;

    #[test]
    fn round_trip_through_a_file() {
        let mut nav = NavList::default();
        nav.push("https://a.com/", "A", Some(4));
        nav.push("https://b.com/ü?q=\"x\"", "B — \u{1f47b}", None);
        nav.index = 0;
        nav.entries[1].post = true;
        let tab = SavedTab {
            id: 77,
            title: "A".into(),
            nav,
            page: PageState {
                x: 0.0,
                y: 1234.5,
                fields: vec![Field { key: "#q".into(), value: "hello\nworld".into(), checked: None }],
            },
            zoom: 1.25,
            pinned: true,
            keep_alive: false,
        };
        let s = Session { resume: true, split: Some((0, 1, 0.5)), active: 1, tabs: vec![tab, SavedTab::default()] };
        let file = std::env::temp_dir().join(format!("wisp-session-test-{}.json", std::process::id()));
        std::fs::write(&file, serde_json::to_vec(&s).unwrap()).unwrap();
        let mut back: Session = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        std::fs::remove_file(&file).unwrap();
        // Native ids belong to a controller that's gone, so they're the one thing not kept.
        assert_eq!(back.tabs[0].nav.entries[0].native, None);
        back.tabs[0].nav.entries[0].native = Some(4);
        assert_eq!(s, back);
    }

    #[test]
    fn old_or_partial_files_still_load() {
        let s: Session = serde_json::from_str(r#"{"tabs":[{"id":1,"nav":{"entries":[{"url":"u"}],"index":0}}]}"#).unwrap();
        assert_eq!(s.tabs[0].nav.current().unwrap().url, "u");
        assert_eq!(serde_json::from_str::<Session>("{}").unwrap(), Session::default());
    }
}
