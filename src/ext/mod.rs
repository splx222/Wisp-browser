//! Extensions: finding them on disk, reading what they say about themselves, and fetching new ones
//! from the Chrome Web Store, from Edge Add-ons or from a file. The engine runs them.
#![forbid(unsafe_code)]

mod zip;

use crate::app_info::{self, options};
use crate::storage::settings::ExtState;
use crate::ui::gfx::Icon;
use crate::web::http;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The most a package may weigh.
const MOST: usize = 80 << 20;
pub const STORE: &str = "https://chromewebstore.google.com/category/extensions";

/// An extension folder and what became of it.
pub struct Extension {
    pub folder: String,
    pub name: String,
    pub state: ExtState,
    pub id: Option<String>,
    pub error: Option<String>,
    /// The engine was told about it.
    pub given: bool,
    pub icon: Option<Rc<Icon>>,
    /// What it may see, in plain words.
    pub reach: &'static str,
    /// The page behind its button, and its settings.
    popup: Option<String>,
    options: Option<String>,
}

impl Extension {
    /// Reads the manifest of a folder. The second part is the picture for its icon.
    pub fn read(dir: &Path, state: ExtState) -> Option<(Extension, Option<Vec<u8>>)> {
        let folder = dir.file_name()?.to_string_lossy().into_owned();
        let m = manifest(dir)?;
        let text = |v: &Value| v.as_str().map(str::to_string);
        let mut name = text(&m["name"]).unwrap_or_else(|| folder.clone());
        if let Some(key) = name.strip_prefix("__MSG_").and_then(|n| n.strip_suffix("__")) {
            name = message(dir, m["default_locale"].as_str().unwrap_or("en"), key).unwrap_or_else(|| folder.clone());
        }
        let action = ["action", "browser_action", "page_action"].iter().map(|k| &m[*k]).find(|a| a.is_object());
        let icons = [action.map(|a| &a["default_icon"]), Some(&m["icons"])];
        let icon = icons.into_iter().flatten().find_map(|i| match i {
            Value::String(s) => Some(s.clone()),
            // The smallest that's still sharp.
            Value::Object(o) => {
                let mut list: Vec<(u32, &str)> = o.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?))).collect();
                list.sort_unstable();
                list.iter().find(|i| i.0 >= 32).or(list.last()).map(|i| i.1.to_string())
            }
            _ => None,
        });
        let icon = icon.and_then(|i| std::fs::read(dir.join(i.trim_start_matches('/'))).ok());
        let e = Extension {
            folder,
            name,
            state,
            id: None,
            error: None,
            given: false,
            icon: None,
            reach: reach(&m),
            popup: action.and_then(|a| text(&a["default_popup"])),
            options: text(&m["options_ui"]["page"]).or_else(|| text(&m["options_page"])),
        };
        Some((e, icon))
    }
    fn page(&self, p: &Option<String>) -> Option<String> {
        let on = self.state == ExtState::On && self.error.is_none();
        let (id, p) = (self.id.as_ref().filter(|_| on)?, p.as_ref()?);
        Some(format!("chrome-extension://{id}/{}", p.trim_start_matches('/')))
    }
    /// What opens when it's chosen in the menu: the page of its button, or else its settings.
    pub fn main_page(&self) -> Option<String> {
        self.page(&self.popup).or_else(|| self.page(&self.options))
    }
    pub fn options_page(&self) -> Option<String> {
        self.page(&self.options)
    }
}

/// The broadest thing an extension may do.
fn reach(m: &Value) -> &'static str {
    let mut all: Vec<&str> = Vec::new();
    for k in ["permissions", "host_permissions"] {
        all.extend(m[k].as_array().into_iter().flatten().filter_map(Value::as_str));
    }
    for s in m["content_scripts"].as_array().into_iter().flatten() {
        all.extend(s["matches"].as_array().into_iter().flatten().filter_map(Value::as_str));
    }
    let every = |p: &&str| *p == "<all_urls>" || p.starts_with("*://*/") || p.starts_with("http://*/") || p.starts_with("https://*/");
    if all.iter().any(every) {
        "Can read and change every site"
    } else if all.iter().any(|p| p.contains("://")) {
        "Can read and change some sites"
    } else {
        "Can't read sites"
    }
}

