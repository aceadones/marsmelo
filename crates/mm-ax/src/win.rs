//! The Windows backend: UI Automation (UIA).
//!
//! `Element` answers the same questions the macOS one does, under the same names, so the
//! snapshot and Watch code in `lib.rs` run unchanged. "AXRole" is the UIA control type
//! mapped through `uia_map`, "AXTitle" is the element's Name, "AXValue" comes from the Value,
//! Toggle or RangeValue pattern, "AXChildren" is the control-view children, and so on.
//! Actions are the UIA patterns (Invoke, Toggle, SelectionItem, ExpandCollapse, RangeValue,
//! ScrollItem, Window, then the old MSAA default action).
//!
//! An "application" is not a UIA object, so `Element::application(pid)` is a small stand-in
//! that finds that process's top-level windows when asked.
//!
//! Not run yet on a real PC: written against the documented API and type-checked only.
//! docs/WINDOWS.md lists what to try first.

use crate::Rect;
use crate::uia_map::{self, Patterns};
use anyhow::{Result, anyhow, bail};
use mm_sys::{com, display, proc};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
use windows::core::{BSTR, Interface};

thread_local! {
    static UIA: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

/// The UI Automation client for this thread (created once per thread).
fn uia() -> Option<IUIAutomation> {
    com::ensure();
    UIA.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = unsafe { windows::Win32::System::Com::CoCreateInstance(&CUIAutomation, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER) }.ok();
        }
        c.clone()
    })
}

/// Windows needs no permission to read or drive other apps' UI (apart from apps that run as
/// administrator, which a normal process cannot touch).
pub fn is_trusted(_prompt: bool) -> bool {
    true
}

enum Inner {
    /// A running app, by process id.
    App(u32),
    El(IUIAutomationElement),
    /// UI Automation was not available.
    Null,
}

pub struct Element(Inner);

// UIA objects are created in the multithreaded apartment (`com::ensure`) and are free-threaded.
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

impl Clone for Element {
    fn clone(&self) -> Self {
        Element(match &self.0 {
            Inner::App(p) => Inner::App(*p),
            Inner::El(e) => Inner::El(e.clone()),
            Inner::Null => Inner::Null,
        })
    }
}

fn bstr(s: windows::core::Result<BSTR>) -> Option<String> {
    let s = s.ok()?.to_string();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn px_rect_to_points(r: RECT) -> Option<Rect> {
    let (w, h) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let k = display::scale();
    Some(Rect { x: r.left as f64 / k, y: r.top as f64 / k, w: w / k, h: h / k })
}

fn int_variant(v: i32) -> VARIANT {
    VARIANT::from(v)
}

/// Top-level windows of a process, as UIA elements.
fn windows_of(pid: u32) -> Vec<IUIAutomationElement> {
    let Some(a) = uia() else { return vec![] };
    let Ok(root) = (unsafe { a.GetRootElement() }) else { return vec![] };
    let Ok(cond) = (unsafe { a.CreatePropertyCondition(UIA_ProcessIdPropertyId, &int_variant(pid as i32)) }) else { return vec![] };
    let Ok(arr) = (unsafe { root.FindAll(TreeScope_Children, &cond) }) else { return vec![] };
    let n = unsafe { arr.Length() }.unwrap_or(0);
    (0..n).filter_map(|i| unsafe { arr.GetElement(i) }.ok()).collect()
}

/// The window of `pid` that has focus, else its first visible one.
fn main_window(pid: u32) -> Option<IUIAutomationElement> {
    let a = uia()?;
    if let Some((hwnd, fpid)) = proc::foreground()
        && fpid == pid
        && let Ok(e) = unsafe { a.ElementFromHandle(HWND(hwnd as *mut _)) }
    {
        return Some(e);
    }
    let wins = windows_of(pid);
    wins.iter().find(|w| unsafe { w.CurrentIsOffscreen() }.map(|b| !b.as_bool()).unwrap_or(true)).cloned().or_else(|| wins.into_iter().next())
}

fn role_of(e: &IUIAutomationElement) -> &'static str {
    let ct = unsafe { e.CurrentControlType() }.map(|c| c.0).unwrap_or(0);
    let pw = unsafe { e.CurrentIsPassword() }.map(|b| b.as_bool()).unwrap_or(false);
    // A read-only "document" is a web page; an editable one is a text area.
    let ro = ct == 50030 && value_pattern(e).and_then(|v| unsafe { v.CurrentIsReadOnly() }.ok()).map(|b| b.as_bool()).unwrap_or(true);
    uia_map::role_with_password(ct, ro, pw)
}

