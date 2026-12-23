//! Settings, per-site choices, history and the session, all small JSON files.
#![forbid(unsafe_code)]

pub mod history;
pub mod session;
pub mod settings;
pub mod signins;
pub mod sites;
pub mod vault;

use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;

fn path(name: &str) -> PathBuf {
    crate::app_info::data_dir().join(name)
}

/// A missing file gives the default. A damaged one too, but it's kept aside as `.bad`.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let Ok(text) = std::fs::read(path(name)) else { return T::default() };
    serde_json::from_slice(&text).unwrap_or_else(|_| {
        let _ = std::fs::rename(path(name), path(&format!("{name}.bad")));
        T::default()
    })
}

/// Writes beside the file, then renames, so a crash never leaves half a file.
pub fn save<T: Serialize>(name: &str, value: &T) {
    let tmp = path(&format!("{name}.tmp"));
    if let Ok(text) = serde_json::to_vec(value) {
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path(name));
        }
    }
}

/// Writes a file only this Windows account can open.
pub fn seal(name: &str, data: &[u8]) -> bool {
    // One that can't be opened, say from another account, is kept aside rather than lost.
    if path(name).exists() && unseal(name).is_none() {
        let _ = std::fs::rename(path(name), path(&format!("{name}.bad")));
    }
    let tmp = path(&format!("{name}.tmp"));
    crate::ui::win::protect(data, true).is_some_and(|d| std::fs::write(&tmp, d).is_ok() && std::fs::rename(&tmp, path(name)).is_ok())
}
pub fn unseal(name: &str) -> Option<Vec<u8>> {
    crate::ui::win::protect(&std::fs::read(path(name)).ok()?, false)
}

pub fn remove(name: &str) {
    let _ = std::fs::remove_file(path(name));
}

/// Makes the folders Wisp uses.
pub fn prepare() {
    for d in [crate::app_info::snapshots_dir(), crate::app_info::extensions_dir(), crate::app_info::profile_dir()] {
        let _ = std::fs::create_dir_all(d);
    }
}
