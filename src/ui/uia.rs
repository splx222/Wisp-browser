//! UI Automation: lets Narrator and other tools read and use Wisp's hand-drawn interface.
//! Every window is one flat list of elements, taken from the nodes its last paint declared.

#![allow(non_upper_case_globals)] // the constants are Microsoft's

use super::{Act, Node, Role};
use crate::window::{at_window, with_app};
use windows::core::{implement, IUnknown, Interface, Result, BOOL, BSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;

/// Answers WM_GETOBJECT when a screen reader asks for the window's element tree.
pub fn get_object(h: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    let root: IRawElementProviderSimple = Root(h).into();
    // SAFETY: passes on the message's own parameters with a live provider.
    Some(unsafe { UiaReturnRawElementProvider(h, w, l, &root) })
}

/// Tells screen readers that a tab was selected, so they read its name and state.
pub fn announce(h: HWND, act: Act) {
    // SAFETY: a live provider and a constant event id. Does nothing if nobody listens.
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let e: IRawElementProviderSimple = Element(h, act).into();
            let _ = UiaRaiseAutomationEvent(&e, UIA_SelectionItem_ElementSelectedEventId);
        }
    }
}

fn nodes(h: HWND) -> Vec<Node> {
    at_window(h, || with_app(|a| a.nodes(h).to_vec())).unwrap_or_default()
}
fn press(h: HWND, act: Act) {
    at_window(h, || with_app(|a| a.act(act, h)));
}
/// "No such thing", which UI Automation expects as success with a null result.
fn none<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root(HWND);

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, ISelectionItemProvider)]
struct Element(HWND, Act);

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId => UIA_PaneControlTypeId.0.into(),
            UIA_NamePropertyId => BSTR::from(crate::app_info::NAME).into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: a stale handle only returns an error.
        unsafe { UiaHostProviderFromHwnd(self.0) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let n = nodes(self.0);
        let n = match d {
            NavigateDirection_FirstChild => n.first(),
            NavigateDirection_LastChild => n.last(),
            _ => None,
        };
        n.map_or_else(none, |n| Ok(Element(self.0, n.act).into()))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        none()
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let r = super::win::window_rect(self.0);
        Ok(UiaRect { left: r.left.into(), top: r.top.into(), width: (r.right - r.left).into(), height: (r.bottom - r.top).into() })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root(self.0).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let p = super::win::to_client(self.0, x as i32, y as i32);
        let s = super::win::dpi(self.0) as f32 / 96.0;
        let (x, y) = (p.x as f32 / s, p.y as f32 / s);
        nodes(self.0).iter().rev().find(|n| n.rect.has(x, y)).map_or_else(none, |n| Ok(Element(self.0, n.act).into()))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        none()
    }
}

impl Element {
    fn node(&self) -> Result<Node> {
        // Gone since the last paint: UIA_E_ELEMENTNOTAVAILABLE.
        let gone = windows::core::HRESULT(0x8004_0201_u32 as i32);
        nodes(self.0).into_iter().find(|n| n.act == self.1).ok_or_else(|| gone.into())
    }
    /// A number that stays the same for the same element.
    fn runtime_id(&self) -> i32 {
        format!("{:?}", self.1).bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)) as i32
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let role = self.node()?.role;
        match id {
            UIA_InvokePatternId if matches!(role, Role::Button | Role::Field) => IInvokeProvider::from(Element(self.0, self.1)).cast(),
            UIA_SelectionItemPatternId if matches!(role, Role::Tab | Role::Choice) => ISelectionItemProvider::from(Element(self.0, self.1)).cast(),
            _ => none(),
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let n = self.node()?;
        Ok(match id {
            // The name carries the tab's state, e.g. "Wikipedia, Unloaded, uses no memory".
            UIA_NamePropertyId => BSTR::from(n.name).into(),
            UIA_ControlTypePropertyId => match n.role {
                Role::Tab => UIA_TabItemControlTypeId,
                Role::Button => UIA_ButtonControlTypeId,
                Role::Choice => UIA_RadioButtonControlTypeId,
                Role::Field => UIA_EditControlTypeId,
                Role::Text => UIA_TextControlTypeId,
            }
            .0
            .into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => (!n.name.is_empty()).into(),
            UIA_IsKeyboardFocusablePropertyId => (n.role != Role::Text).into(),
            UIA_AutomationIdPropertyId => BSTR::from(format!("{:?}", n.act)).into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if d == NavigateDirection_Parent {
            return Ok(Root(self.0).into());
        }
        let n = nodes(self.0);
        let Some(i) = n.iter().position(|n| n.act == self.1) else { return none() };
        let next = match d {
            NavigateDirection_NextSibling => n.get(i + 1),
            NavigateDirection_PreviousSibling => i.checked_sub(1).and_then(|i| n.get(i)),
            _ => None,
        };
        next.map_or_else(none, |n| Ok(Element(self.0, n.act).into()))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let ids = [UiaAppendRuntimeId as i32, self.runtime_id()];
        // SAFETY: the array holds two i32, written with matching indices; the caller frees it.
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 2);
            if a.is_null() {
                return Err(E_FAIL.into());
            }
            for (i, v) in ids.iter().enumerate() {
                SafeArrayPutElement(a, &(i as i32), (&raw const *v).cast())?;
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let s = super::win::dpi(self.0) as f32 / 96.0;
        let r = self.node()?.rect.px(s);
        let p = super::win::to_screen(self.0, r.left, r.top);
        Ok(UiaRect { left: p.x.into(), top: p.y.into(), width: (r.right - r.left).into(), height: (r.bottom - r.top).into() })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root(self.0).into())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        press(self.0, self.1);
        Ok(())
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        press(self.0, self.1);
        Ok(())
    }
    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Ok(())
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok(self.node()?.selected.into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(Root(self.0).into())
    }
}
