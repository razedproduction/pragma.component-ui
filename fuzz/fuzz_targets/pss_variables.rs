#![no_main]

use libfuzzer_sys::fuzz_target;
use pragma_ui_style::StyleVariables;

fuzz_target!(|data: &[u8]| {
    let Ok(value) = core::str::from_utf8(data) else {
        return;
    };

    let mut variables = StyleVariables::default();
    variables.set("--fuzz", value);
    let _ = variables.resolve_value("var(--fuzz)");
    let _ = variables.resolve_value(value);
});
