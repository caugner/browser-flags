pub mod lookandfeel;
pub mod prefs_js;
pub mod preprocessor;
pub mod static_h;
pub mod static_yaml;
pub mod value;

pub use crate::model::{Format, ParseOutput, ParsedFile, Variant};

/// Never panics; problems become `warnings`.
pub fn parse(format: Format, text: &str) -> ParseOutput {
    match format {
        Format::PrefsJs => prefs_js::parse(text),
        Format::StaticYaml => static_yaml::parse(text),
        Format::StaticH => static_h::parse(text),
        Format::LookAndFeelCpp => lookandfeel::parse(text),
    }
}

/// Sorts and deduplicates all variant lists.
pub(crate) fn finish(prefs: &mut ParsedFile) {
    for v in prefs.values_mut() {
        v.sort();
        v.dedup();
    }
}

/// Warnings are capped so that a binary blob cannot produce millions of them.
pub(crate) fn warn(warnings: &mut Vec<String>, msg: String) {
    const MAX: usize = 200;
    match warnings.len() {
        n if n < MAX => warnings.push(msg),
        MAX => warnings.push("too many warnings, further ones suppressed".to_string()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_panics_on_garbage() {
        let inputs: &[&str] = &[
            "",
            "\0",
            "pref(",
            "pref(\"a\"",
            "pref(\"a\", \"unterminated",
            "/* unterminated",
            "- name:",
            "- name: a\n  value: >-\n",
            "- name: a\n  value: '",
            "VARCACHE_PREF(",
            "VARCACHE_PREF(\"a\", b, c",
            "#if\n#else\n#endif\n#endif\n",
            "\u{feff}\u{fffd}\u{fffd}\r\r\n\n",
            "pref(\"\\x",
            "pref(\"\\ud83d",
            "sIntPrefs[] = {",
            "sColorPrefs[][4] = {\"ui.a",
        ];
        for fmt in [
            Format::PrefsJs,
            Format::StaticYaml,
            Format::StaticH,
            Format::LookAndFeelCpp,
        ] {
            for input in inputs {
                let _ = parse(fmt, input);
            }
            let long = "(".repeat(100_000);
            let _ = parse(fmt, &long);
            let bin: String = (0u8..=255).map(char::from).collect::<String>().repeat(50);
            let _ = parse(fmt, &bin);
        }
    }
}
