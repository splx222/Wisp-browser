//! Wisp's own back/forward list. WebView2 can't restore its history, so this list outlives the
//! controller. While a controller exists, entries are tied to its native entries by id.

use serde::{Deserialize, Serialize};

const MAX: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    #[serde(default)]
    pub title: String,
    /// The page came from a form submission; never re-submit it on revive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub post: bool,
    /// Id in the current controller's own history. Meaningless once that controller is closed.
    #[serde(skip)]
    pub native: Option<i64>,
}

/// How to reach another entry.
#[derive(Debug, PartialEq)]
pub enum Go {
    /// The controller still has it: jump to this native id (keeps page state).
    Native(i64),
    /// Load the URL afresh.
    Url(String),
}

/// One entry of the controller's own history.
#[derive(Clone, Debug, PartialEq)]
pub struct Native {
    pub id: i64,
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NavList {
    pub entries: Vec<Entry>,
    pub index: usize,
    /// The next unknown native entry is a load of `index`, not a new page.
    #[serde(skip)]
    pub pending: bool,
}

impl NavList {
    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.index)
    }
    pub fn current_mut(&mut self) -> Option<&mut Entry> {
        self.entries.get_mut(self.index)
    }
    pub fn can_back(&self) -> bool {
        self.index > 0
    }
    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
    }

    /// Moves by one and says how to get there.
    pub fn go(&mut self, back: bool) -> Option<Go> {
        if back && self.can_back() {
            self.index -= 1;
        } else if !back && self.can_forward() {
            self.index += 1;
        } else {
            return None;
        }
        let e = &self.entries[self.index];
        Some(match e.native {
            Some(id) => Go::Native(id),
            None => {
                self.pending = true;
                Go::Url(e.url.clone())
            }
        })
    }

    /// Adds a page after the current one and drops everything ahead of it.
    pub fn push(&mut self, url: &str, title: &str, native: Option<i64>) {
        if !self.entries.is_empty() {
            self.entries.truncate(self.index + 1);
        }
        self.entries.push(Entry { url: url.into(), title: title.into(), post: false, native });
        if self.entries.len() > MAX {
            self.entries.remove(0);
        }
        self.index = self.entries.len() - 1;
    }

    /// The controller was closed, so its ids mean nothing any more.
    pub fn detach(&mut self) {
        self.entries.iter_mut().for_each(|e| e.native = None);
        self.pending = false;
    }

    /// Brings the list in line with the controller's own history after any navigation,
    /// `pushState`, `replaceState` or page-made `history.back()`.
    pub fn sync(&mut self, native: &[Native], current: usize) {
        let Some(cur) = native.get(current) else { return };
        if cur.url == "about:blank" && native.len() == 1 {
            return;
        }
        if let Some(i) = self.entries.iter().position(|e| e.native == Some(cur.id)) {
            self.index = i;
        } else {
            // Walk the native entries we haven't seen yet, up to the current one.
            let known = native[..current]
                .iter()
                .rposition(|n| self.entries.iter().any(|e| e.native == Some(n.id)))
                .map_or(0, |i| i + 1);
            for n in native[known..=current].iter().filter(|n| n.url != "about:blank") {
                if std::mem::take(&mut self.pending) && !self.entries.is_empty() {
                    self.entries[self.index].native = Some(n.id);
                } else {
                    self.push(&n.url, &n.title, Some(n.id));
                }
            }
        }
        if let Some(e) = self.entries.get_mut(self.index) {
            if e.native == Some(cur.id) {
                e.url.clone_from(&cur.url);
                if !cur.title.is_empty() {
                    e.title.clone_from(&cur.title);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(list: &[(i64, &str)]) -> Vec<Native> {
        list.iter().map(|(id, u)| Native { id: *id, url: (*u).into(), title: String::new() }).collect()
    }
    fn urls(n: &NavList) -> Vec<&str> {
        n.entries.iter().map(|e| e.url.as_str()).collect()
    }

    #[test]
    fn follows_the_controller() {
        let mut n = NavList::default();
        n.sync(&native(&[(1, "a")]), 0);
        n.sync(&native(&[(1, "a"), (2, "b")]), 1);
        n.sync(&native(&[(1, "a"), (2, "b"), (3, "c")]), 2);
        assert_eq!((urls(&n), n.index), (vec!["a", "b", "c"], 2));
        assert_eq!(n.go(true), Some(Go::Native(2)));
        n.sync(&native(&[(1, "a"), (2, "b"), (3, "c")]), 1);
        assert_eq!(n.index, 1);
        // A new page from the middle drops what was ahead.
        n.sync(&native(&[(1, "a"), (2, "b"), (4, "d")]), 2);
        assert_eq!((urls(&n), n.index), (vec!["a", "b", "d"], 2));
    }

    #[test]
    fn replace_state_updates_in_place() {
        let mut n = NavList::default();
        n.sync(&native(&[(1, "a")]), 0);
        n.sync(&native(&[(1, "a?x=1")]), 0);
        assert_eq!(urls(&n), ["a?x=1"]);
    }

    #[test]
    fn survives_a_revive() {
        let mut n = NavList::default();
        n.sync(&native(&[(1, "a"), (2, "b"), (3, "c")]), 2);
        n.detach();
        // The new controller loads the current page: no new entry.
        n.pending = true;
        n.sync(&native(&[(10, "c")]), 0);
        assert_eq!((urls(&n), n.index), (vec!["a", "b", "c"], 2));
        // Back is not in the new controller, so it's a plain load.
        assert_eq!(n.go(true), Some(Go::Url("b".into())));
        n.sync(&native(&[(10, "c"), (11, "b")]), 1);
        assert_eq!((urls(&n), n.index), (vec!["a", "b", "c"], 1));
        // Forward is: jump there natively.
        assert_eq!(n.go(false), Some(Go::Native(10)));
        assert_eq!(n.go(false), None);
    }

    #[test]
    fn list_is_capped() {
        let mut n = NavList::default();
        for i in 0..250 {
            n.push(&i.to_string(), "", None);
        }
        assert_eq!((n.entries.len(), n.index), (MAX, MAX - 1));
        assert_eq!(n.current().unwrap().url, "249");
    }
}
