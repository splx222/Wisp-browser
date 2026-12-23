//! Saved sign-ins: a small file only this Windows account can open. It's read when a page asks for
//! a password or the list is open, and nothing of it stays in memory in between.

use crate::block::matcher;
use serde::{Deserialize, Serialize};

const FILE: &str = "passwords.dat";
/// Cookies that would end with the browser, for staying signed in.
pub const COOKIES: &str = "signins.dat";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub site: String,
    pub user: String,
    pub password: String,
    /// When it was last used, for choosing among several.
    pub used: u64,
}

/// Where a password belongs: the exact host, and only over a connection nobody can listen to.
pub fn site(url: &str) -> Option<String> {
    let host = matcher::host(url)?;
    let local = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1";
    (url.starts_with("https://") || (local && url.starts_with("http://"))).then(|| host.strip_prefix("www.").unwrap_or(&host).to_string())
}

pub fn load() -> Vec<Login> {
    super::unseal(FILE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn save(list: &[Login]) -> bool {
    if list.is_empty() {
        super::remove(FILE);
        return true;
    }
    serde_json::to_vec(list).is_ok_and(|b| super::seal(FILE, &b))
}

/// The sign-ins for a site, the last used one first.
pub fn find(site: &str) -> Vec<Login> {
    of_site(load(), site)
}
fn of_site(mut list: Vec<Login>, site: &str) -> Vec<Login> {
    list.retain(|l| l.site == site);
    list.sort_by_key(|l| std::cmp::Reverse(l.used));
    list
}

/// Adds a sign-in, or changes the password of a known one.
pub fn put(new: Login) -> bool {
    let mut list = load();
    merge(&mut list, new);
    save(&list)
}
fn merge(list: &mut Vec<Login>, new: Login) {
    match list.iter_mut().find(|l| l.site == new.site && l.user == new.user) {
        Some(l) => *l = new,
        None => list.push(new),
    }
    list.sort_by(|a, b| (&a.site, &a.user).cmp(&(&b.site, &b.user)));
}

pub fn forget(site: &str, user: &str) {
    let mut list = load();
    list.retain(|l| l.site != site || l.user != user);
    save(&list);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(site: &str, user: &str, password: &str, used: u64) -> Login {
        Login { site: site.into(), user: user.into(), password: password.into(), used }
    }

    #[test]
    fn only_safe_places_have_passwords() {
        assert_eq!(site("https://www.a.com/login"), Some("a.com".into()));
        assert_eq!(site("https://accounts.a.com/"), Some("accounts.a.com".into()));
        assert_eq!(site("http://a.com/login"), None);
        assert_eq!(site("http://x.localhost:81/"), Some("x.localhost".into()));
        assert_eq!(site("http://localhost.evil.com/"), None);
    }

    #[test]
    fn a_new_password_replaces_the_old_one() {
        let mut v = vec![l("a.com", "me", "one", 1)];
        merge(&mut v, l("a.com", "you", "x", 5));
        merge(&mut v, l("a.com", "me", "two", 9));
        merge(&mut v, l("b.com", "me", "y", 9));
        assert_eq!(v.len(), 3);
        let a = of_site(v, "a.com");
        assert_eq!((a.len(), a[0].password.as_str()), (2, "two"));
    }

    #[test]
    fn the_file_is_not_readable_as_text() {
        let secret = b"[{\"password\":\"hunter2\"}]";
        let sealed = crate::ui::win::protect(secret, true).unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"hunter2"));
        assert_eq!(crate::ui::win::protect(&sealed, false).as_deref(), Some(&secret[..]));
    }
}
