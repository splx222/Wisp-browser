//! Staying signed in. Most sites keep a sign-in in a cookie with a date, which the browser keeps by
//! itself. Some use one that ends with the browser; Wisp puts those aside, encrypted, and back.

use super::vault::COOKIES;
use crate::web::View;
use serde_json::{json, Map, Value};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// From all cookies of the browser to those that would be lost, in the form that sets them again.
fn session_only(all: &str) -> Option<Value> {
    let all: Value = serde_json::from_str(all).ok()?;
    let list: Vec<Value> = all["cookies"].as_array()?.iter().filter(|c| c["session"] == true).filter_map(settable).collect();
    (!list.is_empty()).then(|| json!({ "cookies": list }))
}

fn settable(c: &Value) -> Option<Value> {
    let mut o = Map::new();
    for k in ["name", "value", "path", "secure", "httpOnly", "sameSite", "priority", "sourceScheme", "sourcePort", "partitionKey"] {
        if let Some(v) = c.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
    let domain = c["domain"].as_str()?;
    if domain.starts_with('.') {
        o.insert("domain".into(), domain.into());
    } else {
        // For this one host only: said with an address instead of a domain.
        let scheme = if c["secure"] == true || c["sourceScheme"] == "Secure" { "https" } else { "http" };
        o.insert("url".into(), format!("{scheme}://{domain}{}", c["path"].as_str().unwrap_or("/")).into());
    }
    Some(o.into())
}

thread_local! {
    /// What was written last, so the same isn't written every minute.
    static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Keeps what `Storage.getCookies` said.
pub fn keep(all: &str) {
    match session_only(all) {
        Some(v) => {
            let text = v.to_string();
            let mut h = std::hash::DefaultHasher::new();
            text.hash(&mut h);
            if LAST.replace(h.finish()) != h.finish() {
                super::seal(COOKIES, text.as_bytes());
            }
        }
        // No answer isn't the same as no cookies.
        None if all.contains("\"cookies\"") => forget(),
        None => {}
    }
}
pub fn kept() -> Option<Value> {
    serde_json::from_slice(&super::unseal(COOKIES)?).ok()
}
/// Gives the cookies back to the browser, then goes on. If it refuses the lot because of one it
/// doesn't like, they go in one by one.
pub fn put_back(v: &Rc<View>, cookies: Value, then: impl FnOnce() + 'static) {
    let args = cookies.to_string();
    let w = v.clone();
    v.ask("Storage.setCookies", &args, move |answer| {
        if answer.is_empty() {
            for c in cookies["cookies"].as_array().into_iter().flatten() {
                w.cdp("Storage.setCookies", &json!({ "cookies": [c] }).to_string());
            }
        }
        then();
    });
}
pub fn forget() {
    LAST.set(0);
    super::remove(COOKIES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cookies_without_a_date() {
        let all = r#"{"cookies":[
            {"name":"a","value":"1","domain":"x.org","path":"/p","expires":-1,"size":2,"httpOnly":true,"secure":true,"session":true,"sameSite":"Lax"},
            {"name":"b","value":"2","domain":".y.org","path":"/","expires":-1,"httpOnly":false,"secure":false,"session":true},
            {"name":"c","value":"3","domain":"z.org","path":"/","expires":1999999999,"session":false}]}"#;
        let v = session_only(all).unwrap();
        let list = v["cookies"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!((&list[0]["url"], &list[0]["httpOnly"], list[0].get("domain")), (&"https://x.org/p".into(), &true.into(), None));
        assert_eq!((&list[1]["domain"], list[1].get("url"), list[1].get("expires")), (&".y.org".into(), None, None));
        assert!(session_only(r#"{"cookies":[]}"#).is_none());
    }
}
