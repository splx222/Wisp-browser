//! Updates: asks GitHub for the newest release, downloads its `wisp.exe`, checks it and puts it in
//! place of the running one. Looking happens once a day unless that's switched off in Settings;
//! downloading and installing only after a click. Nothing about the user is sent.
#![forbid(unsafe_code)]

use crate::app_info::{options, REPO, VERSION};
use crate::web::http;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The file of a release that Wisp installs.
const FILE: &str = "wisp.exe";
const MAX: usize = 64 << 20;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Update {
    /// Not asked yet.
    #[default]
    Idle,
    Checking,
    /// There's nothing newer.
    Newest,
    /// There's a newer version, not downloaded yet.
    Available(String),
    /// Version and per cent.
    Loading(String, u8),
    /// Installed, and used from the next start on.
    Ready(String),
    Failed(String),
}

impl Update {
    pub fn busy(&self) -> bool {
        matches!(self, Update::Checking | Update::Loading(..))
    }
    /// What Settings says about it.
    pub fn says(&self) -> String {
        match self {
            Update::Idle => format!("You have Wisp {VERSION}."),
            Update::Checking => "Checking for a new version\u{2026}".into(),
            Update::Newest => format!("There is no update. Wisp {VERSION} is the newest version."),
            Update::Available(v) => format!("Wisp {v} is available. You have {VERSION}."),
            Update::Loading(v, p) => format!("Wisp {v} is available. Downloading, {p} %"),
            Update::Ready(v) => format!("Wisp {v} is installed. Restart Wisp to use it; your tabs come back."),
            Update::Failed(why) => why.clone(),
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: usize,
    /// `sha256:` and the hash, worked out by GitHub.
    digest: Option<String>,
}

/// "v1.2.3" or "1.2.3" as numbers.
fn version(s: &str) -> Option<[u32; 3]> {
    let mut n = s.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let v = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(v)
}

fn newer(tag: &str, than: &str) -> bool {
    matches!((version(tag), version(than)), (Some(a), Some(b)) if a > b)
}

/// Whether there's a newer version, on a worker thread. Says nothing if not, or if it can't tell.
pub fn look() -> Option<Update> {
    attempt(&|_| (), false).ok().filter(|u| matches!(u, Update::Available(_)))
}

/// The whole update, on a worker thread. `tell` hears about every step.
pub fn run(tell: impl Fn(Update)) {
    tell(match attempt(&tell, true) {
        Ok(u) => u,
        Err(why) => Update::Failed(why.into()),
    });
}

fn attempt(tell: &impl Fn(Update), install_it: bool) -> Result<Update, &'static str> {
    const OFFLINE: &str = "Couldn't reach GitHub. Check your internet connection and try again.";
    const ODD: &str = "GitHub's answer didn't make sense. Try again later.";
    const BROKEN: &str = "The download was damaged, so nothing was changed. Try again.";
    let (api, files) = match &options().update_from {
        Some(test) => (test.clone(), test.clone()),
        None => ("https://api.github.com".into(), "https://github.com".into()),
    };
    let (status, body) = http::get(&format!("{api}/repos/{REPO}/releases/latest"), 1 << 20, false, |_| ()).ok_or(OFFLINE)?;
    match status {
        200 => {}
        // No release was ever published.
        404 => return Ok(Update::Newest),
        403 | 429 => return Err("GitHub gets too many questions from this connection. Try again in an hour."),
        _ => return Err(ODD),
    }
    let r: Release = serde_json::from_slice(&body).map_err(|_| ODD)?;
    if !newer(&r.tag_name, VERSION) {
        return Ok(Update::Newest);
    }
    let name = r.tag_name.trim_start_matches('v').to_string();
    let a = r.assets.into_iter().find(|a| a.name.eq_ignore_ascii_case(FILE)).ok_or("There is a new version, but its download isn't ready yet. Try again in a few minutes.")?;
    if !install_it {
        return Ok(Update::Available(name));
    }
    // Only ever from this project's own releases.
    if !a.browser_download_url.starts_with(&format!("{files}/{REPO}/releases/download/")) {
        return Err(ODD);
    }
    tell(Update::Loading(name.clone(), 0));
    let mut last = 0;
    let (status, exe) = http::get(&a.browser_download_url, MAX, false, |n| {
        let p = (n * 100 / a.size.max(1)).min(100) as u8;
        if p >= last + 5 {
            last = p;
            tell(Update::Loading(name.clone(), p));
        }
    })
    .ok_or(OFFLINE)?;
    if status != 200 {
        return Err(ODD);
    }
    if !intact(&exe, a.size, a.digest.as_deref()) {
        return Err(BROKEN);
    }
    let me = std::env::current_exe().map_err(|_| ODD)?;
    install(&me, &exe).map_err(|_| "Wisp can't change its own file here. Move wisp.exe to a folder of yours, such as Documents, and try again.")?;
    Ok(Update::Ready(name))
}

/// A Windows program of the right length and with the hash GitHub gives for it.
fn intact(exe: &[u8], size: usize, digest: Option<&str>) -> bool {
    let want = digest.and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default();
    exe.len() == size && exe.starts_with(b"MZ") && want.len() == 64 && http::sha256(exe).eq_ignore_ascii_case(want)
}

/// The file beside `exe` with something added to its name.
fn beside(exe: &Path, end: &str) -> PathBuf {
    let mut n = exe.as_os_str().to_owned();
    n.push(end);
    n.into()
}

/// Windows doesn't let a running program be overwritten, but it can be renamed. The new file is
/// complete on the disk before the old one moves, and the old one moves back if anything fails.
fn install(exe: &Path, data: &[u8]) -> std::io::Result<()> {
    let (new, old) = (beside(exe, ".new"), beside(exe, ".old"));
    let write = || {
        use std::io::Write;
        let mut f = std::fs::File::create(&new)?;
        f.write_all(data)?;
        f.sync_all()
    };
    let swap = || {
        if old.exists() {
            std::fs::remove_file(&old)?;
        }
        std::fs::rename(exe, &old)?;
        std::fs::rename(&new, exe).inspect_err(|_| {
            let _ = std::fs::rename(&old, exe);
        })
    };
    write().and_then(|()| swap()).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// Removes the version from before an update, once it no longer runs.
pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(beside(&exe, ".old"));
    }
}

