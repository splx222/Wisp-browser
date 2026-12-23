//! The built-in blocker: the bundled list, the user's own list, and the per-request decision.
#![forbid(unsafe_code)]

pub mod matcher;

use crate::storage::sites::Sites;
use matcher::DomainSet;
use std::cell::RefCell;

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/domains.lzms"));

/// Both lists and the per-site choices. Lives on the UI thread, read on every request.
#[derive(Default)]
pub struct Rules {
    bundled: DomainSet,
    user: DomainSet,
    pub sites: Sites,
    pub lite_default: bool,
    /// Off only while measuring what the blocker costs (automation runs).
    pub off: bool,
}

thread_local! {
    static RULES: RefCell<Rules> = RefCell::default();
}

/// Looks at or changes the rules. `f` must not call into WebView2.
pub fn rules<R>(f: impl FnOnce(&mut Rules) -> R) -> R {
    RULES.with(|r| f(&mut r.borrow_mut()))
}

/// What the blocker needs to know about a request.
pub struct Request<'a> {
    /// Lower-case host.
    pub host: &'a [u8],
    /// The page's own top-level document.
    pub main_document: bool,
    pub font_or_media: bool,
}

/// What the blocker needs to know about the tab.
pub struct Page {
    pub lite: bool,
    /// The user clicked the shield: allow everything on this site.
    pub allowed: bool,
}

impl Rules {
    pub fn load(&mut self, lite_default: bool) {
        self.bundled = DomainSet::from_blob(crate::web::pack::unpack(PACKED).unwrap_or_default());
        self.sites = Sites::load();
        self.lite_default = lite_default;
        self.load_user_list();
    }

    /// Reads `blocklist.txt` again.
    pub fn load_user_list(&mut self) {
        let text = std::fs::read_to_string(crate::app_info::user_blocklist()).unwrap_or_default();
        self.user = DomainSet::parse(&text);
    }

    pub fn page(&self, host: &str) -> Page {
        let s = self.sites.get(host);
        Page { lite: s.lite.unwrap_or(self.lite_default), allowed: s.allow }
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.bundled.len(), self.user.len())
    }

    /// Called for every request, so it allocates nothing.
    pub fn blocks(&self, r: &Request, p: &Page) -> bool {
        if r.main_document || self.off {
            return false;
        }
        (p.lite && r.font_or_media) || (!p.allowed && (self.bundled.matches(r.host) || self.user.matches(r.host)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions() {
        let b = Rules { bundled: DomainSet::parse("ads.com"), user: DomainSet::parse("mine.net"), ..Default::default() };
        let req = |host: &'static str, main, font| Request { host: host.as_bytes(), main_document: main, font_or_media: font };
        let page = |lite, allowed| Page { lite, allowed };
        assert!(b.blocks(&req("x.ads.com", false, false), &page(false, false)));
        assert!(b.blocks(&req("mine.net", false, false), &page(false, false)));
        assert!(!b.blocks(&req("ok.com", false, false), &page(false, false)));
        // Allowed site, and a page the user opened on purpose.
        assert!(!b.blocks(&req("x.ads.com", false, false), &page(false, true)));
        assert!(!b.blocks(&req("ads.com", true, false), &page(false, false)));
        // Lite drops fonts and media, even on allowed sites.
        assert!(b.blocks(&req("ok.com", false, true), &page(true, true)));
        assert!(!b.blocks(&req("ok.com", false, true), &page(false, false)));
    }

    #[test]
    fn bundled_list_unpacks() {
        let b = Rules { bundled: DomainSet::from_blob(crate::web::pack::unpack(PACKED).unwrap()), ..Default::default() };
        assert!(b.counts().0 > 40_000);
        assert!(b.bundled.matches(b"stats.g.doubleclick.net"));
        assert!(!b.bundled.matches(b"en.wikipedia.org"));
    }
}
