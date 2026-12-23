//! Turns what was typed into the address field into a URL.

use std::fmt::Write;

/// Several addresses pasted at once, one per line or with spaces between them.
pub fn many(text: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    let is_url = |w: &&str| !w.contains(char::is_whitespace) && (w.starts_with("http://") || w.starts_with("https://") || looks_like_host(w));
    let list = if lines.len() > 1 && lines.iter().all(is_url) {
        lines
    } else if words.len() > 1 && words.iter().all(is_url) {
        words
    } else {
        return None;
    };
    Some(list.into_iter().take(200).filter_map(|w| to_url(w, "")).collect())
}

/// A URL if it looks like one, otherwise a search. Nothing is sent anywhere until Enter.
pub fn to_url(typed: &str, search: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "file://", "about:", "data:", "view-source:", "edge://"].iter().any(|s| lower.starts_with(s)) {
        return Some(t.to_string());
    }
    if t.len() > 2 && t.as_bytes()[1] == b':' && matches!(t.as_bytes()[2], b'\\' | b'/') {
        return Some(format!("file:///{}", t.replace('\\', "/")));
    }
    if looks_like_host(t) {
        let host = t.split(['/', ':', '?', '#']).next().unwrap_or("");
        let local = host == "localhost" || host.ends_with(".localhost") || host.parse::<std::net::Ipv4Addr>().is_ok();
        return Some(format!("{}://{t}", if local { "http" } else { "https" }));
    }
    Some(search.replace("%s", &encode(t)))
}

fn looks_like_host(t: &str) -> bool {
    if t.contains(char::is_whitespace) {
        return false;
    }
    let auth = t.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = auth.split_once(':').unwrap_or((auth, ""));
    if !port.is_empty() && port.parse::<u16>().is_err() {
        return false;
    }
    if host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let mut labels = host.split('.');
    let tld = labels.next_back().unwrap_or("");
    let ok = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    host.contains('.') && labels.all(ok) && tld.chars().count() >= 2 && ok(tld) && !tld.starts_with(|c: char| c.is_ascii_digit())
}

pub fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => {
                let _ = write!(o, "%{b:02X}");
            }
        }
    }
    o
}

/// What the unfocused field shows: the domain only.
pub fn domain(url: &str) -> String {
    match crate::block::matcher::host(url) {
        Some(h) => h.strip_prefix("www.").unwrap_or(&h).to_string(),
        None if url.starts_with("file:") => url.rsplit('/').next().unwrap_or(url).to_string(),
        None if url == "about:blank" => String::new(),
        None => url.chars().take(60).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_addresses() {
        assert_eq!(many("a.com\r\n\r\nhttps://b.org/x y"), None);
        assert_eq!(many("a.com\r\n https://b.org/x\n"), Some(vec!["https://a.com".into(), "https://b.org/x".into()]));
        assert_eq!(many("a.com b.org").map(|v| v.len()), Some(2));
        assert_eq!((many("a.com"), many("how to a.com b.org")), (None, None));
    }

    #[test]
    fn urls_and_searches() {
        let s = "https://s.test/?q=%s";
        for (t, u) in [
            ("wikipedia.org", "https://wikipedia.org"),
            (" github.com/a/b?c ", "https://github.com/a/b?c"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            ("192.168.1.1", "http://192.168.1.1"),
            ("app.localhost:3000", "http://app.localhost:3000"),
            ("HTTP://x.y", "HTTP://x.y"),
            ("C:\\a b\\c.html", "file:///C:/a b/c.html"),
            ("what is a.b", "https://s.test/?q=what+is+a.b"),
            ("rust", "https://s.test/?q=rust"),
            ("3.14", "https://s.test/?q=3.14"),
            ("c++ & é", "https://s.test/?q=c%2B%2B+%26+%C3%A9"),
            ("münchen.de", "https://münchen.de"),
        ] {
            assert_eq!(to_url(t, s).as_deref(), Some(u), "{t}");
        }
        assert_eq!(to_url("  ", s), None);
    }

    #[test]
    fn domains() {
        assert_eq!(domain("https://www.example.com/x"), "example.com");
        assert_eq!(domain("about:blank"), "");
        assert_eq!(domain("file:///C:/a/b.html"), "b.html");
    }
}
