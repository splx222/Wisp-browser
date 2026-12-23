//! Keyboard shortcuts. The same table serves Wisp's own windows and focused pages.

use crate::ui::win::key_down;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    NewTab,
    NewWindow,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    /// 0 to 7, or 8 for the last tab.
    TabAt(u8),
    FocusField,
    Back,
    Forward,
    Reload,
    ZoomReset,
    ToggleLayout,
    ToggleSidebar,
    ToggleLite,
    Finder,
    DebugOverlay,
    DevTools,
    History,
    Downloads,
    Split,
    Settings,
    Escape,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    pub fn now() -> Mods {
        Mods { ctrl: key_down(VK_CONTROL), shift: key_down(VK_SHIFT), alt: key_down(VK_MENU) }
    }
}

pub fn shortcut(vk: u16, m: Mods) -> Option<Action> {
    use Action as A;
    let k = VIRTUAL_KEY(vk);
    Some(match (m.ctrl, m.shift, m.alt) {
        (true, false, false) => match k {
            VK_T => A::NewTab,
            VK_N => A::NewWindow,
            VK_W | VK_F4 => A::CloseTab,
            VK_TAB | VK_NEXT => A::NextTab,
            VK_PRIOR => A::PrevTab,
            VK_L => A::FocusField,
            VK_R => A::Reload,
            VK_0 | VK_NUMPAD0 => A::ZoomReset,
            VK_B => A::ToggleSidebar,
            VK_K => A::Finder,
            VK_H => A::History,
            VK_J => A::Downloads,
            VK_OEM_COMMA => A::Settings,
            _ if (VK_1.0..=VK_9.0).contains(&vk) => A::TabAt((vk - VK_1.0) as u8),
            _ => return None,
        },
        (true, true, false) => match k {
            VK_T => A::ReopenTab,
            VK_TAB => A::PrevTab,
            VK_S => A::ToggleLayout,
            VK_L => A::ToggleLite,
            VK_M => A::DebugOverlay,
            VK_I => A::DevTools,
            VK_E => A::Split,
            _ => return None,
        },
        (false, false, true) => match k {
            VK_LEFT => A::Back,
            VK_RIGHT => A::Forward,
            VK_D => A::FocusField,
            _ => return None,
        },
        (false, false, false) => match k {
            VK_F5 => A::Reload,
            VK_F6 => A::FocusField,
            VK_F12 => A::DevTools,
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        let m = |ctrl, shift, alt| Mods { ctrl, shift, alt };
        assert_eq!(shortcut(VK_T.0, m(true, false, false)), Some(Action::NewTab));
        assert_eq!(shortcut(VK_T.0, m(true, true, false)), Some(Action::ReopenTab));
        assert_eq!(shortcut(VK_S.0, m(true, true, false)), Some(Action::ToggleLayout));
        assert_eq!(shortcut(VK_9.0, m(true, false, false)), Some(Action::TabAt(8)));
        // AltGr is Ctrl+Alt and types characters; plain letters belong to the page.
        assert_eq!(shortcut(VK_L.0, m(true, false, true)), None);
        assert_eq!(shortcut(VK_T.0, m(false, false, false)), None);
    }
}
