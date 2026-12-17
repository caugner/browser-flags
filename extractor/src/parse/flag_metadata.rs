//! `chrome/browser/flag-metadata.json` (expiry per flag) and
//! `chrome/browser/flag-never-expire-list.json`.

use std::collections::BTreeSet;
use std::ops::Range;

use super::json5::{LineIndex, Value, parse_value};
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

/// Objects and strings directly inside the outermost array, so that one broken entry costs
/// only that entry. A `bool` marks strings.
fn items(text: &str, idx: &LineIndex, warnings: &mut Vec<String>) -> Vec<(Range<usize>, bool)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_array = false;
    let mut open: Option<usize> = None;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = text[i..].find('\n').map_or(b.len(), |n| i + n);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                continue;
            }
            q @ (b'"' | b'\'') => {
                let start = i;
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                if in_array && depth == 1 {
                    out.push((start..i, true));
                }
                continue;
            }
            b'[' => {
                in_array |= depth == 0;
                depth += 1;
            }
            b'{' => {
                if in_array && depth == 1 {
                    open = Some(i);
                }
                depth += 1;
            }
            b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if in_array
                    && depth == 1
                    && b[i] == b'}'
                    && let Some(start) = open.take()
                {
                    out.push((start..i + 1, false));
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(start) = open {
        warn(
            warnings,
            format!("line {}: unterminated entry", idx.number(start)),
        );
    }
    if !in_array && !text.trim().is_empty() {
        warn(warnings, "no top-level array".to_string());
    }
    out
}

fn variant(value: String, ty: &str) -> Variant {
    Variant {
        when: None,
        value,
        ty: ty.to_string(),
        kind: None,
        locked: false,
        sticky: false,
        mirror: None,
        meta: Default::default(),
    }
}

/// `[{ "name": ..., "owners": [...], "expiry_milestone": N }, ...]`. Owners are never read.
pub fn parse_metadata_with(text: &str, lines: bool) -> ParseOutput {
    let mut warnings = Vec::new();
    let mut collected = Collect::new();
    let idx = LineIndex::new(text);
    let mut seen = BTreeSet::new();
    for (span, is_string) in items(text, &idx, &mut warnings) {
        let at = idx.number(span.start);
        if is_string {
            warn(&mut warnings, format!("line {at}: unexpected string entry"));
            continue;
        }
        let obj = match parse_value(&text[..span.end], span.start) {
            Ok((obj, _)) => obj,
            Err(e) => {
                let msg = format!("line {}: {}", idx.number(e.pos), e.msg);
                warn(&mut warnings, msg);
                continue;
            }
        };
        let Some(name_member) = obj.member("name") else {
            warn(&mut warnings, format!("line {at}: entry without `name`"));
            continue;
        };
        let line = idx.number(name_member.pos);
        let name = match &name_member.value {
            Value::Str(s) if !s.is_empty() => s.clone(),
            _ => {
                warn(&mut warnings, format!("line {line}: invalid `name`"));
                continue;
            }
        };
        let expiry = match obj.member("expiry_milestone").map(|m| &m.value) {
            Some(Value::Num(n)) => n.clone(),
            Some(Value::Str(s)) => s.clone(),
            None => String::new(),
            Some(_) => {
                warn(
                    &mut warnings,
                    format!("line {line}: `expiry_milestone` of `{name}` is not a number"),
                );
                String::new()
            }
        };
        if !seen.insert(name.clone()) {
            warn(
                &mut warnings,
                format!("line {line}: duplicate flag `{name}`"),
            );
        }
        collected
            .entry(name)
            .or_default()
            .push((variant(expiry, "milestone"), line));
    }
    let (prefs, line_map) = finish(collected, lines);
    ParseOutput {
        prefs,
        lines: line_map,
        warnings,
        ..Default::default()
    }
}