/// The manifest, which unlike other JSON may have comments.
fn manifest(dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
    serde_json::from_str(&plain(&text)).ok().filter(Value::is_object)
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut c = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    while let Some(x) = c.next() {
        match (x, c.peek()) {
            ('\\', Some(_)) if quoted => {
                out.push(x);
                out.extend(c.next());
                continue;
            }
            ('"', _) => quoted = !quoted,
            ('/', Some('/')) if !quoted => {
                while c.next_if(|x| *x != '\n').is_some() {}
                continue;
            }
            ('/', Some('*')) if !quoted => {
                let mut last = ' ';
                for x in c.by_ref() {
                    if last == '*' && x == '/' {
                        break;
                    }
                    last = x;
                }
                continue;
            }
            _ => {}
        }
        out.push(x);
    }
    out
}

/// A text from the extension's own translations.
fn message(dir: &Path, locale: &str, key: &str) -> Option<String> {
    let t = std::fs::read_to_string(dir.join("_locales").join(locale).join("messages.json")).ok()?;
    let v: Value = serde_json::from_str(&plain(&t)).ok()?;
    let m = v.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?.1;
    m["message"].as_str().map(str::to_string)
}

/// Where a new extension comes from.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    Chrome(String),
    Edge(String),
    File(PathBuf),
}

/// The extension a store page is about.
pub fn in_store(url: &str) -> Option<Source> {
    let path = url.strip_prefix("https://")?.split(['?', '#']).next()?;
    let id = || path.split('/').find(|p| p.len() == 32 && p.bytes().all(|b| (b'a'..=b'p').contains(&b))).map(str::to_string);
    if path.starts_with("chromewebstore.google.com/detail/") || path.starts_with("chrome.google.com/webstore/detail/") {
        id().map(Source::Chrome)
    } else if path.starts_with("microsoftedge.microsoft.com/addons/detail/") {
        id().map(Source::Edge)
    } else {
        None
    }
}

/// Fetches an extension and unpacks it into the Extensions folder. Blocks, so it's for worker
/// threads. Returns the folder's name.
pub fn add(from: &Source, engine: &str) -> Result<String, &'static str> {
    const OFFLINE: &str = "Couldn't reach the store. Check your internet connection and try again.";
    const ODD: &str = "That isn't an extension Wisp can open.";
    let (name, data) = match from {
        Source::File(p) if p.is_dir() => return copy_folder(p),
        Source::File(p) => (safe_name(&p.file_stem().unwrap_or_default().to_string_lossy()), std::fs::read(p).map_err(|_| "The file couldn't be read.")?),
        Source::Chrome(id) | Source::Edge(id) => {
            let url = match (&options().update_from, from) {
                (Some(test), _) => format!("{test}/crx/{id}"),
                (None, Source::Chrome(_)) => {
                    format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion={engine}&acceptformat=crx2,crx3&x=id%3D{id}%26uc")
                }
                _ => format!("https://edge.microsoft.com/extensionwebstorebase/v1/crx?response=redirect&prodversion={engine}&x=id%3D{id}%26installsource%3Dondemand%26uc"),
            };
            let (status, data) = http::get(&url, MOST, true, |_| ()).ok_or(OFFLINE)?;
            if status != 200 || data.is_empty() {
                return Err("The store doesn't offer this one for download.");
            }
            (id.clone(), data)
        }
    };
    let (files, key) = zip::package(&data).ok_or(ODD)?;
    if let Source::Chrome(id) | Source::Edge(id) = from {
        let k = key.as_ref().ok_or(ODD)?;
        // `package` has checked that it's signed with this key.
        if id_of(k) != *id {
            return Err(ODD);
        }
    }
    let new = app_info::extensions_dir().join(format!("{name}.new"));
    let _ = std::fs::remove_dir_all(&new);
    let done = zip::unzip(files, &new).ok_or(ODD).and_then(|()| {
        let mut m = manifest(&new).ok_or(ODD)?;
        if let Some(k) = key {
            // Keeps the id it has in the store, which some extensions depend on.
            m["key"] = Value::from(base64(&k));
            std::fs::write(new.join("manifest.json"), m.to_string()).map_err(|_| ODD)?;
        }
        put(&new, &name)
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    done
}

/// Puts an unpacked folder in its place, instead of an older version if there is one.
fn put(new: &Path, name: &str) -> Result<String, &'static str> {
    let to = app_info::extensions_dir().join(name);
    if to.exists() {
        std::fs::remove_dir_all(&to).map_err(|_| "The version you have is in use. Restart Wisp and try again.")?;
    }
    std::fs::rename(new, &to).map_err(|_| "The extension couldn't be saved.")?;
    Ok(name.into())
}

