//! Wisp's own interface: drawn natively with Direct2D and DirectWrite, never HTML.
//!
//! Drawing is immediate: each draw function paints and at the same time declares its `Node`s.
//! Mouse, keyboard and screen readers all work from that one list, so they can't disagree.

pub mod anim;
pub mod chrome;
pub mod gfx;
pub mod panels;
pub mod popups;
pub mod stage;
pub mod theme;
pub mod uia;
pub mod wic;
pub mod win;

use crate::storage::settings::{Layout, Sidebar, ThemeChoice};

/// A rectangle in 96-DPI units.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn mix(&self, o: Rect, t: f32) -> Rect {
        let m = |a, b| anim::mix(a, b, t);
        Rect { x: m(self.x, o.x), y: m(self.y, o.y), w: m(self.w, o.w), h: m(self.h, o.h) }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// In physical pixels.
    pub fn px(&self, scale: f32) -> windows::Win32::Foundation::RECT {
        let p = |v: f32| (v * scale).round() as i32;
        windows::Win32::Foundation::RECT { left: p(self.x), top: p(self.y), right: p(self.right()), bottom: p(self.bottom()) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Section {
    Settings,
    History,
    Downloads,
    Extensions,
    Passwords,
}

/// Something the user can do. Also serves as the identity of what's under the pointer.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Act {
    Tab(u64),
    CloseTab(u64),
    NewTab,
    Back,
    Forward,
    Reload,
    Field,
    Shield,
    Lite,
    Memory,
    Minimize,
    Maximize,
    CloseWindow,
    /// The draggable edge of the sidebar.
    Edge,
    /// The gap between two pages side by side.
    Divider,
    /// The search field in the middle of an empty tab.
    Home,
    /// Two pages side by side, or back to one.
    Split,
    /// The list of extensions.
    ExtMenu,
    Downloads,
    /// The arrow that's only there when there's a newer Wisp.
    Upgrade,
    /// The key in the address field: sign-ins for this site.
    Key,
    Section(Section),
    Unload(u8),
    Budget(i32),
    BudgetOnOff,
    Layout(Layout),
    /// Hides the sidebar, or keeps the peeking one open.
    ToggleSidebar,
    Sidebar(Sidebar),
    Theme(ThemeChoice),
    LiteDefault(bool),
    /// Bring the tabs back at the next start, or don't.
    RestoreTabs(bool),
    /// Check for updates, or restart into the one that's installed.
    Update,
    Search(u8),
    UserList,
    DefaultBrowser,
    ExtensionFolder,
    ExtToggle(u8),
    ExtRemove(u8),
    ExtOpen(u8),
    ExtOptions(u8),
    ExtStore,
    ExtFile,
    /// The buttons of the small question over the page.
    AskAdd,
    AskSave,
    AskNever,
    AskClose,
    AutoUpdate(bool),
    SavePasswords(bool),
    StaySigned(bool),
    LoginShow(u16),
    LoginCopy(u16),
    LoginRemove(u16),
    /// Puts the visible site on the list of those that are never unloaded.
    KeepSite,
    UnkeepSite(u16),
    Visit(u32),
    ClearHistory,
    Download(u32),
    /// The button on the stage: retry, reload, or bring a crashed page back.
    Revive,
    /// Plain text, only there for screen readers.
    Text(u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Tab,
    Button,
    /// One of several choices; `selected` says which is on.
    Choice,
    Field,
    Text,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub rect: Rect,
    pub act: Act,
    pub role: Role,
    pub name: String,
    pub selected: bool,
}

/// The topmost node at a point.
pub fn hit(nodes: &[Node], x: f32, y: f32) -> Option<Act> {
    nodes.iter().rev().find(|n| n.role != Role::Text && n.rect.has(x, y)).map(|n| n.act)
}
