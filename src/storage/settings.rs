use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

pub const FILE: &str = "settings.json";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Top,
    Side,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Like Windows.
    System,
    Light,
    Dark,
}

/// How much of the sidebar shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sidebar {
    Full,
    Icons,
    Hidden,
}

/// How long a tab you left stays Paused before it's Unloaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnloadAfter {
    Immediately,
    Seconds(u32),
    Never,
}

impl UnloadAfter {
    pub const CHOICES: [(UnloadAfter, &'static str); 8] = [
        (UnloadAfter::Immediately, "Immediately"),
        (UnloadAfter::Seconds(15), "15 s"),
        (UnloadAfter::Seconds(30), "30 s"),
        (UnloadAfter::Seconds(60), "1 min"),
        (UnloadAfter::Seconds(120), "2 min"),
        (UnloadAfter::Seconds(300), "5 min"),
        (UnloadAfter::Seconds(600), "10 min"),
        (UnloadAfter::Never, "Never"),
    ];

    /// Time left for a tab left `since` ago. `None`: no timer.
    pub fn remaining(self, since: Duration) -> Option<Duration> {
        match self {
            UnloadAfter::Immediately => Some(Duration::ZERO),
            UnloadAfter::Seconds(s) => Some(Duration::from_secs(s.into()).saturating_sub(since)),
            UnloadAfter::Never => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtState {
    On,
    Off,
    /// Removed in Settings; the folder stays on disk but isn't loaded any more.
    Removed,
}

pub const SEARCH: [(&str, &str); 5] = [
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Google", "https://www.google.com/search?q=%s"),
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("Brave", "https://search.brave.com/search?q=%s"),
    ("Startpage", "https://www.startpage.com/do/search?q=%s"),
];

pub const MIN_BUDGET: u32 = 300;
pub const SIDEBAR: std::ops::RangeInclusive<i32> = 160..=480;
pub const SIDEBAR_WIDTH: i32 = 240;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub layout: Layout,
    /// In 96-DPI pixels.
    pub sidebar_width: i32,
    /// Only icons when it shows.
    pub sidebar_folded: bool,
    pub sidebar_hidden: bool,
    /// `None` is "Off".
    pub budget_mb: Option<u32>,
    pub unload_after: UnloadAfter,
    /// Open the tabs of last time when Wisp starts. When off, no tabs are saved at all.
    pub restore_tabs: bool,
    /// Lite for sites without their own choice.
    pub lite_default: bool,
    /// Search address with `%s` for the words.
    pub search: String,
    pub extensions: BTreeMap<String, ExtState>,
    /// Ask GitHub once a day whether there's a new version.
    pub auto_update: bool,
    /// Offer to save passwords, and fill them in.
    pub save_passwords: bool,
    /// Keep sign-ins that would otherwise end with the browser or with an unloaded tab.
    pub stay_signed: bool,
    /// Restored window rectangle: left, top, right, bottom.
    pub window: Option<[i32; 4]>,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeChoice::System,
            layout: Layout::Top,
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_folded: false,
            sidebar_hidden: false,
            budget_mb: Some(600),
            unload_after: UnloadAfter::Seconds(60),
            restore_tabs: true,
            lite_default: false,
            search: SEARCH[0].1.into(),
            extensions: BTreeMap::new(),
            auto_update: true,
            save_passwords: true,
            stay_signed: true,
            window: None,
            maximized: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = super::load(FILE);
        s.sidebar_width = s.sidebar_width.clamp(*SIDEBAR.start(), *SIDEBAR.end());
        s.budget_mb = s.budget_mb.map(|b| b.max(MIN_BUDGET));
        if !s.search.contains("%s") {
            s.search = SEARCH[0].1.into();
        }
        s
    }
    pub fn sidebar(&self) -> Sidebar {
        match (self.sidebar_hidden, self.sidebar_folded) {
            (true, _) => Sidebar::Hidden,
            (_, true) => Sidebar::Icons,
            _ => Sidebar::Full,
        }
    }
    /// Hiding remembers whether it was wide or icons only.
    pub fn set_sidebar(&mut self, s: Sidebar) {
        self.sidebar_hidden = s == Sidebar::Hidden;
        if !self.sidebar_hidden {
            self.sidebar_folded = s == Sidebar::Icons;
        }
    }
    pub fn save(&self) {
        super::save(FILE, self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let s = Settings { unload_after: UnloadAfter::Seconds(15), budget_mb: None, ..Default::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, back);
        let partial: Settings = serde_json::from_str(r#"{"layout":"side"}"#).unwrap();
        assert_eq!((partial.layout, partial.budget_mb, partial.restore_tabs), (Layout::Side, Some(600), true));
    }

    #[test]
    fn hiding_remembers_the_kind_of_sidebar() {
        let mut s = Settings::default();
        for kind in [Sidebar::Icons, Sidebar::Full] {
            s.set_sidebar(kind);
            s.set_sidebar(Sidebar::Hidden);
            assert_eq!(s.sidebar(), Sidebar::Hidden);
            s.sidebar_hidden = false;
            assert_eq!(s.sidebar(), kind);
        }
    }

    #[test]
    fn countdown() {
        let s = Duration::from_secs;
        assert_eq!(UnloadAfter::Seconds(60).remaining(s(20)), Some(s(40)));
        assert_eq!(UnloadAfter::Seconds(15).remaining(s(20)), Some(s(0)));
        assert_eq!(UnloadAfter::Immediately.remaining(s(0)), Some(s(0)));
        assert_eq!(UnloadAfter::Never.remaining(s(9999)), None);
    }
}
