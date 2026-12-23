use crate::block::matcher::registrable;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FILE: &str = "sites.json";

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    /// `None`: follow the global default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lite: Option<bool>,
    /// The blocker is off on this site.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow: bool,
}

/// Per-site choices, keyed by registrable domain.
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sites(BTreeMap<String, Site>);

impl Sites {
    pub fn load() -> Self {
        super::load(FILE)
    }
    pub fn save(&self) {
        super::save(FILE, self);
    }
    pub fn get(&self, host: &str) -> Site {
        self.0.get(registrable(host)).copied().unwrap_or_default()
    }
    pub fn change(&mut self, host: &str, f: impl FnOnce(&mut Site)) {
        let key = registrable(host).to_string();
        let site = self.0.entry(key.clone()).or_default();
        f(site);
        if *site == Site::default() {
            self.0.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_by_the_whole_site() {
        let mut s = Sites::default();
        s.change("news.bbc.co.uk", |s| s.lite = Some(true));
        assert_eq!(s.get("www.bbc.co.uk").lite, Some(true));
        assert_eq!(s.get("other.co.uk"), Site::default());
        s.change("bbc.co.uk", |s| s.lite = None);
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }
}
