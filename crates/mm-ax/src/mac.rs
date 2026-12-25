//! The macOS backend: Accessibility (AXUIElement) through Core Foundation.

use crate::ffi::*;
use crate::{Basics, Details, Rect, basics_one_by_one, details_one_by_one};
use anyhow::{Result, anyhow, bail};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFGetTypeID, CFRelease, CFRetain, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use std::ffi::c_void;

/// Whether this process may use Accessibility. With `prompt`, macOS shows its
/// own "allow" dialog the first time.
pub fn is_trusted(prompt: bool) -> bool {
    unsafe {
        if !prompt {
            return AXIsProcessTrusted();
        }
        let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
        let dict = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
        AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef() as _)
    }
}

/// An owned reference to one accessibility element.
pub struct Element(AXUIElementRef);

unsafe impl Send for Element {}
unsafe impl Sync for Element {}

impl Clone for Element {
    fn clone(&self) -> Self {
        unsafe { CFRetain(self.0) };
        Element(self.0)
    }
}

impl Drop for Element {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn cfstr(s: &str) -> CFString {
    CFString::new(s)
}

impl Element {
    /// Takes ownership of a +1 reference.
    unsafe fn from_create(r: AXUIElementRef) -> Option<Element> {
        if r.is_null() { None } else { Some(Element(r)) }
    }

    pub fn system_wide() -> Element {
        unsafe { Element(AXUIElementCreateSystemWide()) }
    }

    pub fn application(pid: i32) -> Element {
        let e = unsafe { Element(AXUIElementCreateApplication(pid)) };
        unsafe { AXUIElementSetMessagingTimeout(e.0, 1.0) };
        e
    }

    /// How long this element may take to answer.
    pub(crate) fn set_timeout(&self, secs: f32) {
        unsafe { AXUIElementSetMessagingTimeout(self.0, secs) };
    }

    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        let err = unsafe { AXUIElementGetPid(self.0, &mut pid) };
        (err == kAXErrorSuccess).then_some(pid)
    }

    /// Raw attribute value, retained.
    fn attr(&self, name: &str) -> Option<CFType> {
        let mut v: CFTypeRef = std::ptr::null();
        let key = cfstr(name);
        let err = unsafe { AXUIElementCopyAttributeValue(self.0, key.as_concrete_TypeRef(), &mut v) };
        if err != kAXErrorSuccess || v.is_null() {
            return None;
        }
        Some(unsafe { CFType::wrap_under_create_rule(v) })
    }

    /// Several attributes in one round trip, in the order asked. An app that has no value for one
    /// answers with an error object in its place, which the readers below turn into None.
    /// None as a whole: this app does not support the batch call.
    fn attrs(&self, names: &[&'static str]) -> Option<Vec<CFType>> {
        let keys: Vec<CFString> = names.iter().map(|n| CFString::from_static_string(n)).collect();
        let keys = CFArray::from_CFTypes(&keys);
        let mut out: CFArrayRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyMultipleAttributeValues(self.0, keys.as_concrete_TypeRef(), 0, &mut out) };
        if out.is_null() {
            return None;
        }
        let out: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
        let v: Vec<CFType> = out.iter().map(|x| (*x).clone()).collect();
        (err == kAXErrorSuccess && v.len() == names.len()).then_some(v)
    }

    /// Role, place and children, in one round trip instead of four.
    pub(crate) fn basics(&self) -> Basics {
        let Some(v) = self.attrs(&["AXRole", "AXPosition", "AXSize", "AXChildren"]) else { return basics_one_by_one(self) };
        Basics { role: cf_to_string(&v[0]).unwrap_or_default(), frame: cf_frame(&v[1], &v[2]), children: cf_elements(&v[3]) }
    }

    /// Everything the list shows about an element, in one round trip instead of up to eight.
    pub(crate) fn details(&self, secret: bool) -> Details {
        // A password's value is never even asked for.
        let names = ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp", "AXSubrole", "AXFocused", "AXEnabled", "AXValue"];
        let Some(v) = self.attrs(if secret { &names[..7] } else { &names }) else { return details_one_by_one(self, secret) };
        let flag = |i: usize| v[i].downcast::<CFBoolean>().map(bool::from);
        Details {
            label: v[..4].iter().find_map(cf_to_string),
            subrole: cf_to_string(&v[4]),
            focused: flag(5).unwrap_or(false),
            disabled: flag(6) == Some(false),
            value: v.get(7).and_then(cf_to_string),
        }
    }