/// Starts the file that's now in Wisp's place, with the same options but without the addresses.
pub fn relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(std::env::args().skip(1).filter(|a| a.starts_with("--"))).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_versions_count() {
        assert!(newer("v0.2.0", "0.1.9") && newer("1.0.0", "0.99.99") && newer("v0.10.0", "0.9.0"));
        assert!(!newer("v0.2.0", "0.2.0") && !newer("v0.1.9", "0.2.0"));
        assert!(!newer("nightly", "0.2.0") && !newer("v1.2", "0.2.0") && !newer("v1.2.3.4", "0.2.0") && !newer("v1.2.3-beta", "0.2.0"));
    }

    #[test]
    fn damaged_downloads_are_refused() {
        let exe = b"MZ program".to_vec();
        let good = format!("sha256:{}", http::sha256(&exe));
        assert!(intact(&exe, exe.len(), Some(&good)));
        assert!(!intact(&exe, exe.len() + 1, Some(&good)));
        assert!(!intact(b"MZ prograM", exe.len(), Some(&good)));
        assert!(!intact(&exe, exe.len(), None) && !intact(&exe, exe.len(), Some("sha256:")));
        let page = b"<!doctype html>";
        assert!(!intact(page, page.len(), Some(&format!("sha256:{}", http::sha256(page)))));
    }

    #[test]
    fn installing_swaps_the_files() {
        let dir = std::env::temp_dir().join(format!("wisp-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("wisp.exe");
        std::fs::write(&exe, "one").unwrap();
        for v in ["two", "three"] {
            install(&exe, v.as_bytes()).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), v.as_bytes());
        }
        assert_eq!(std::fs::read(beside(&exe, ".old")).unwrap(), b"two");
        assert!(!beside(&exe, ".new").exists());
        // Nothing to replace: it fails and leaves nothing behind.
        let gone = dir.join("gone.exe");
        assert!(install(&gone, b"x").is_err() && !gone.exists() && !beside(&gone, ".new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
