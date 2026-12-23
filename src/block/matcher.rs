//! Domain matching. A set is one text blob plus an open-addressing table of offsets into it, so
//! 50,000 domains cost about 1.4 MB and a lookup allocates nothing.

/// A set of domains. A host matches if it, or any parent domain of it, is in the set.
#[derive(Default)]
pub struct DomainSet {
    /// `\n`-terminated domains.
    blob: Box<[u8]>,
    /// Offset + 1 into `blob`; 0 is empty. Length is a power of two.
    table: Box<[u32]>,
    len: usize,
}

fn hash(s: &[u8]) -> usize {
    // FNV-1a
    let h = s.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    (h ^ (h >> 32)) as usize
}

impl DomainSet {
    /// `blob` must hold lower-case domains, each ending in `\n`.
    pub fn from_blob(blob: Vec<u8>) -> Self {
        let count = blob.iter().filter(|b| **b == b'\n').count();
        let mut set = DomainSet {
            table: vec![0; (count * 2).next_power_of_two().max(16)].into(),
            blob: blob.into(),
            len: 0,
        };
        let mut at = 0;
        while let Some(n) = set.blob[at..].iter().position(|b| *b == b'\n') {
            if n > 0 {
                let slot = set.slot(&set.blob[at..at + n]);
                if set.table[slot] == 0 {
                    set.table[slot] = at as u32 + 1;
                    set.len += 1;
                }
            }
            at += n + 1;
        }
        set
    }

    /// Reads a hosts file, or a plain list with one domain per line. `#` and `!` start comments.
    pub fn parse(text: &str) -> Self {
        let mut blob = Vec::new();
        for line in text.lines() {
            let line = line.split(['#', '!']).next().unwrap_or("");
            for word in line.split_whitespace() {
                let word = word.trim_start_matches("||").trim_end_matches('^').trim_matches('.');
                let is_ip = word.parse::<std::net::IpAddr>().is_ok();
                let ok = word.contains('.') && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
                if ok && !is_ip && word.len() < 254 {
                    blob.extend(word.bytes().map(|b| b.to_ascii_lowercase()));
                    blob.push(b'\n');
                }
            }
        }
        Self::from_blob(blob)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    fn entry(&self, offset: u32) -> &[u8] {
        let s = &self.blob[offset as usize - 1..];
        &s[..s.iter().position(|b| *b == b'\n').unwrap_or(s.len())]
    }

    /// Where `d` is, or the empty slot where it would go.
    fn slot(&self, d: &[u8]) -> usize {
        let mask = self.table.len() - 1;
        let mut i = hash(d) & mask;
        while self.table[i] != 0 && self.entry(self.table[i]) != d {
            i = (i + 1) & mask;
        }
        i
    }

    /// `host` must be lower-case ASCII without a port. Tries `a.b.ads.com`, `b.ads.com`, `ads.com`.
    pub fn matches(&self, host: &[u8]) -> bool {
        if self.len == 0 {
            return false;
        }
        let mut h = host.strip_suffix(b".").unwrap_or(host);
        loop {
            if self.table[self.slot(h)] != 0 {
                return true;
            }
            match h.iter().position(|b| *b == b'.') {
                Some(i) if h[i + 1..].contains(&b'.') => h = &h[i + 1..],
                _ => return false,
            }
        }
    }
}

/// The host of a URL as lower-case ASCII, written into `buf`. Takes UTF-16 because that's what
/// WebView2 hands over; allocates nothing.
pub fn host_utf16<'a>(url: &[u16], buf: &'a mut [u8; 256]) -> Option<&'a [u8]> {
    let c = |ch: u8| u16::from(ch);
    let start = url.windows(3).take(32).position(|w| w == [c(b':'), c(b'/'), c(b'/')])? + 3;
    let rest = &url[start..];
    let end = rest.iter().position(|x| [c(b'/'), c(b'?'), c(b'#')].contains(x)).unwrap_or(rest.len());
    let auth = &rest[..end];
    let auth = &auth[auth.iter().rposition(|x| *x == c(b'@')).map_or(0, |i| i + 1)..];
    let end = if auth.first() == Some(&c(b'[')) {
        auth.iter().position(|x| *x == c(b']')).map_or(auth.len(), |i| i + 1)
    } else {
        auth.iter().position(|x| *x == c(b':')).unwrap_or(auth.len())
    };
    let host = &auth[..end];
    if host.is_empty() || host.len() > buf.len() {
        return None;
    }
    for (b, x) in buf.iter_mut().zip(host) {
        *b = u8::try_from(*x).ok()?.to_ascii_lowercase();
    }
    Some(&buf[..host.len()])
}

