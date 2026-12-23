//! Name, version and folders. Rename the browser here (and `name` in Cargo.toml).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const NAME: &str = "Wisp";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where new versions come from: the releases of this GitHub project.
pub const REPO: &str = "splx222/Wisp-browser";
/// Microsoft's download page for the WebView2 Runtime.
pub const RUNTIME_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/#download";

/// Command-line options. All but the URLs exist for testing.
#[derive(Default, Debug, Clone)]
pub struct Options {
    pub urls: Vec<String>,
    /// `--data-dir=PATH`: use another folder instead of `%LOCALAPPDATA%\Wisp`.
    pub data_dir: Option<PathBuf>,
    /// `--simulate-missing-runtime`: behave as if the WebView2 Runtime isn't installed.
    pub simulate_missing: bool,
    /// `--automation`: accept test commands over WM_COPYDATA, never take focus, stay muted.
    pub automation: bool,
    /// `--update-from=URL`: a pretend GitHub. Only counts together with `--automation`.
    pub update_from: Option<String>,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

pub fn init(args: impl Iterator<Item = String>) -> &'static Options {
    let mut o = Options::default();
    for a in args {
        if let Some(p) = a.strip_prefix("--data-dir=") {
            o.data_dir = Some(PathBuf::from(p));
        } else if a == "--simulate-missing-runtime" {
            o.simulate_missing = true;
        } else if let Some(u) = a.strip_prefix("--update-from=") {
            o.update_from = Some(u.into());
        } else if a == "--automation" {
            o.automation = true;
        } else if !a.starts_with("--") {
            o.urls.push(a);
        }
    }
    if !o.automation {
        o.update_from = None;
    }
    OPTIONS.get_or_init(|| o)
}

pub fn options() -> &'static Options {
    OPTIONS.get_or_init(Options::default)
}

/// `%LOCALAPPDATA%\Wisp`
pub fn data_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        options().data_dir.clone().unwrap_or_else(|| {
            let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
            base.join(NAME)
        })
    })
}

pub fn profile_dir() -> PathBuf {
    data_dir().join("Profile")
}
pub fn snapshots_dir() -> PathBuf {
    data_dir().join("Snapshots")
}
pub fn extensions_dir() -> PathBuf {
    data_dir().join("Extensions")
}
pub fn user_blocklist() -> PathBuf {
    data_dir().join("blocklist.txt")
}

/// Appends a line to `wisp.log`, only in automation runs. Never pass page text or form values.
pub fn log(line: &str) {
    if options().automation {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("wisp.log")) {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let _ = writeln!(f, "{t} {line}");
        }
    }
}
