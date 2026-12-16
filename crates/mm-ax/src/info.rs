//! What kind of element something is, for safety checks (secure text fields, password fields).

use crate::Element;

/// The parts of an Accessibility element that decide whether it may be touched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementInfo {
    pub role: String,
    pub subrole: Option<String>,
    /// AXRoleDescription, e.g. "secure text field".
    pub role_description: Option<String>,
    pub label: Option<String>,
}

pub fn info_of(el: &Element) -> ElementInfo {
    ElementInfo {
        role: el.attr_string("AXRole").unwrap_or_default(),
        subrole: el.attr_string("AXSubrole"),
        role_description: el.attr_string("AXRoleDescription"),
        label: el
            .attr_string("AXTitle")
            .filter(|s| !s.is_empty())
            .or_else(|| el.attr_string("AXDescription").filter(|s| !s.is_empty()))
            .or_else(|| el.attr_string("AXPlaceholderValue").filter(|s| !s.is_empty())),
    }
}

/// The element under a screen point.
pub fn info_at(x: f64, y: f64) -> Option<ElementInfo> {
    Element::system_wide().element_at(x, y).map(|e| info_of(&e))
}

/// The element that has keyboard focus in an app.
pub fn focused_info(pid: i32) -> Option<ElementInfo> {
    crate::focused_element(pid).map(|e| info_of(&e))
}

/// Name of an application process (its Accessibility title).
pub fn app_name(pid: i32) -> Option<String> {
    Element::application(pid).attr_string("AXTitle").filter(|s| !s.is_empty())
}
