//! Parser for the override-pref tables of `nsXPLookAndFeel.cpp` (`sIntPrefs`, `sFloatPrefs`,
//! `sColorPrefs`, `sFontPrefs`). The tables only name prefs, so every variant has no default
//! (`value: ""`) and the type is the table's.

use std::collections::BTreeMap;

use super::preprocessor::{Dialect, code_text, scan_full};
use super::static_h::{Scanner, when_of};
use super::value::decode_string_literals;
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

fn table_type(ident: &str) -> Option<&'static str> {
    match ident {
        "sIntPrefs" => Some("int"),
        "sFloatPrefs" => Some("float"),
        "sColorPrefs" => Some("color"),
        "sFontPrefs" => Some("font"),
        _ => None,
    }
}

/// At the identifier's end: skips `[..]...[..] = {` and returns whether a table body starts.
fn table_open(p: &mut Scanner<'_>) -> bool {
    p.skip_trivia();
    let mut dims = 0;
    while p.i < p.b.len() && p.b[p.i] == b'[' {
        while p.i < p.b.len() && p.b[p.i] != b']' {
            p.adv();
        }
        p.i = (p.i + 1).min(p.b.len());
        dims += 1;
        p.skip_trivia();
    }
    if dims == 0 || p.i >= p.b.len() || p.b[p.i] != b'=' {
        return false;
    }
    p.i += 1;
    p.skip_trivia();
    if p.i < p.b.len() && p.b[p.i] == b'{' {
        p.i += 1;
        true
    } else {
        false
    }
}