fn pattern<T: Interface>(e: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    unsafe { e.GetCurrentPatternAs::<T>(id) }.ok()
}

fn value_pattern(e: &IUIAutomationElement) -> Option<IUIAutomationValuePattern> {
    pattern(e, UIA_ValuePatternId)
}

fn range_pattern(e: &IUIAutomationElement) -> Option<IUIAutomationRangeValuePattern> {
    pattern(e, UIA_RangeValuePatternId)
}

fn patterns_of(e: &IUIAutomationElement) -> Patterns {
    Patterns {
        invoke: pattern::<IUIAutomationInvokePattern>(e, UIA_InvokePatternId).is_some(),
        toggle: pattern::<IUIAutomationTogglePattern>(e, UIA_TogglePatternId).is_some(),
        select: pattern::<IUIAutomationSelectionItemPattern>(e, UIA_SelectionItemPatternId).is_some(),
        expand: pattern::<IUIAutomationExpandCollapsePattern>(e, UIA_ExpandCollapsePatternId).is_some(),
        legacy_default: pattern::<IUIAutomationLegacyIAccessiblePattern>(e, UIA_LegacyIAccessiblePatternId)
            .and_then(|l| bstr(unsafe { l.CurrentDefaultAction() }))
            .is_some(),
        range: range_pattern(e).is_some(),
        scroll_item: pattern::<IUIAutomationScrollItemPattern>(e, UIA_ScrollItemPatternId).is_some(),
        window: pattern::<IUIAutomationWindowPattern>(e, UIA_WindowPatternId).is_some(),
    }
}

impl Element {
    pub fn system_wide() -> Element {
        match uia().and_then(|a| unsafe { a.GetRootElement() }.ok()) {
            Some(r) => Element(Inner::El(r)),
            None => Element(Inner::Null),
        }
    }

    pub fn application(pid: i32) -> Element {
        Element(Inner::App(pid.max(0) as u32))
    }

    pub fn pid(&self) -> Option<i32> {
        match &self.0 {
            Inner::App(p) => Some(*p as i32),
            Inner::El(e) => unsafe { e.CurrentProcessId() }.ok(),
            Inner::Null => None,
        }
    }