/// The host of a URL, for everything that isn't on the request path.
pub fn host(url: &str) -> Option<String> {
    let wide: Vec<u16> = url.encode_utf16().collect();
    let mut buf = [0; 256];
    host_utf16(&wide, &mut buf).map(|h| String::from_utf8_lossy(h).into_owned())
}

/// The part of a host that names the site: `news.bbc.co.uk` gives `bbc.co.uk`. Uses a short list
/// of two-part suffixes instead of the full public suffix list, which would be too big to bundle.
pub fn registrable(host: &str) -> &str {
    const SECOND: [&str; 12] = ["co", "com", "org", "net", "gov", "edu", "ac", "ne", "or", "go", "gob", "nom"];
    const HOSTS: [&str; 8] =
        ["github.io", "gitlab.io", "pages.dev", "vercel.app", "netlify.app", "blogspot.com", "web.app", "workers.dev"];
    if host.parse::<std::net::Ipv4Addr>().is_ok() || host.starts_with('[') {
        return host;
    }
    let dots: Vec<usize> = host.match_indices('.').map(|(i, _)| i).collect();
    let n = dots.len();
    if n < 2 {
        return host;
    }
    let last_two = &host[dots[n - 2] + 1..];
    let (second, tld) = last_two.split_once('.').unwrap_or((last_two, ""));
    let long = (tld.len() == 2 && SECOND.contains(&second)) || HOSTS.contains(&last_two);
    match (long, n) {
        (false, _) => last_two,
        (true, 2) => host,
        (true, _) => &host[dots[n - 3] + 1..],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_domain_and_its_children_only() {
        let s = DomainSet::parse("ads.com\n0.0.0.0 Tracker.example.org # note\n! comment.com\n||cdn.bad.net^\n");
        assert_eq!(s.len(), 3);
        for yes in ["ads.com", "a.b.ads.com", "ads.com.", "x.tracker.example.org", "cdn.bad.net"] {
            assert!(s.matches(yes.as_bytes()), "{yes}");
        }
        for no in ["badads.com", "com", "example.org", "ads.com.evil.net", "bad.net", "comment.com", ""] {
            assert!(!s.matches(no.as_bytes()), "{no}");
        }
    }

    #[test]
    fn empty_set_matches_nothing() {
        assert!(!DomainSet::default().matches(b"ads.com"));
        assert!(!DomainSet::parse("").matches(b"ads.com"));
    }

    #[test]
    fn many_domains() {
        let text: String = (0..20_000).map(|i| format!("d{i}.test{}.com\n", i % 7)).collect();
        let s = DomainSet::parse(&text);
        assert_eq!(s.len(), 20_000);
        assert!((0..20_000).all(|i| s.matches(format!("x.d{i}.test{}.com", i % 7).as_bytes())));
        assert!(!s.matches(b"d20000.test1.com"));
    }

    #[test]
    fn hosts() {
        for (u, h) in [
            ("https://A.Example.com/x?y", Some("a.example.com")),
            ("http://user:pw@host.io:8080", Some("host.io")),
            ("https://host.io?q=@evil.com", Some("host.io")),
            ("http://[::1]:80/", Some("[::1]")),
            ("about:blank", None),
            ("data:text/html,hi", None),
        ] {
            assert_eq!(host(u).as_deref(), h, "{u}");
        }
    }

    #[test]
    fn registrable_domains() {
        for (h, r) in [
            ("news.bbc.co.uk", "bbc.co.uk"),
            ("bbc.co.uk", "bbc.co.uk"),
            ("en.wikipedia.org", "wikipedia.org"),
            ("a.b.c.example.com", "example.com"),
            ("localhost", "localhost"),
            ("127.0.0.1", "127.0.0.1"),
            ("me.github.io", "me.github.io"),
            ("www.me.github.io", "me.github.io"),
            ("t.co", "t.co"),
        ] {
            assert_eq!(registrable(h), r, "{h}");
        }
    }
}
