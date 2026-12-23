//! Settings, per-site choices, history and the session, all small JSON files.
#![forbid(unsafe_code)]

pub mod history;
pub mod session;
pub mod settings;
pub mod sites;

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

pub fn remove(name: &str) {
    let _ = std::fs::remove_file(path(name));
}

/// Makes the folders Wisp uses.
pub fn prepare() {
    for d in [crate::app_info::snapshots_dir(), crate::app_info::extensions_dir(), crate::app_info::profile_dir()] {
        let _ = std::fs::create_dir_all(d);
    }
}
