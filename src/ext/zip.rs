//! Opens extension packages: a `.crx` is a signed header with a zip file behind it. Windows has no
//! plain function for zip files, so the unpacking is done here.

use crate::web::http;
use std::path::{Component, Path};

const MOST: usize = 300 << 20;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u32,
    n: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.n < n {
            self.hold |= u32::from(*self.data.get(self.at)?) << self.n;
            (self.at, self.n) = (self.at + 1, self.n + 8);
        }
        let v = self.hold & ((1 << n) - 1);
        (self.hold, self.n) = (self.hold >> n, self.n - n);
        Some(v)
    }
}

/// A Huffman code: how many codes there are of each length, and the symbols in order.
struct Code {
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Code {
        let mut count = [0u16; 16];
        lengths.iter().for_each(|l| count[*l as usize & 15] += 1);
        count[0] = 0;
        let mut symbols: Vec<u16> = (0..lengths.len() as u16).filter(|s| lengths[*s as usize] > 0).collect();
        symbols.sort_by_key(|s| lengths[*s as usize]);
        Code { count, symbols }
    }
    fn read(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.take(1)? as i32;
            let n = i32::from(self.count[len]);
            if code - n < first {
                return self.symbols.get((index + code - first) as usize).map(|s| *s as usize);
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

/// Unpacks a raw deflate stream (RFC 1951) of at most `most` bytes.
pub fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    const LEN: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const LEN_MORE: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const FAR: [u16; 30] =
        [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut b = Bits { data, at: 0, hold: 0, n: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(most.min(data.len() * 4));
    loop {
        let last = b.take(1)? == 1;
        let (lit, dist) = match b.take(2)? {
            0 => {
                (b.hold, b.n) = (0, 0);
                let len = usize::from(u16::from_le_bytes(data.get(b.at..b.at + 2)?.try_into().ok()?));
                let from = b.at + 4;
                out.extend_from_slice(data.get(from..from + len)?);
                b.at = from + len;
                if out.len() > most {
                    return None;
                }
                if last {
                    return Some(out);
                }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                (Code::new(&l), Code::new(&[5; 30]))
            }
            2 => {
                let (n, d, c) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1, b.take(4)? as usize + 4);
                let mut l = [0u8; 19];
                for i in &ORDER[..c] {
                    l[*i] = b.take(3)? as u8;
                }
                let code = Code::new(&l);
                let mut l: Vec<u8> = Vec::with_capacity(n + d);
                while l.len() < n + d {
                    let (v, times) = match code.read(&mut b)? {
                        16 => (*l.last()?, 3 + b.take(2)?),
                        17 => (0, 3 + b.take(3)?),
                        18 => (0, 11 + b.take(7)?),
                        s => (s as u8, 1),
                    };
                    l.extend(std::iter::repeat_n(v, times as usize));
                }
                (Code::new(&l[..n]), Code::new(l.get(n..n + d)?))
            }
            _ => return None,
        };
        loop {
            match lit.read(&mut b)? {
                s @ 0..=255 => out.push(s as u8),
                256 => break,
                s => {
                    let len = usize::from(*LEN.get(s - 257)?) + b.take(LEN_MORE[s - 257].into())? as usize;
                    let d = dist.read(&mut b)?;
                    let far = usize::from(*FAR.get(d)?) + b.take((d as u32 / 2).saturating_sub(1))? as usize;
                    let from = out.len().checked_sub(far)?;
                    for i in from..from + len {
                        out.push(out[i]);
                    }
                }
            }
            if out.len() > most {
                return None;
            }
        }
        if last {
            return Some(out);
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let table: Vec<u32> = (0..256u32).map(|i| (0..8).fold(i, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 })).collect();
    !data.iter().fold(!0u32, |c, b| table[((c ^ u32::from(*b)) & 255) as usize] ^ (c >> 8))
}

fn num(d: &[u8], at: usize, n: usize) -> Option<usize> {
    Some(d.get(at..at + n)?.iter().rev().fold(0, |v, b| v << 8 | *b as usize))
}

/// Unpacks a zip file into a folder. Refuses names that lead out of it.
pub fn unzip(d: &[u8], to: &Path) -> Option<()> {
    let end = (0..=d.len().checked_sub(22)?).rev().take(66_000).find(|i| d[*i..].starts_with(b"PK\x05\x06"))?;
    let (files, mut at) = (num(d, end + 10, 2)?, num(d, end + 16, 4)?);
    let mut total = 0;
    for _ in 0..files {
        if !d.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (method, crc, packed, size) = (num(d, at + 10, 2)?, num(d, at + 16, 4)?, num(d, at + 20, 4)?, num(d, at + 24, 4)?);
        let (name, extra, note, local) = (num(d, at + 28, 2)?, num(d, at + 30, 2)?, num(d, at + 32, 2)?, num(d, at + 42, 4)?);
        let path = std::str::from_utf8(d.get(at + 46..at + 46 + name)?).ok()?.replace('\\', "/");
        at += 46 + name + extra + note;
        // The store's own signatures. An unpacked extension mustn't have them.
        if path.starts_with("_metadata/") {
            continue;
        }
        if path.contains(':') || !Path::new(&path).components().all(|c| matches!(c, Component::Normal(_))) {
            return None;
        }
        let file = to.join(&path);
        if path.ends_with('/') {
            std::fs::create_dir_all(file).ok()?;
            continue;
        }
        total += size;
        if total > MOST {
            return None;
        }
        let from = local + 30 + num(d, local + 26, 2)? + num(d, local + 28, 2)?;
        let raw = d.get(from..from + packed)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => inflate(raw, size)?,
            _ => return None,
        };
        if data.len() != size || crc32(&data) as usize != crc {
            return None;
        }
        std::fs::create_dir_all(file.parent()?).ok()?;
        std::fs::write(file, data).ok()?;
    }
    (files > 0).then_some(())
}

/// The next field of a protocol buffer: its number and, if it has one, its content.
fn field<'a>(d: &mut &'a [u8]) -> Option<(usize, &'a [u8])> {
    fn varint(d: &mut &[u8]) -> Option<usize> {
        let mut v = 0;
        for i in 0..9 {
            let (b, rest) = d.split_first()?;
            *d = rest;
            v |= (*b as usize & 127) << (7 * i);
            if *b < 128 {
                return Some(v);
            }
        }
        None
    }
    let tag = varint(d)?;
    let n = match tag & 7 {
        0 => return varint(d).map(|_| (tag >> 3, &[][..])),
        2 => varint(d)?,
        _ => return None,
    };
    let v = d.get(..n)?;
    *d = &d[n..];
    Some((tag >> 3, v))
}

/// The zip file in an extension package, and the public key its id comes from. Plain zip files
/// have no key. A package whose signature doesn't fit is refused.
pub fn package(d: &[u8]) -> Option<(&[u8], Option<Vec<u8>>)> {
    if d.starts_with(b"PK") {
        return Some((d, None));
    }
    if !d.starts_with(b"Cr24") {
        return None;
    }
    // The older format has signatures nobody should trust any more.
    if num(d, 4, 4)? != 3 {
        return None;
    }
    let len = num(d, 8, 4)?;
    let mut head = d.get(12..12 + len)?;
    let (mut keys, mut said, mut id) = (Vec::new(), &[][..], None);
    while !head.is_empty() {
        let (n, mut v) = field(&mut head)?;
        match n {
            // A proof: a public key and the signature made with it.
            2 => keys.extend(field(&mut v).filter(|f| f.0 == 1).zip(field(&mut v).filter(|f| f.0 == 2)).map(|(k, s)| (k.1, s.1))),
            // What was signed along with the files: the extension's id.
            10_000 => (said, id) = (v, field(&mut v).filter(|f| f.0 == 1).map(|f| f.1)),
            _ => {}
        }
    }
    // The id is the start of the hash of the developer's key; the other keys are the store's.
    let hex: String = id?.iter().map(|b| format!("{b:02x}")).collect();
    let (key, sig) = keys.into_iter().find(|k| hex.len() == 32 && http::sha256(k.0).starts_with(&hex))?;
    let files = d.get(12 + len..)?;
    let good = http::is_signed(key, sig, &[b"CRX3 SignedData\0", &(said.len() as u32).to_le_bytes(), said, files]);
    good.then(|| (files, Some(key.to_vec())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Python's zipfile: `a.txt` (deflated), `sub/b.bin` (stored) and `_metadata/x`.
    fn sample() -> Vec<u8> {
        include_bytes!("../../tests/data/sample.zip").to_vec()
    }

    #[test]
    fn zip_files_unpack() {
        let dir = std::env::temp_dir().join(format!("wisp-zip-test-{}", std::process::id()));
        unzip(&sample(), &dir).unwrap();
        let text = std::fs::read_to_string(dir.join("a.txt")).unwrap();
        assert_eq!((text.len(), &text[..12]), (62_890, "line 0 of 40"));
        assert_eq!(std::fs::read(dir.join("sub/b.bin")).unwrap(), (0..=255).collect::<Vec<u8>>());
        assert!(!dir.join("_metadata").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        // A flipped bit is noticed.
        let mut bad = sample();
        bad[60] ^= 4;
        assert!(unzip(&bad, &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_that_lead_out_are_refused() {
        let dir = std::env::temp_dir().join(format!("wisp-zip-out-{}", std::process::id()));
        for name in ["../b.bin!", "C:/bb.bin", "/ub/b.bin"] {
            let bad: Vec<u8> = String::from_utf8_lossy(b"sub/b.bin").bytes().collect();
            let mut z = sample();
            while let Some(i) = z.windows(bad.len()).position(|w| w == bad) {
                z[i..i + bad.len()].copy_from_slice(name.as_bytes());
            }
            assert!(unzip(&z, &dir).is_none(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn packages_open() {
        let zip = sample();
        assert_eq!(package(&zip), Some((&zip[..], None)));
        // The same files, signed by tests/acceptance/crx.py.
        let crx = include_bytes!("../../tests/data/sample.crx").to_vec();
        let (files, key) = package(&crx).unwrap();
        assert_eq!((files, key.map(|k| k.len())), (&zip[..], Some(162)));
        // One changed byte anywhere: in the files, or in what was signed along with them.
        for i in [crx.len() - 100, crx.len() - zip.len() - 3] {
            let mut bad = crx.clone();
            bad[i] ^= 1;
            assert_eq!(package(&bad), None);
        }
        assert_eq!(package(b"<html>"), None);
    }
}
