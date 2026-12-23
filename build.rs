//! Packs the blocklist and embeds the icon, manifest and version info.
//! The `.res` file is written by hand, so no resource-compiler crate is needed.

use std::{env, ffi::c_void, fs, path::PathBuf, ptr};

#[link(name = "cabinet")]
extern "system" {
    fn CreateCompressor(algorithm: u32, routines: *const c_void, handle: *mut isize) -> i32;
    fn Compress(h: isize, src: *const u8, n: usize, dst: *mut u8, cap: usize, out: *mut usize) -> i32;
    fn CloseCompressor(handle: isize) -> i32;
}
const LZMS: u32 = 5;

fn main() {
    for f in ["assets/blocklists/domains.txt", "assets/wisp.ico", "assets/app.manifest", "build.rs"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("domains.lzms"), pack(&domains())).unwrap();
    let res = out.join("wisp.res");
    fs::write(&res, resources()).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// One lower-case domain per line, sorted and unique, with a trailing newline.
fn domains() -> Vec<u8> {
    let text = fs::read_to_string("assets/blocklists/domains.txt").unwrap();
    let mut list: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    list.sort_unstable();
    list.dedup();
    let mut s = list.join("\n");
    s.push('\n');
    s.into_bytes()
}

fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; data.len() + 4096];
    let (mut h, mut n) = (0isize, 0usize);
    // SAFETY: the pointers and lengths describe live buffers owned by this function.
    unsafe {
        assert!(CreateCompressor(LZMS, ptr::null(), &mut h) != 0, "CreateCompressor failed");
        assert!(Compress(h, data.as_ptr(), data.len(), out.as_mut_ptr(), out.len(), &mut n) != 0, "Compress failed");
        CloseCompressor(h);
    }
    out.truncate(n);
    out
}

fn resources() -> Vec<u8> {
    let mut r = Vec::new();
    entry(&mut r, 0, 0, &[]); // the empty entry every .res file starts with
    let ico = fs::read("assets/wisp.ico").unwrap();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + 16 * i as usize..][..16];
        let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
        let at = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        entry(&mut r, 3, i + 1, &ico[at..at + size]);
        group.extend_from_slice(&e[..12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    entry(&mut r, 14, 1, &group);
    entry(&mut r, 24, 1, &fs::read("assets/app.manifest").unwrap());
    entry(&mut r, 16, 1, &version_info());
    r
}

fn entry(r: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    r.extend_from_slice(&(data.len() as u32).to_le_bytes());
    r.extend_from_slice(&32u32.to_le_bytes());
    for v in [0xffff, kind, 0xffff, id] {
        r.extend_from_slice(&v.to_le_bytes());
    }
    let (flags, lang) = if kind == 0 { (0u16, 0u16) } else { (0x1030, 0x0409) };
    r.extend_from_slice(&0u32.to_le_bytes());
    r.extend_from_slice(&flags.to_le_bytes());
    r.extend_from_slice(&lang.to_le_bytes());
    r.extend_from_slice(&[0; 8]);
    r.extend_from_slice(data);
    align(r);
}

fn align(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// A VERSIONINFO block, so Task Manager shows a name instead of "wisp.exe".
fn version_info() -> Vec<u8> {
    fn node(key: &str, kind: u16, value: &[u8], value_len: u16, kids: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0, 0];
        v.extend_from_slice(&value_len.to_le_bytes());
        v.extend_from_slice(&kind.to_le_bytes());
        v.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        align(&mut v);
        v.extend_from_slice(value);
        for k in kids {
            align(&mut v);
            v.extend_from_slice(k);
        }
        let n = (v.len() as u16).to_le_bytes();
        v[..2].copy_from_slice(&n);
        v
    }
    let ver = env::var("CARGO_PKG_VERSION").unwrap();
    let p: Vec<u32> = ver.split('.').map(|x| x.parse().unwrap()).collect();
    let (hi, lo) = ((p[0] << 16) | p[1], p[2] << 16);
    let fixed: Vec<u8> = [0xFEEF_04BDu32, 0x1_0000, hi, lo, hi, lo, 0x3f, 0, 0x4_0004, 1, 0, 0, 0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let s = |k: &str, v: &str| {
        let w: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        node(k, 1, &w, (w.len() / 2) as u16, &[])
    };
    let strings = [
        s("FileDescription", "Wisp"),
        s("ProductName", "Wisp"),
        s("OriginalFilename", "wisp.exe"),
        s("FileVersion", &ver),
        s("ProductVersion", &ver),
    ];
    let table = node("StringFileInfo", 1, &[], 0, &[node("040904b0", 1, &[], 0, &strings)]);
    let tr: Vec<u8> = [0x0409u16, 0x04b0].iter().flat_map(|x| x.to_le_bytes()).collect();
    let vars = node("VarFileInfo", 1, &[], 0, &[node("Translation", 0, &tr, 4, &[])]);
    node("VS_VERSION_INFO", 0, &fixed, 52, &[table, vars])
}
