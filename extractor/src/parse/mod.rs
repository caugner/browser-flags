use std::collections::BTreeMap;

pub mod about_flags;
pub mod blink;
pub mod flag_descriptions;
pub mod flag_metadata;
pub mod json5;
pub mod lookandfeel;
pub mod prefs_js;
pub mod preprocessor;
pub mod static_h;
pub mod static_yaml;
pub mod value;

pub use crate::model::{Format, ParseOutput, ParsedFile, Variant};

/// Never panics; problems become `warnings`. `lines` stays empty (see `parse_with_lines`).
pub fn parse(format: Format, text: &str) -> ParseOutput {
    parse_impl(format, text, false)
}

/// Like `parse`, but also fills `lines`; costs extra, so the history path does not use it.
pub fn parse_with_lines(format: Format, text: &str) -> ParseOutput {
    parse_impl(format, text, true)
}

fn parse_impl(format: Format, text: &str, lines: bool) -> ParseOutput {
    match format {
        Format::PrefsJs => prefs_js::parse_with(text, lines),
        Format::StaticYaml => static_yaml::parse_with(text, lines),
        Format::StaticH => static_h::parse_with(text, lines),
        Format::LookAndFeelCpp => lookandfeel::parse_with(text, lines),
        Format::BlinkJson5 => blink::parse_json5_with(text, lines),
        Format::BlinkIn => blink::parse_in_with(text, lines),
        Format::AboutFlagsCc => about_flags::parse_with(text, lines),
        Format::FlagMetadataJson => flag_metadata::parse_metadata_with(text, lines),
        Format::FlagListJson => flag_metadata::parse_list_with(text, lines),
    }
}

/// Flag name to its variants with the 1-based line each was defined on.
pub(crate) type Collect = BTreeMap<String, Vec<(Variant, u32)>>;

/// Sorts and deduplicates all variant lists; a duplicate keeps its lowest line. The second
/// result holds one line per variant, in variant order, and is empty unless `want_lines`.
pub(crate) fn finish(
    collected: Collect,
    want_lines: bool,
) -> (ParsedFile, BTreeMap<String, Vec<u32>>) {
    let mut prefs = ParsedFile::new();
    let mut lines = BTreeMap::new();
    for (name, mut list) in collected {
        if list.len() > 1 {
            list.sort();
            list.dedup_by(|b, a| a.0 == b.0);
        }
        if want_lines {
            lines.insert(name.clone(), list.iter().map(|(_, l)| *l).collect());
        }
        prefs.insert(name, list.into_iter().map(|(v, _)| v).collect());
    }
    (prefs, lines)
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
        for fmt in crate::model::FORMATS {
            for input in inputs {
                assert_lines_parallel(&parse_with_lines(fmt, input));
                assert!(parse(fmt, input).lines.is_empty());
            }
            let long = "(".repeat(100_000);
            assert_lines_parallel(&parse_with_lines(fmt, &long));
            let bin: String = (0u8..=255).map(char::from).collect::<String>().repeat(50);
            assert_lines_parallel(&parse_with_lines(fmt, &bin));
        }
    }

    fn assert_lines_parallel(out: &ParseOutput) {
        assert_eq!(out.lines.len(), out.prefs.len());
        for (name, variants) in &out.prefs {
            let lines = &out.lines[name];
            assert_eq!(lines.len(), variants.len(), "{name}");
            assert!(lines.iter().all(|l| *l >= 1), "{name}: {lines:?}");
        }
    }

    #[test]
    fn finish_keeps_lowest_line_of_duplicates() {
        struct Case {
            name: &'static str,
            input: &'static [(&'static str, u32)],
            want: &'static [u32],
        }
        let v = |value: &str| Variant {
            when: None,
            value: value.into(),
            ty: "int".into(),
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: BTreeMap::new(),
        };
        let cases = [
            Case {
                name: "duplicate keeps lowest",
                input: &[("1", 9), ("1", 3), ("1", 5)],
                want: &[3],
            },
            Case {
                name: "lines follow variant order",
                input: &[("2", 1), ("1", 7)],
                want: &[7, 1],
            },
        ];
        for c in cases {
            let list = c.input.iter().map(|(x, l)| (v(x), *l)).collect();
            let (prefs, lines) = finish(BTreeMap::from([("a".to_string(), list)]), true);
            assert_eq!(lines["a"], c.want, "{}", c.name);
            assert_eq!(prefs["a"].len(), c.want.len(), "{}", c.name);
        }
    }
}