/// `["flag-a", "flag-b", ...]`.
pub fn parse_list_with(text: &str, lines: bool) -> ParseOutput {
    let mut warnings = Vec::new();
    let mut collected = Collect::new();
    let idx = LineIndex::new(text);
    for (span, is_string) in items(text, &idx, &mut warnings) {
        let at = idx.number(span.start);
        if !is_string {
            warn(
                &mut warnings,
                format!("line {at}: unexpected non-string entry"),
            );
            continue;
        }
        match parse_value(&text[..span.end], span.start) {
            Ok((Value::Str(name), _)) if !name.is_empty() => {
                collected
                    .entry(name)
                    .or_default()
                    .push((variant("true".to_string(), "never-expire"), at));
            }
            Ok(_) => warn(&mut warnings, format!("line {at}: empty name")),
            Err(e) => {
                let msg = format!("line {}: {}", idx.number(e.pos), e.msg);
                warn(&mut warnings, msg);
            }
        }
    }
    let (prefs, line_map) = finish(collected, lines);
    ParseOutput {
        prefs,
        lines: line_map,
        warnings,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(name, value, line)`.
    type Want = (&'static str, &'static str, u32);

    struct Case {
        name: &'static str,
        input: &'static str,
        want: &'static [Want],
        warnings: usize,
    }

    fn check(cases: &[Case], parse: fn(&str, bool) -> ParseOutput, ty: &str) {
        for c in cases {
            let out = parse(c.input, true);
            let got: Vec<(String, String, u32)> = out
                .prefs
                .iter()
                .flat_map(|(n, vs)| {
                    vs.iter().zip(&out.lines[n]).map(|(v, l)| {
                        assert_eq!(v.ty, ty, "{}", c.name);
                        assert!(v.meta.is_empty() && v.when.is_none(), "{}", c.name);
                        (n.clone(), v.value.clone(), *l)
                    })
                })
                .collect();
            let want: Vec<(String, String, u32)> = c
                .want
                .iter()
                .map(|(n, v, l)| (n.to_string(), v.to_string(), *l))
                .collect();
            assert_eq!(got, want, "{}", c.name);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
            assert_eq!(parse(c.input, false).prefs, out.prefs, "{}", c.name);
        }
    }

    #[test]
    fn metadata() {
        let cases = [
            Case {
                name: "header comment, owners dropped, trailing comma",
                input: "// Copyright\n// comment: [ { \"name\": \"no\" } ]\n[\n  {\n    \"name\": \"a\",\n    \"owners\": [ \"x@y.z\", \"//path/OWNERS\" ],\n    \"expiry_milestone\": 165\n  },\n  { \"name\": \"b\", \"owners\": [], \"expiry_milestone\": -1 },\n]\n",
                want: &[("a", "165", 5), ("b", "-1", 9)],
                warnings: 0,
            },
            Case {
                name: "missing and string expiry",
                input: "[{\"name\": \"a\"}, {\"name\": \"b\", \"expiry_milestone\": \"12\"}]",
                want: &[("a", "", 1), ("b", "12", 1)],
                warnings: 0,
            },
            Case {
                name: "reformatting keeps values",
                input: "[{\n\"expiry_milestone\":\n7,\n\"name\":\n\"a\"}]",
                want: &[("a", "7", 4)],
                warnings: 0,
            },
            Case {
                name: "duplicates warn and dedupe",
                input: "[{\"name\": \"a\", \"expiry_milestone\": 1},\n{\"name\": \"a\", \"expiry_milestone\": 1}]",
                want: &[("a", "1", 1)],
                warnings: 1,
            },
            Case {
                name: "broken entry costs only itself",
                input: "[{\"name\": \"a\", \"expiry_milestone\": 1},\n{\"name\" \"b\"},\n{\"owners\": []},\n{\"name\": \"c\", \"expiry_milestone\": 3}]",
                want: &[("a", "1", 1), ("c", "3", 4)],
                warnings: 2,
            },
            Case {
                name: "not an array",
                input: "{\"name\": \"a\"}",
                want: &[],
                warnings: 1,
            },
        ];
        check(&cases, parse_metadata_with, "milestone");
    }

    #[test]
    fn never_expire_list() {
        let cases = [
            Case {
                name: "strings with comments",
                input: "// header [ \"no\" ]\n[\n  \"a\",\n  // \"b\",\n  \"c\"\n]\n",
                want: &[("a", "true", 3), ("c", "true", 5)],
                warnings: 0,
            },
            Case {
                name: "empty array",
                input: "[]",
                want: &[],
                warnings: 0,
            },
            Case {
                name: "non-string entry",
                input: "[\"a\", 3, {\"x\": 1}]",
                want: &[("a", "true", 1)],
                warnings: 1,
            },
        ];
        check(&cases, parse_list_with, "never-expire");
    }
}
