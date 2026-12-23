//! What stays of a tab once its WebView is closed: a snapshot file, a thumbnail, scroll and text.
#![forbid(unsafe_code)]

pub mod cache;
pub mod scripts;

use serde::{Deserialize, Serialize};

/// Scroll position and typed text, as the capture script reports them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageState {
    pub x: f64,
    pub y: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    /// A CSS selector: id, else name, else the path through the document.
    #[serde(rename = "k")]
    pub key: String,
    #[serde(rename = "v")]
    pub value: String,
    /// Checkboxes and radio buttons.
    #[serde(rename = "c", skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
}
