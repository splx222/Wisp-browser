use serde::{Deserialize, Serialize};

pub const FILE: &str = "history.json";
const MAX: usize = 3000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    #[serde(default)]
    pub title: String,
    /// Seconds since 1970.
    pub time: u64,
}

/// Pages visited, oldest first. Used by the history panel and by address completion.
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    pub visits: Vec<Visit>,
    #[serde(skip)]
    pub dirty: bool,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The URL as people type it: no scheme, no `www.`, no lone trailing slash.
pub fn short(url: &str) -> &str {
    let u = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let u = u.strip_prefix("www.").unwrap_or(u);
    match u.strip_suffix('/') {
        Some(h) if !h.contains('/') => h,
        _ => u,
    }
}

impl History {
    pub fn load() -> Self {
        super::load(FILE)
    }
    pub fn save(&mut self) {
        if std::mem::take(&mut self.dirty) {
            super::save(FILE, self);
        }
    }

    pub fn visit(&mut self, url: &str, title: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        self.visits.retain(|v| v.url != url);
        self.visits.push(Visit { url: url.into(), title: title.into(), time: now() });
        if self.visits.len() > MAX {
            self.visits.drain(..self.visits.len() - MAX);
        }
        self.dirty = true;
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(v) = self.visits.iter_mut().rev().take(50).find(|v| v.url == url) {
            v.title = title.into();
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        self.visits.clear();
        self.dirty = true;
        self.save();
    }

    /// Completions for what was typed, best first: whole hosts before deep links, then recent ones.
    pub fn complete(&self, typed: &str, open_tabs: &[String]) -> Vec<String> {
        let typed = typed.to_lowercase();
        if typed.is_empty() || typed.contains(' ') {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        let mut deep: Vec<String> = Vec::new();
        for url in open_tabs.iter().chain(self.visits.iter().rev().map(|v| &v.url)) {
            let s = short(url);
            if !s.get(..typed.len()).is_some_and(|p| p.eq_ignore_ascii_case(&typed)) {
                continue;
            }
            let host = s.split('/').next().unwrap_or(s);
            if host.len() >= typed.len() && !out.iter().any(|o| o == host) {
                out.push(host.to_string());
            }
            if s != host && !deep.iter().any(|o| o == s) {
                deep.push(s.to_string());
            }
        }
        out.append(&mut deep);
        out.truncate(20);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_hosts_first() {
        let mut h = History::default();
        h.visit("https://www.github.com/rust-lang/rust", "Rust");
        h.visit("https://gitlab.com/", "GitLab");
        h.visit("chrome://settings", "no");
        assert_eq!(h.visits.len(), 2);
        let tabs = ["https://git-scm.com/docs".to_string()];
        assert_eq!(
            h.complete("git", &tabs),
            ["git-scm.com", "gitlab.com", "github.com", "git-scm.com/docs", "github.com/rust-lang/rust"]
        );
        assert_eq!(h.complete("GitHub.com/r", &[]), ["github.com/rust-lang/rust"]);
        assert!(h.complete("two words", &[]).is_empty());
    }

    #[test]
    fn revisits_move_to_the_end() {
        let mut h = History::default();
        for u in ["https://a.com/", "https://b.com/", "https://a.com/"] {
            h.visit(u, "");
        }
        assert_eq!(h.visits.iter().map(|v| v.url.as_str()).collect::<Vec<_>>(), ["https://b.com/", "https://a.com/"]);
    }
}