    pub fn attr_string(&self, name: &str) -> Option<String> {
        match &self.0 {
            Inner::App(pid) => match name {
                "AXRole" => proc::alive(*pid).then(|| "AXApplication".to_string()),
                "AXTitle" => proc::display_name(*pid),
                _ => None,
            },
            Inner::El(e) => unsafe {
                match name {
                    "AXRole" => Some(role_of(e).to_string()),
                    "AXSubrole" => e.CurrentIsPassword().ok().filter(|b| b.as_bool()).map(|_| "AXSecureTextField".to_string()),
                    "AXRoleDescription" => {
                        if e.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) {
                            Some("secure text field".to_string())
                        } else {
                            bstr(e.CurrentLocalizedControlType())
                        }
                    }
                    "AXTitle" => bstr(e.CurrentName()),
                    "AXDescription" | "AXHelp" => bstr(e.CurrentHelpText()),
                    "AXIdentifier" => bstr(e.CurrentAutomationId()),
                    "AXPlaceholderValue" => None,
                    "AXValue" => value_text(e),
                    _ => None,
                }
            },
            Inner::Null => None,
        }
    }

    pub fn attr_f64(&self, name: &str) -> Option<f64> {
        let Inner::El(e) = &self.0 else { return None };
        let r = range_pattern(e)?;
        unsafe {
            match name {
                "AXValue" => r.CurrentValue().ok(),
                "AXMaxValue" => r.CurrentMaximum().ok(),
                "AXMinValue" => r.CurrentMinimum().ok(),
                _ => None,
            }
        }
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        let Inner::El(e) = &self.0 else { return None };
        unsafe {
            match name {
                "AXFocused" => e.CurrentHasKeyboardFocus().ok().map(|b| b.as_bool()),
                "AXEnabled" => e.CurrentIsEnabled().ok().map(|b| b.as_bool()),
                "AXMinimized" => {
                    let w = pattern::<IUIAutomationWindowPattern>(e, UIA_WindowPatternId)?;
                    Some(w.CurrentWindowVisualState().ok()? == WindowVisualState_Minimized)
                }
                "AXSelected" => pattern::<IUIAutomationSelectionItemPattern>(e, UIA_SelectionItemPatternId)?.CurrentIsSelected().ok().map(|b| b.as_bool()),
                _ => None,
            }
        }
    }

    pub fn attr_element(&self, name: &str) -> Option<Element> {
        match &self.0 {
            Inner::App(pid) => match name {
                "AXFocusedWindow" | "AXMainWindow" => main_window(*pid).map(|e| Element(Inner::El(e))),
                "AXFocusedUIElement" => {
                    let e = unsafe { uia()?.GetFocusedElement() }.ok()?;
                    (unsafe { e.CurrentProcessId() }.ok()? as u32 == *pid).then_some(Element(Inner::El(e)))
                }
                _ => None,
            },
            Inner::El(e) => match name {
                "AXTitleUIElement" => unsafe { e.CurrentLabeledBy() }.ok().map(|l| Element(Inner::El(l))),
                "AXParent" => {
                    let a = uia()?;
                    let w = unsafe { a.ControlViewWalker() }.ok()?;
                    unsafe { w.GetParentElement(e) }.ok().map(|p| Element(Inner::El(p)))
                }
                _ => None,
            },
            Inner::Null => None,
        }
    }

    pub fn attr_elements(&self, name: &str) -> Vec<Element> {
        match &self.0 {
            Inner::App(pid) => match name {
                "AXWindows" | "AXChildren" => windows_of(*pid).into_iter().map(|e| Element(Inner::El(e))).collect(),
                _ => vec![],
            },
            Inner::El(e) if name == "AXChildren" => {
                let Some(a) = uia() else { return vec![] };
                let Ok(cond) = (unsafe { a.ControlViewCondition() }) else { return vec![] };
                let Ok(arr) = (unsafe { e.FindAll(TreeScope_Children, &cond) }) else { return vec![] };
                let n = unsafe { arr.Length() }.unwrap_or(0);
                (0..n).filter_map(|i| unsafe { arr.GetElement(i) }.ok()).map(|e| Element(Inner::El(e))).collect()
            }
            _ => vec![],
        }
    }

    /// On screen, in points.
    pub fn frame(&self) -> Option<Rect> {
        match &self.0 {
            Inner::El(e) => px_rect_to_points(unsafe { e.CurrentBoundingRectangle() }.ok()?),
            _ => None,
        }
    }

    /// The text selection as (location, length) in UTF-16 units from the start of the field.
    pub fn attr_range(&self, name: &str) -> Option<(usize, usize)> {
        if name != "AXSelectedTextRange" {
            return None;
        }
        let Inner::El(e) = &self.0 else { return None };
        let t = pattern::<IUIAutomationTextPattern>(e, UIA_TextPatternId)?;
        unsafe {
            let sels = t.GetSelection().ok()?;
            if sels.Length().ok()? < 1 {
                return None;
            }
            let sel = sels.GetElement(0).ok()?;
            let doc = t.DocumentRange().ok()?;
            // Text from the document start to the selection start, and the selection itself.
            let head = doc.Clone().ok()?;
            head.MoveEndpointByRange(TextPatternRangeEndpoint_End, &sel, TextPatternRangeEndpoint_Start).ok()?;
            let loc = head.GetText(-1).ok()?.to_string().encode_utf16().count();
            let len = sel.GetText(-1).ok()?.to_string().encode_utf16().count();
            Some((loc, len))
        }
    }

    pub fn set_range(&self, attr: &str, location: usize, length: usize) -> Result<()> {
        if attr != "AXSelectedTextRange" {
            bail!("cannot set {attr}");
        }
        let Inner::El(e) = &self.0 else { bail!("not a text field") };
        let t = pattern::<IUIAutomationTextPattern>(e, UIA_TextPatternId).ok_or_else(|| anyhow!("this field has no selectable text"))?;
        unsafe {
            let r = t.DocumentRange()?.Clone()?;
            r.MoveEndpointByRange(TextPatternRangeEndpoint_End, &r, TextPatternRangeEndpoint_Start)?; // collapse to the start
            r.Move(TextUnit_Character, location as i32)?;
            r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, length as i32)?;
            r.Select()?;
        }
        Ok(())
    }

    pub fn actions(&self) -> Vec<String> {
        match &self.0 {
            Inner::El(e) => uia_map::actions_for(patterns_of(e)).into_iter().map(String::from).collect(),
            _ => vec![],
        }
    }

    pub fn perform(&self, action: &str) -> Result<()> {
        let Inner::El(e) = &self.0 else { bail!("cannot {action} an application") };
        unsafe {
            match action {
                "AXPress" | "AXConfirm" | "AXPick" | "AXOpen" => {
                    if let Some(p) = pattern::<IUIAutomationInvokePattern>(e, UIA_InvokePatternId) {
                        return p.Invoke().map_err(|x| anyhow!("press failed: {x}"));
                    }
                    if let Some(p) = pattern::<IUIAutomationTogglePattern>(e, UIA_TogglePatternId) {
                        return p.Toggle().map_err(|x| anyhow!("toggle failed: {x}"));
                    }
                    if let Some(p) = pattern::<IUIAutomationSelectionItemPattern>(e, UIA_SelectionItemPatternId) {
                        return p.Select().map_err(|x| anyhow!("select failed: {x}"));
                    }
                    if let Some(p) = pattern::<IUIAutomationExpandCollapsePattern>(e, UIA_ExpandCollapsePatternId) {
                        let open = p.CurrentExpandCollapseState().map(|s| s == ExpandCollapseState_Expanded).unwrap_or(false);
                        let r = if open { p.Collapse() } else { p.Expand() };
                        return r.map_err(|x| anyhow!("expand failed: {x}"));
                    }
                    if let Some(p) = pattern::<IUIAutomationLegacyIAccessiblePattern>(e, UIA_LegacyIAccessiblePatternId) {
                        return p.DoDefaultAction().map_err(|x| anyhow!("press failed: {x}"));
                    }
                    bail!("this element cannot be pressed")
                }
                "AXIncrement" | "AXDecrement" => {
                    let p = range_pattern(e).ok_or_else(|| anyhow!("this element has no range"))?;
                    let (cur, min, max) = (p.CurrentValue()?, p.CurrentMinimum()?, p.CurrentMaximum()?);
                    let step = uia_map::range_step(p.CurrentSmallChange().unwrap_or(0.0), min, max);
                    let next = if action == "AXIncrement" { (cur + step).min(max) } else { (cur - step).max(min) };
                    p.SetValue(next).map_err(|x| anyhow!("could not set the value: {x}"))
                }
                "AXScrollToVisible" => pattern::<IUIAutomationScrollItemPattern>(e, UIA_ScrollItemPatternId)
                    .ok_or_else(|| anyhow!("cannot scroll to this element"))?
                    .ScrollIntoView()
                    .map_err(|x| anyhow!("scroll failed: {x}")),
                "AXRaise" => {
                    raise(e);
                    Ok(())
                }
                other => bail!("unsupported action {other}"),
            }
        }
    }

    pub fn set_string(&self, attr: &str, value: &str) -> Result<()> {
        if attr != "AXValue" {
            bail!("cannot set {attr}");
        }
        let Inner::El(e) = &self.0 else { bail!("not a field") };
        let v = value_pattern(e).ok_or_else(|| anyhow!("this field cannot be set directly"))?;
        unsafe { v.SetValue(&BSTR::from(value)) }.map_err(|x| anyhow!("could not set the text: {x}"))
    }

    pub fn set_bool(&self, attr: &str, value: bool) -> Result<()> {
        match (&self.0, attr) {
            // Chromium and Electron wake their tree for any UIA client: nothing to switch on.
            (_, "AXManualAccessibility" | "AXEnhancedUserInterface") => Ok(()),
            (Inner::El(e), "AXFocused") if value => unsafe { e.SetFocus() }.map_err(|x| anyhow!("could not focus: {x}")),
            (Inner::App(pid), "AXFrontmost") if value => {
                let w = main_window(*pid).ok_or_else(|| anyhow!("that app has no window"))?;
                raise(&w);
                Ok(())
            }
            _ => bail!("cannot set {attr}"),
        }
    }

    pub fn is_settable(&self, attr: &str) -> bool {
        let Inner::El(e) = &self.0 else { return false };
        if attr != "AXValue" {
            return false;
        }
        if unsafe { e.CurrentIsPassword() }.map(|b| b.as_bool()).unwrap_or(false) {
            return false;
        }
        value_pattern(e).and_then(|v| unsafe { v.CurrentIsReadOnly() }.ok()).map(|ro| !ro.as_bool()).unwrap_or(false)
    }

    /// The element under a screen point (points).
    pub fn element_at(&self, x: f64, y: f64) -> Option<Element> {
        let a = uia()?;
        let k = display::scale();
        let p = POINT { x: (x * k).round() as i32, y: (y * k).round() as i32 };
        unsafe { a.ElementFromPoint(p) }.ok().map(|e| Element(Inner::El(e)))
    }
}