    pub fn attr_string(&self, name: &str) -> Option<String> {
        self.attr(name).and_then(|v| cf_to_string(&v))
    }

    pub fn attr_f64(&self, name: &str) -> Option<f64> {
        self.attr(name).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64())
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        self.attr(name).and_then(|v| v.downcast::<CFBoolean>().map(bool::from))
    }

    pub fn attr_element(&self, name: &str) -> Option<Element> {
        let v = self.attr(name)?;
        if v.type_of() != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        let r = v.as_CFTypeRef();
        unsafe { CFRetain(r) };
        Some(Element(r))
    }

    pub fn attr_elements(&self, name: &str) -> Vec<Element> {
        let Some(v) = self.attr(name) else { return vec![] };
        cf_elements(&v)
    }

    pub fn frame(&self) -> Option<Rect> {
        cf_frame(&self.attr("AXPosition")?, &self.attr("AXSize")?)
    }

    /// A CFRange attribute such as AXSelectedTextRange, as (location, length) in UTF-16 units.
    pub fn attr_range(&self, name: &str) -> Option<(usize, usize)> {
        let v = self.attr(name)?;
        let mut r = CFRangeRaw::default();
        let ok = unsafe { AXValueGetValue(v.as_CFTypeRef(), kAXValueCFRangeType, &mut r as *mut _ as *mut c_void) };
        (ok && r.location >= 0 && r.length >= 0).then_some((r.location as usize, r.length as usize))
    }

    pub fn set_range(&self, attr: &str, location: usize, length: usize) -> Result<()> {
        let r = CFRangeRaw { location: location as isize, length: length as isize };
        let v = unsafe { AXValueCreate(kAXValueCFRangeType, &r as *const _ as *const c_void) };
        if v.is_null() {
            bail!("could not build a range");
        }
        let v: CFType = unsafe { CFType::wrap_under_create_rule(v) };
        let k = cfstr(attr);
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn actions(&self) -> Vec<String> {
        let mut arr: CFArrayRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyActionNames(self.0, &mut arr) };
        if err != kAXErrorSuccess || arr.is_null() {
            return vec![];
        }
        let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(arr) };
        arr.iter().filter_map(|v| cf_to_string(&v)).collect()
    }

    pub fn perform(&self, action: &str) -> Result<()> {
        let a = cfstr(action);
        let err = unsafe { AXUIElementPerformAction(self.0, a.as_concrete_TypeRef()) };
        ax_result(err, action)
    }

    pub fn set_string(&self, attr: &str, value: &str) -> Result<()> {
        let k = cfstr(attr);
        let v = cfstr(value);
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn set_bool(&self, attr: &str, value: bool) -> Result<()> {
        let k = cfstr(attr);
        let v = if value { CFBoolean::true_value() } else { CFBoolean::false_value() };
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn is_settable(&self, attr: &str) -> bool {
        let k = cfstr(attr);
        let mut s: u8 = 0;
        let err = unsafe { AXUIElementIsAttributeSettable(self.0, k.as_concrete_TypeRef(), &mut s) };
        err == kAXErrorSuccess && s != 0
    }

    pub fn element_at(&self, x: f64, y: f64) -> Option<Element> {
        let mut out: AXUIElementRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyElementAtPosition(self.0, x as f32, y as f32, &mut out) };
        if err != kAXErrorSuccess { None } else { unsafe { Element::from_create(out) } }
    }
}

#[allow(non_upper_case_globals)]
fn ax_result(err: AXError, what: &str) -> Result<()> {
    match err {
        kAXErrorSuccess => Ok(()),
        kAXErrorAPIDisabled => bail!("Accessibility permission is off for Marsmelo"),
        e => Err(anyhow!("accessibility call {what} failed ({e})")),
    }
}

fn cf_frame(pos: &CFType, size: &CFType) -> Option<Rect> {
    let mut p = CGPoint::default();
    let mut s = CGSize::default();
    unsafe {
        // Anything else in their place (null, a string) must not reach AXValueGetValue.
        if pos.type_of() != AXValueGetTypeID() || size.type_of() != AXValueGetTypeID() {
            return None;
        }
        // False for the error object of a missing attribute.
        if !AXValueGetValue(pos.as_CFTypeRef(), kAXValueCGPointType, &mut p as *mut _ as *mut c_void)
            || !AXValueGetValue(size.as_CFTypeRef(), kAXValueCGSizeType, &mut s as *mut _ as *mut c_void)
        {
            return None;
        }
    }
    Some(Rect { x: p.x, y: p.y, w: s.width, h: s.height })
}

