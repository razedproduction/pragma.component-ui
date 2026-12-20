#![no_main]

use libfuzzer_sys::fuzz_target;
use pragma_ui_style::{SelectorNode, StateFlags, StyleSheet};

fuzz_target!(|data: &[u8]| {
    let Ok(source) = core::str::from_utf8(data) else {
        return;
    };

    if let Ok(sheet) = StyleSheet::parse(source) {
        let path = [SelectorNode {
            kind: "element",
            name: None,
            classes: &[],
            state: StateFlags::NONE,
            child_index: 1,
            is_last_child: true,
            focus_within: false,
        }];
        let variables = sheet.variables_for(&path, None, |_| true);
        let _ = variables.resolve_value(source);
    }
});
