//! One plain download, for the update check. Windows does the work (WinHTTP), so there's no
//! library to ship; certificates and the proxy are Windows' own.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

/// A WinHTTP handle that closes itself.
struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(h: *mut std::ffi::c_void) -> Option<Handle> {
        (!h.is_null()).then_some(Handle(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and it isn't null.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// `https://host:port/path` in its parts, and whether it's encrypted.
fn split(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (secure, rest) = match url.split_once("://")? {
        ("https", r) => (true, r),
        ("http", r) => (false, r),
        _ => return None,
    };
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some((secure, host, port, if path.is_empty() { "/" } else { path }))
}

/// Fetches a file of at most `max` bytes, telling `progress` how many have arrived. Blocks, so
/// it's only for worker threads. Returns the status code and the body; `None` if there's no
/// connection. Follows redirects, but from https to http only with `signed`: for files whose
/// signature is checked, because Microsoft's store sends its packages that way.
pub fn get(url: &str, max: usize, signed: bool, mut progress: impl FnMut(usize)) -> Option<(u32, Vec<u8>)> {
    let (secure, host, port, path) = split(url)?;
    let (host, path) = (HSTRING::from(host), HSTRING::from(path));
    let accept: Vec<u16> = "Accept: application/vnd.github+json, */*".encode_utf16().collect();
    // SAFETY: all strings and buffers outlive the calls that use them, lengths are those of the
    // buffers, and the handles close in reverse order.
    unsafe {
        // GitHub wants a name; it says nothing about the user or the PC.
        let session = Handle::new(WinHttpOpen(w!("Wisp"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 20_000).ok()?;
        let server = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let r = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        if signed {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS.to_ne_bytes())).ok()?;
        }
        WinHttpSendRequest(r.0, Some(&accept), None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(r.0, what, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut()).ok()?;
        let (mut body, mut part) = (Vec::new(), vec![0u8; 32 * 1024]);
        loop {
            let mut n = 0u32;
            WinHttpReadData(r.0, part.as_mut_ptr().cast(), part.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some((status, body));
            }
            body.extend_from_slice(&part[..n as usize]);
            if body.len() > max {
                return None;
            }
            progress(body.len());
        }
    }
}

/// The SHA-256 of some bytes, in lower-case hex.
pub fn sha256(data: &[u8]) -> String {
    let mut out = [0u8; 32];
    // SAFETY: the algorithm handle is a constant of Windows, and both buffers are live.
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if r.is_err() {
        return String::new();
    }
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `sig` is the RSA signature (PKCS #1, SHA-256) of `parts`, one after the other, by the
/// owner of `key`, a public key as certificates have it.
pub fn is_signed(key: &[u8], sig: &[u8], parts: &[&[u8]]) -> bool {
    // SAFETY: every buffer outlives the calls, lengths are those of the slices, and what Windows
    // hands out is released before returning.
    unsafe {
        let mut hash = [0u8; 32];
        let mut h = BCRYPT_HASH_HANDLE::default();
        if BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).is_err() {
            return false;
        }
        let fed = parts.iter().all(|p| BCryptHashData(h, p, 0).is_ok()) && BCryptFinishHash(h, &mut hash, 0).is_ok();
        let _ = BCryptDestroyHash(h);
        let (mut info, mut size) = (std::ptr::null_mut::<CERT_PUBLIC_KEY_INFO>(), 0u32);
        if !fed || CryptDecodeObjectEx(X509_ASN_ENCODING, X509_PUBLIC_KEY_INFO, key, CRYPT_DECODE_ALLOC_FLAG, None, Some((&raw mut info).cast()), &mut size).is_err() {
            return false;
        }
        let mut k = BCRYPT_KEY_HANDLE::default();
        let got = CryptImportPublicKeyInfoEx2(X509_ASN_ENCODING, info, CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0), None, &mut k).is_ok();
        let _ = LocalFree(Some(HLOCAL(info.cast())));
        if !got {
            return false;
        }
        let pad = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
        let good = BCryptVerifySignature(k, Some((&raw const pad).cast()), &hash, sig, BCRYPT_PAD_PKCS1).is_ok();
        let _ = BCryptDestroyKey(k);
        good
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_split() {
        assert_eq!(split("https://api.github.com/repos/a/b?c=d"), Some((true, "api.github.com", 443, "/repos/a/b?c=d")));
        assert_eq!(split("http://127.0.0.1:8080"), Some((false, "127.0.0.1", 8080, "/")));
        assert_eq!((split("ftp://a/b"), split("https:///x"), split("https://a:x/")), (None, None, None));
    }

    #[test]
    fn hashes() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