fn copy_folder(from: &Path) -> Result<String, &'static str> {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let to = to.join(e.file_name());
            if e.file_type()?.is_dir() {
                copy(&e.path(), &to)?;
            } else {
                std::fs::copy(e.path(), to)?;
            }
        }
        Ok(())
    }
    manifest(from).ok_or("There's no extension in that folder: it has no manifest.json.")?;
    if from.parent() == Some(&app_info::extensions_dir()) {
        return Ok(from.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    let name = safe_name(&from.file_name().unwrap_or_default().to_string_lossy());
    let new = app_info::extensions_dir().join(format!("{name}.new"));
    let _ = std::fs::remove_dir_all(&new);
    copy(from, &new).map_err(|_| "The folder couldn't be copied.").and_then(|()| put(&new, &name))
}

fn safe_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '-' }).take(60).collect();
    if s.trim().is_empty() { "extension".into() } else { s.trim().into() }
}

/// Chrome's id for a public key: half its hash, written with the letters a to p.
fn id_of(key: &[u8]) -> String {
    http::sha256(key).bytes().take(32).map(|c| (b'a' + (c as char).to_digit(16).unwrap_or(0) as u8) as char).collect()
}

pub fn base64(d: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_pages_are_known() {
        let id = "mnjggcdmjocbbbhaepdhchncahnbgone";
        assert_eq!(in_store(&format!("https://chromewebstore.google.com/detail/sponsorblock-for-youtube/{id}?hl=en")), Some(Source::Chrome(id.into())));
        assert_eq!(in_store(&format!("https://chromewebstore.google.com/detail/{id}")), Some(Source::Chrome(id.into())));
        assert_eq!(in_store(&format!("https://microsoftedge.microsoft.com/addons/detail/x/{id}")), Some(Source::Edge(id.into())));
        assert_eq!(in_store("https://chromewebstore.google.com/category/extensions"), None);
        assert_eq!(in_store(&format!("https://evil.com/chromewebstore.google.com/detail/{id}")), None);
    }

    #[test]
    fn manifests_may_have_comments() {
        let t = "\u{feff}{ // note\n \"name\": \"a // b\", /* more */ \"x\": \"\\\"//\" }";
        let v: Value = serde_json::from_str(&plain(t)).unwrap();
        assert_eq!((&v["name"], &v["x"]), (&"a // b".into(), &"\"//".into()));
    }

    #[test]
    fn reach_in_words() {
        let r = |t: &str| reach(&serde_json::from_str(t).unwrap());
        assert_eq!(r(r#"{"host_permissions":["<all_urls>"]}"#), "Can read and change every site");
        assert_eq!(r(r#"{"content_scripts":[{"matches":["https://*.youtube.com/*"]}]}"#), "Can read and change some sites");
        assert_eq!(r(r#"{"permissions":["storage"]}"#), "Can't read sites");
    }

    #[test]
    fn encodings() {
        assert_eq!((base64(b"abc"), base64(b"ab"), base64(b"a")), ("YWJj".into(), "YWI=".into(), "YQ==".into()));
        assert_eq!(id_of(b"abc"), "lkhibglpipabmpokebebeanofnkocccd");
        assert_eq!(safe_name("my ext: v1.2"), "my ext- v1-2");
    }
}
