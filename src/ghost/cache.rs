//! Snapshot files on disk. Capped at 300 MB, oldest deleted first.

use crate::app_info::snapshots_dir;
use std::path::{Path, PathBuf};

const CAP: u64 = 300 * 1024 * 1024;

pub fn snapshot(id: u64) -> PathBuf {
    snapshots_dir().join(format!("{id}.jpg"))
}
pub fn favicon(id: u64) -> PathBuf {
    snapshots_dir().join(format!("{id}.png"))
}
/// The page's session storage, encrypted. Sites keep sign-ins of one tab in there.
pub fn session_storage(id: u64) -> PathBuf {
    snapshots_dir().join(format!("{id}.tab"))
}
/// Keeps what the page said its session storage holds; nothing means there's nothing to keep.
pub fn keep_session(id: u64, json: Option<&str>) {
    let to = session_storage(id);
    match json.filter(|j| j.starts_with('[')).and_then(|j| crate::ui::win::protect(j.as_bytes(), true)) {
        Some(d) => _ = std::fs::write(to, d),
        None => _ = std::fs::remove_file(to),
    }
}
pub fn kept_session(id: u64) -> Option<String> {
    String::from_utf8(crate::ui::win::protect(&std::fs::read(session_storage(id)).ok()?, false)?).ok()
}

pub fn remove(id: u64) {
    let _ = std::fs::remove_file(session_storage(id));
    let _ = std::fs::remove_file(snapshot(id));
    let _ = std::fs::remove_file(favicon(id));
}

/// Deletes files of tabs that no longer exist, then the oldest until under the cap.
pub fn trim(open: &[u64]) {
    trim_dir(&snapshots_dir(), open, CAP);
}

fn trim_dir(dir: &Path, open: &[u64], cap: u64) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut files = Vec::new();
    for e in list.flatten() {
        let (p, Ok(m)) = (e.path(), e.metadata()) else { continue };
        let id = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok());
        // Only touch files Wisp named itself.
        let Some(id) = id else { continue };
        if open.contains(&id) {
            files.push((m.modified().ok(), m.len(), p));
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (_, size, p) in files {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_strangers_then_oldest() {
        let dir = std::env::temp_dir().join(format!("wisp-cache-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["1.jpg", "2.jpg", "3.jpg", "9.jpg", "notes.txt"].iter().enumerate() {
            std::fs::write(dir.join(name), [0u8; 100]).unwrap();
            let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i as u64);
            std::fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(t).unwrap();
        }
        trim_dir(&dir, &[1, 2, 3], 200);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, ["2.jpg", "3.jpg", "notes.txt"]);
    }
}
