//! How Windows UI Automation names map onto the macOS Accessibility names the rest of
//! Marsmelo is written against ("AXButton", "AXPress", ...). Pure data, so it is tested on
//! every OS even though only the Windows backend calls it.

#![cfg_attr(not(windows), allow(dead_code))]

/// UIA control type id (50000..50040) to an AX role.
pub fn role_for_control_type(id: i32, read_only_document: bool) -> &'static str {
    match id {
        50000 => "AXButton",
        50001 => "AXGroup", // calendar
        50002 => "AXCheckBox",
        50003 => "AXComboBox",
        50004 => "AXTextField",
        50005 => "AXLink",
        50006 => "AXImage",
        50007 => "AXRow", // list item
        50008 => "AXList",
        50009 => "AXMenu",
        50010 => "AXMenuBar",
        50011 => "AXMenuItem",
        50012 => "AXProgressIndicator",
        50013 => "AXRadioButton",
        50014 => "AXScrollBar",
        50015 => "AXSlider",
        50016 => "AXIncrementor", // spinner
        50017 => "AXGroup",       // status bar
        50018 => "AXTabGroup",
        50019 => "AXTab",
        50020 => "AXStaticText",
        50021 => "AXToolbar",
        50022 => "AXHelpTag",
        50023 => "AXOutline",
        50024 => "AXOutlineRow",
        50025 => "AXGroup", // custom
        50026 => "AXGroup",
        50027 => "AXHandle",
        50028 => "AXTable",
        50029 => "AXRow", // data item
        50030 => {
            if read_only_document {
                "AXWebArea"
            } else {
                "AXTextArea"
            }
        }
        50031 => "AXMenuButton", // split button
        50032 => "AXWindow",
        50033 => "AXGroup", // pane
        50034 => "AXGroup", // header
        50035 => "AXButton", // header item (sortable column)
        50036 => "AXTable",
        50037 => "AXGroup", // title bar
        50038 => "AXSplitter",
        50039 => "AXGroup",
        50040 => "AXToolbar", // app bar
        _ => "AXUnknown",
    }
}

/// The role to report: a password box is always the secure kind, whatever its control type.
pub fn role_with_password(id: i32, read_only_document: bool, is_password: bool) -> &'static str {
    if is_password { "AXSecureTextField" } else { role_for_control_type(id, read_only_document) }
}

/// UIA ToggleState (0 off, 1 on, 2 indeterminate) as the text a Mac checkbox reports.
pub fn toggle_value(state: i32) -> &'static str {
    match state {
        1 => "1",
        2 => "2",
        _ => "0",
    }
}

/// Which AX actions an element offers, from the UIA patterns it supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Patterns {
    pub invoke: bool,
    pub toggle: bool,
    pub select: bool,
    pub expand: bool,
    pub legacy_default: bool,
    pub range: bool,
    pub scroll_item: bool,
    pub window: bool,
}

pub fn actions_for(p: Patterns) -> Vec<&'static str> {
    let mut v = Vec::new();
    if p.invoke || p.toggle || p.select || p.expand || p.legacy_default {
        v.push("AXPress");
    }
    if p.select {
        v.push("AXPick");
    }
    if p.range {
        v.push("AXIncrement");
        v.push("AXDecrement");
    }
    if p.scroll_item {
        v.push("AXScrollToVisible");
    }
    if p.window {
        v.push("AXRaise");
    }
    v
}

/// The step a slider-like control takes on increment / decrement.
pub fn range_step(small_change: f64, min: f64, max: f64) -> f64 {
    if small_change > 0.0 { small_change } else { ((max - min) / 10.0).max(f64::EPSILON) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_become_the_roles_the_digest_expects() {
        assert_eq!(role_for_control_type(50000, false), "AXButton");
        assert_eq!(role_for_control_type(50004, false), "AXTextField");
        assert_eq!(role_for_control_type(50020, false), "AXStaticText");
        assert_eq!(role_for_control_type(50030, true), "AXWebArea");
        assert_eq!(role_for_control_type(50030, false), "AXTextArea");
        assert_eq!(role_for_control_type(1, false), "AXUnknown");
    }

    #[test]
    fn password_boxes_are_always_secure() {
        assert_eq!(role_with_password(50004, false, true), "AXSecureTextField");
        assert_eq!(role_with_password(50004, false, false), "AXTextField");
    }

    #[test]
    fn every_role_that_can_be_clicked_is_in_the_interactive_list() {
        // The snapshot keeps an element when its role is in the interactive list (or it offers
        // a press action). Buttons, links, fields and menu items must be, whatever the OS.
        for id in [50000, 50002, 50003, 50004, 50005, 50011, 50013, 50015, 50019] {
            let r = role_for_control_type(id, false);
            assert!(crate::is_interactive_role(r), "{r} should be interactive");
        }
    }

    #[test]
    fn actions_follow_patterns() {
        assert!(actions_for(Patterns::default()).is_empty());
        assert_eq!(actions_for(Patterns { invoke: true, ..Default::default() }), ["AXPress"]);
        let sel = actions_for(Patterns { select: true, ..Default::default() });
        assert!(sel.contains(&"AXPress") && sel.contains(&"AXPick"));
        let r = actions_for(Patterns { range: true, ..Default::default() });
        assert_eq!(r, ["AXIncrement", "AXDecrement"]);
    }

    #[test]
    fn toggle_and_range_helpers() {
        assert_eq!(toggle_value(1), "1");
        assert_eq!(toggle_value(0), "0");
        assert_eq!(toggle_value(2), "2");
        assert_eq!(range_step(5.0, 0.0, 100.0), 5.0);
        assert_eq!(range_step(0.0, 0.0, 100.0), 10.0);
    }
}