fn cf_to_string(v: &CFType) -> Option<String> {
    if let Some(s) = v.downcast::<CFString>() {
        let s = s.to_string();
        return if s.is_empty() { None } else { Some(s) };
    }
    if let Some(n) = v.downcast::<CFNumber>() {
        return n.to_f64().map(|f| if f.fract() == 0.0 { format!("{}", f as i64) } else { format!("{f}") });
    }
    if let Some(b) = v.downcast::<CFBoolean>() {
        return Some(bool::from(b).to_string());
    }
    None
}

fn cf_elements(v: &CFType) -> Vec<Element> {
    let r = v.as_CFTypeRef();
    if unsafe { CFGetTypeID(r) } != CFArray::<CFType>::type_id() {
        return vec![];
    }
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(r as CFArrayRef) };
    let ax_id = unsafe { AXUIElementGetTypeID() };
    arr.iter()
        .filter(|e| e.type_of() == ax_id)
        .map(|e| {
            let r = e.as_CFTypeRef();
            unsafe { CFRetain(r) };
            Element(r)
        })
        .collect()
}

/// The app that has keyboard focus, as (pid, app element).
pub fn focused_app() -> Result<(i32, Element)> {
    if !is_trusted(false) {
        bail!("Accessibility permission is off for Marsmelo");
    }
    let sys = Element::system_wide();
    // Stage Manager (and a click on its strip) can leave nothing with keyboard focus; the
    // front-most normal window is then the app the person means.
    let pid = match sys.attr_element("AXFocusedApplication").and_then(|a| a.pid()) {
        Some(pid) => pid,
        None => topmost_window_pid().ok_or_else(|| anyhow!("no focused app"))?,
    };
    Ok((pid, Element::application(pid)))
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
}

/// Owners whose windows are never the app the person is working in.
const SYSTEM_OWNERS: &[&str] = &["WindowManager", "Dock", "Window Server", "Control Center", "SystemUIServer", "Notification Center"];

/// Pid that owns the front-most ordinary on-screen window, other than Marsmelo's own.
fn topmost_window_pid() -> Option<i32> {
    use core_foundation::dictionary::CFDictionary;
    // On-screen only (1), without desktop elements (16). The list is ordered front to back.
    let raw = unsafe { CGWindowListCopyWindowInfo(1 | 16, 0) };
    if raw.is_null() {
        return None;
    }
    let list: CFArray<CFDictionary<CFString, CFType>> = unsafe { CFArray::wrap_under_create_rule(raw) };
    let me = std::process::id() as i32;
    let (k_layer, k_pid, k_owner) = (CFString::new("kCGWindowLayer"), CFString::new("kCGWindowOwnerPID"), CFString::new("kCGWindowOwnerName"));
    for w in list.iter() {
        let num = |k: &CFString| w.find(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64());
        if num(&k_layer) != Some(0) {
            continue;
        }
        let Some(pid) = num(&k_pid).map(|p| p as i32) else { continue };
        if pid == me {
            continue;
        }
        let owner = w.find(&k_owner).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default();
        if SYSTEM_OWNERS.contains(&owner.as_str()) {
            continue;
        }
        return Some(pid);
    }
    None
}

/// Chromium and Electron apps only build their tree when asked, and it takes them a moment.
/// True for an Electron app: only those know the first of the two.
pub fn wake_web_tree(app: &Element) -> bool {
    let electron = app.set_bool("AXManualAccessibility", true).is_ok();
    let _ = app.set_bool("AXEnhancedUserInterface", true);
    electron
}


#[cfg(test)]
mod tests {
    use crate::{SnapshotOptions, snapshot};

    /// Needs a real window in front and the Accessibility permission:
    /// `cargo test -p mm-ax -- --ignored --nocapture` with, say, Music or Safari in front.
    #[test]
    #[ignore = "reads the window in front"]
    fn the_batched_read_sees_the_same_window_faster() {
        std::thread::sleep(std::time::Duration::from_secs(3)); // time to bring an app forward
        let front = Some(super::focused_app().expect("Accessibility permission").0);
        let read = |one_by_one| snapshot(front, &SnapshotOptions { one_by_one, ..Default::default() }).unwrap();
        read(false); // wake the app's tree
        let (slow, fast) = (read(true), read(false));
        println!("{}: {} elements, one by one {} ms, batched {} ms", fast.app, fast.nodes.len(), slow.took_ms, fast.took_ms);
        assert_eq!(slow.to_prompt(), fast.to_prompt());
    }
}