pub fn parse_with(text: &str, want_lines: bool) -> ParseOutput {
    let sc = scan_full(text, Dialect::C);
    let mut warnings = sc.warnings;
    let code = code_text(&sc.lines, Dialect::C);
    let mut p = Scanner {
        s: &code,
        b: code.as_bytes(),
        i: 0,
        line: 1,
    };
    let mut collected = Collect::new();
    let mut tables = 0;

    'file: while p.i < p.b.len() {
        let c = p.b[p.i];
        if p.comment() {
            continue;
        }
        if c == b'"' || c == b'\'' {
            p.literal();
            continue;
        }
        if !(c.is_ascii_alphabetic() || c == b'_') {
            p.adv();
            continue;
        }
        let start = p.i;
        while p.i < p.b.len() && (p.b[p.i].is_ascii_alphanumeric() || p.b[p.i] == b'_') {
            p.i += 1;
        }
        let Some(ty) = table_type(&code[start..p.i]) else {
            continue;
        };
        let table_line = p.line;
        if !table_open(&mut p) {
            continue;
        }
        tables += 1;

        // Depth 1 is the table, depth 2 one struct entry (older revisions).
        let mut depth = 1usize;
        let mut entry_strings = 0usize;
        while depth > 0 {
            if p.i >= p.b.len() {
                warn(
                    &mut warnings,
                    format!("line {table_line}: unterminated table"),
                );
                break 'file;
            }
            if p.comment() {
                continue;
            }
            match p.b[p.i] {
                q @ (b'"' | b'\'') => {
                    let (from, line) = (p.i, p.line);
                    p.literal();
                    if q == b'\'' {
                        continue;
                    }
                    if depth >= 2 {
                        entry_strings += 1;
                    }
                    let Some(name) = decode_string_literals(&code[from..p.i]) else {
                        warn(
                            &mut warnings,
                            format!("line {line}: malformed pref name in {ty} table"),
                        );
                        continue;
                    };
                    let variant = Variant {
                        when: when_of(&sc.lines, line),
                        value: String::new(),
                        ty: ty.to_string(),
                        kind: None,
                        locked: false,
                        sticky: false,
                        mirror: None,
                        meta: BTreeMap::new(),
                    };
                    collected
                        .entry(name)
                        .or_default()
                        .push((variant, line as u32));
                }
                b'{' => {
                    depth += 1;
                    if depth == 2 {
                        entry_strings = 0;
                    }
                    p.adv();
                }
                b'}' => {
                    depth -= 1;
                    if depth == 1 && entry_strings != 1 {
                        warn(
                            &mut warnings,
                            format!(
                                "line {}: {ty} table entry with {entry_strings} string literals",
                                p.line
                            ),
                        );
                    }
                    p.adv();
                }
                _ => p.adv(),
            }
        }
    }
    if tables == 0 && !text.trim().is_empty() {
        warn(&mut warnings, "no pref tables found".to_string());
    }
    let (prefs, lines) = finish(collected, want_lines);
    ParseOutput {
        prefs,
        lines,
        warnings,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ParseOutput {
        parse_with(text, true)
    }

    /// `(name, type, when)`.
    type Want = (&'static str, &'static str, Option<&'static str>);

    struct Case {
        name: &'static str,
        input: &'static str,
        want: &'static [Want],
        warnings: usize,
    }

    #[test]
    fn cases() {
        let cases = [
            Case {
                name: "flat table with sized rows",
                input: "static const char sIntPrefs[][45] = {\n    \"ui.caretBlinkTime\",\n    \"ui.caretWidth\",\n};\n",
                want: &[
                    ("ui.caretBlinkTime", "int", None),
                    ("ui.caretWidth", "int", None),
                ],
                warnings: 0,
            },
            Case {
                name: "clang-format closes on the last entry line",
                input: "static const char sColorPrefs[][41] = {\n    \"ui.a\",\n    \"ui.b\"};\nint x = 0;\n",
                want: &[("ui.a", "color", None), ("ui.b", "color", None)],
                warnings: 0,
            },
            Case {
                name: "multi-line struct entries",
                input: "static const nsLookAndFeelIntPref sIntPrefs[] = {\n  { \"ui.windowsDefaultTheme\",\n    eMetric_WindowsDefaultTheme,\n    PR_FALSE, PR_FALSE, 0 },\n  { \"ui.caretBlinkTime\", nsLookAndFeelTypeInt::eMetric_CaretBlinkTime, false, 0 }\n};\n",
                want: &[
                    ("ui.caretBlinkTime", "int", None),
                    ("ui.windowsDefaultTheme", "int", None),
                ],
                warnings: 0,
            },
            Case {
                name: "flat char* table with the brace on the next line",
                input: "static const char* nsXPLookAndFeel::sColorPrefs[] =\n{\n  \"ui.windowBackground\",\n  \"ui.windowForeground\"\n};\n",
                want: &[
                    ("ui.windowBackground", "color", None),
                    ("ui.windowForeground", "color", None),
                ],
                warnings: 0,
            },
            Case {
                name: "color structs",
                input: "nsLookAndFeelColorPref nsXPLookAndFeel::sColorPrefs[] = {\n  { \"ui.windowBackground\", eColor_WindowBackground, PR_FALSE, 0 },\n  { \"ui.windowForeground\", eColor_WindowForeground, PR_FALSE, 0 }\n};\n",
                want: &[
                    ("ui.windowBackground", "color", None),
                    ("ui.windowForeground", "color", None),
                ],
                warnings: 0,
            },
            Case {
                name: "declaration without body and index references are not tables",
                input: "static const char sColorPrefs[][38];\nconst char* f(int i) { return sIntPrefs[i]; }\nfor (const char* pref : sFontPrefs) {}\nstatic const char sFloatPrefs[][37] = {\n  \"ui.a\"};\n",
                want: &[("ui.a", "float", None)],
                warnings: 0,
            },
            Case {
                name: "comments, including a commented-out name",
                input: "static const char sIntPrefs[][45] = {\n  // \"ui.old\",\n  \"ui.new\", /* \"ui.older\", */\n  /* \"ui.oldest\"\n  */ \"ui.newer\"\n};\n",
                want: &[("ui.new", "int", None), ("ui.newer", "int", None)],
                warnings: 0,
            },
            Case {
                name: "strings outside tables are ignored",
                input: "static const nsLiteralCString kMediaQueryPrefs[] = {\"browser.proton.enabled\"_ns};\nstatic const char sFontPrefs[][41] = {\n  \"ui.font.a\"};\nauto x = \"ui.use_standins_for_native_colors\"_ns;\nprintf(\"ui.debug\");\n",
                want: &[("ui.font.a", "font", None)],
                warnings: 0,
            },
            Case {
                name: "same name in the int and float tables",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.listVerticalInsidePadding\"};\nstatic const char sFloatPrefs[][37] = {\n  \"ui.listVerticalInsidePadding\"};\n",
                want: &[
                    ("ui.listVerticalInsidePadding", "float", None),
                    ("ui.listVerticalInsidePadding", "int", None),
                ],
                warnings: 0,
            },
            Case {
                name: "duplicate in one table",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.a\",\n  \"ui.a\"};\n",
                want: &[("ui.a", "int", None)],
                warnings: 0,
            },
            Case {
                name: "preprocessor condition inside a table",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.a\",\n#ifdef X\n  \"ui.b\",\n#endif\n  \"ui.c\"};\n",
                want: &[
                    ("ui.a", "int", None),
                    ("ui.b", "int", Some("defined(X)")),
                    ("ui.c", "int", None),
                ],
                warnings: 0,
            },
            Case {
                name: "font table",
                input: "static const char sFontPrefs[][41] = {\n  \"ui.font.caption\",\n  \"ui.font.menu\"};\n",
                want: &[
                    ("ui.font.caption", "font", None),
                    ("ui.font.menu", "font", None),
                ],
                warnings: 0,
            },
            Case {
                name: "unterminated table keeps names so far and warns",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.a\",\n  \"ui.b\"",
                want: &[("ui.a", "int", None), ("ui.b", "int", None)],
                warnings: 1,
            },
            Case {
                name: "struct entry without exactly one string",
                input: "nsLookAndFeelIntPref sIntPrefs[] = {\n  { \"ui.a\", \"ui.b\", 0 },\n  { eMetric_X, 0 }\n};\n",
                want: &[("ui.a", "int", None), ("ui.b", "int", None)],
                warnings: 2,
            },
            Case {
                name: "no tables in a non-empty file",
                input: "int main() { return 0; }\n",
                want: &[],
                warnings: 1,
            },
            Case {
                name: "empty file",
                input: "",
                want: &[],
                warnings: 0,
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<(&str, &str, Option<&str>)> = out
                .prefs
                .iter()
                .flat_map(|(name, vs)| {
                    vs.iter()
                        .map(move |v| (name.as_str(), v.ty.as_str(), v.when.as_deref()))
                })
                .collect();
            assert_eq!(got, c.want, "{}", c.name);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
            assert!(
                out.prefs
                    .values()
                    .flatten()
                    .all(|v| v.value.is_empty() && v.kind.is_none() && v.mirror.is_none()),
                "{}",
                c.name
            );
        }
    }

    #[test]
    fn definition_lines() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static [(&'static str, &'static [u32])],
        }
        let cases = [
            Case {
                name: "flat table",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.a\",\n\n  \"ui.b\"};\n",
                want: &[("ui.a", &[2]), ("ui.b", &[4])],
            },
            Case {
                name: "multi-line struct entry reports the string literal line",
                input: "nsLookAndFeelIntPref sIntPrefs[] = {\n  {\n    \"ui.a\",\n    eMetric_X, 0 },\n  { \"ui.b\", eMetric_Y, 0 }\n};\n",
                want: &[("ui.a", &[3]), ("ui.b", &[5])],
            },
            Case {
                name: "#ifdef in a table",
                input: "static const char sIntPrefs[][45] = {\n  \"ui.a\",\n#ifdef X\n  \"ui.b\",\n#endif\n  \"ui.c\"};\n",
                want: &[("ui.a", &[2]), ("ui.b", &[4]), ("ui.c", &[6])],
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<(&str, &[u32])> = out
                .lines
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_slice()))
                .collect();
            assert_eq!(got, c.want, "{}: {:?}", c.name, out.warnings);
        }
    }
}