/// What an element shows as its value: text, a toggle state, or a number.
fn value_text(e: &IUIAutomationElement) -> Option<String> {
    unsafe {
        if let Some(v) = value_pattern(e).and_then(|v| bstr(v.CurrentValue())) {
            return Some(v);
        }
        if let Some(t) = pattern::<IUIAutomationTogglePattern>(e, UIA_TogglePatternId) {
            return t.CurrentToggleState().ok().map(|s| uia_map::toggle_value(s.0).to_string());
        }
        if let Some(r) = range_pattern(e) {
            return r.CurrentValue().ok().map(|f| if f.fract() == 0.0 { format!("{}", f as i64) } else { format!("{f}") });
        }
        if let Some(t) = pattern::<IUIAutomationTextPattern>(e, UIA_TextPatternId) {
            // An editor without a Value pattern (Notepad, Word): its text, capped.
            return bstr(t.DocumentRange().and_then(|r| r.GetText(2000)));
        }
    }
    None
}

/// Bring a window to the front and out of the minimised state.
fn raise(e: &IUIAutomationElement) {
    unsafe {
        if let Some(w) = pattern::<IUIAutomationWindowPattern>(e, UIA_WindowPatternId)
            && w.CurrentWindowVisualState().map(|s| s == WindowVisualState_Minimized).unwrap_or(false)
        {
            let _ = w.SetWindowVisualState(WindowVisualState_Normal);
        }
        if let Ok(h) = e.CurrentNativeWindowHandle()
            && !h.0.is_null()
        {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            // Windows only lets a process take the foreground if it just had input; a tap on Alt
            // counts, which is what makes this work when Marsmelo is not the front app.
            tap_alt();
            let _ = SetForegroundWindow(h);
        }
    }
}

fn tap_alt() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU, keybd_event};
    unsafe {
        keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

/// The app that has keyboard focus, as (pid, app element).
pub fn focused_app() -> Result<(i32, Element)> {
    let (_, pid) = proc::foreground().ok_or_else(|| anyhow!("no focused app"))?;
    Ok((pid as i32, Element::application(pid as i32)))
}

/// Nothing to do on Windows: UI Automation builds Chromium and Electron trees on demand.
pub fn wake_web_tree(_app: &Element) -> bool {
    false
}
