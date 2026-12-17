//! Blink runtime features: `runtime_enabled_features.json5` and its `.in` predecessor.
//!
//! Both formats give one flag per feature with `value` = its `status` (`""` when none) and
//! `type` = `"status"`. A per-platform status gives one variant per platform; every other key
//! is `meta` text, the same for both formats so that the 2017 conversion produces no events.

use std::collections::{BTreeMap, BTreeSet};

use super::json5::{self, LineIndex, Value};
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

fn variant(when: Option<String>, value: String, meta: &BTreeMap<String, String>) -> Variant {
    Variant {
        when,
        value,
        ty: "status".into(),
        kind: None,
        locked: false,
        sticky: false,
        mirror: None,
        meta: meta.clone(),
    }
}

/// Meta text of a json5 value: strings raw, booleans lowercase, numbers as written, lists
/// sorted and joined with `", "`, objects as compact JSON with sorted keys.
fn meta_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => n.clone(),
        Value::Null => "null".into(),
        Value::List(items) => {
            let mut parts: Vec<String> = items.iter().map(meta_text).collect();
            parts.sort();
            parts.join(", ")
        }
        Value::Obj(_) => {
            let mut out = String::new();
            json5::write_compact(v, &mut out);
            out
        }
    }
}

/// Text of a `//` comment line without the slashes and one optional space.
fn comment_text(line: &str) -> Option<&str> {
    let c = line.trim_start().strip_prefix("//")?;
    Some(c.strip_prefix(' ').unwrap_or(c).trim_end())
}

/// Joins comment lines (bottom-up when taken from above an entry) into a doc string.
fn join_doc(mut block: Vec<&str>, bottom_up: bool) -> Option<String> {
    if bottom_up {
        block.reverse();
    }
    let start = block.iter().position(|l| !l.is_empty())?;
    Some(block[start..].join("\n").trim_end().to_string())
}

/// The `//` block directly above 0-based `line`.
fn comments_above(text: &str, idx: &LineIndex, line: usize) -> Option<String> {
    let mut block = Vec::new();
    for l in (0..line).rev() {
        match comment_text(idx.text(text, l)) {
            Some(c) => block.push(c),
            None => break,
        }
    }
    join_doc(block, true)
}

/// The `(when, value)` pairs of a json5 `status`.
fn statuses(
    status: Option<&Value>,
    warnings: &mut Vec<String>,
    at: &str,
) -> Vec<(Option<String>, String)> {
    match status {
        None | Some(Value::Null) => vec![(None, String::new())],
        Some(Value::Str(s)) => vec![(None, s.clone())],
        Some(Value::Obj(members)) => {
            let mut by_key: BTreeMap<&str, String> = BTreeMap::new();
            for m in members {
                by_key.insert(&m.key, meta_text(&m.value));
            }
            let mut out = Vec::new();
            let mut has_default = false;
            for (k, v) in by_key {
                if k == "default" {
                    has_default = true;
                    out.push((None, v));
                } else {
                    out.push((Some(format!("platform={k}")), v));
                }
            }
            if !has_default {
                out.push((None, String::new()));
            }
            out
        }
        Some(other) => {
            warn(warnings, format!("{at}: unexpected `status` type"));
            vec![(None, meta_text(other))]
        }
    }
}

/// `runtime_enabled_features.json5` (and `RuntimeEnabledFeatures.json5`).
pub fn parse_json5_with(text: &str, lines: bool) -> ParseOutput {
    let mut warnings = Vec::new();
    let mut collected = Collect::new();
    let mut docs = BTreeMap::new();
    let idx = LineIndex::new(text);

    let (spans, errors) = json5::data_spans(text);
    for e in errors {
        let msg = format!("line {}: {}", idx.number(e.pos), e.msg);
        warn(&mut warnings, msg);
    }
    let mut seen = BTreeSet::new();
    for span in spans {
        let at = format!("line {}", idx.number(span.start));
        let obj = match json5::parse_value(&text[..span.end], span.start) {
            Ok((obj, _)) => obj,
            Err(e) => {
                let msg = format!("line {}: {}", idx.number(e.pos), e.msg);
                warn(&mut warnings, msg);
                continue;
            }
        };
        let Some(name_member) = obj.member("name") else {
            warn(&mut warnings, format!("{at}: entry without `name`"));
            continue;
        };
        let Value::Str(name) = &name_member.value else {
            warn(&mut warnings, format!("{at}: `name` is not a string"));
            continue;
        };
        if name.is_empty() {
            warn(&mut warnings, format!("{at}: empty `name`"));
            continue;
        }
        let line_no = idx.number(name_member.pos);
        let at = format!("line {line_no}");
        if !seen.insert(name.clone()) {
            warn(&mut warnings, format!("{at}: duplicate feature `{name}`"));
        }

        let mut meta = BTreeMap::new();
        if let Value::Obj(members) = &obj {
            for m in members {
                if m.key != "name" && m.key != "status" {
                    meta.insert(m.key.clone(), meta_text(&m.value));
                }
            }
        }
        let status = obj.member("status").map(|m| &m.value);
        let list = collected.entry(name.clone()).or_default();
        for (when, value) in statuses(status, &mut warnings, &at) {
            list.push((variant(when, value, &meta), line_no));
        }

        let line = idx.line(name_member.pos);
        let mut doc = comments_above(text, &idx, line);
        if doc.is_none() && line > 0 && idx.text(text, line - 1).trim() == "{" {
            doc = comments_above(text, &idx, line - 1);
        }
        if let Some(doc) = doc {
            docs.entry(name.clone()).or_insert(doc);
        }
    }

    let (prefs, line_map) = finish(collected, lines);
    ParseOutput {
        prefs,
        docs,
        lines: line_map,
        doc_refs: BTreeMap::new(),
        warnings,
    }
}

/// `true`/`True` and `false`/`False` become lowercase, as in json5 booleans.
fn in_value_text(v: &str) -> String {
    if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false") {
        v.to_ascii_lowercase()
    } else {
        v.to_string()
    }
}

/// `RuntimeEnabledFeatures.in` (2013-2017 line format): `Name key=value, key=value`.
///
/// `status` is the value, `default=true` (2013) means `stable` without a status, `condition`
/// becomes `when`, a bare key is `true`, a repeated key keeps its last value (as the build
/// script did), everything else is `meta`.
pub fn parse_in_with(text: &str, lines: bool) -> ParseOutput {
    let mut warnings = Vec::new();
    let mut collected = Collect::new();
    let mut docs = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut block: Vec<&str> = Vec::new();

    for (i, raw) in text.lines().enumerate() {
        let line_no = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let t = raw.trim();
        if t.is_empty() {
            block.clear();
            continue;
        }
        if let Some(c) = comment_text(t) {
            block.push(c);
            continue;
        }
        let doc = join_doc(std::mem::take(&mut block), false);
        let code = match t.find("//") {
            Some(p) if t[..p].ends_with(char::is_whitespace) => t[..p].trim_end(),
            _ => t,
        };
        let (name, rest) = code
            .split_once(char::is_whitespace)
            .map_or((code, ""), |(n, r)| (n, r.trim()));
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            warn(&mut warnings, format!("line {line_no}: unexpected line"));
            continue;
        }
        if !seen.insert(name.to_string()) {
            let msg = format!("line {line_no}: duplicate feature `{name}`");
            warn(&mut warnings, msg);
        }

        let mut params: BTreeMap<&str, String> = BTreeMap::new();
        for item in rest.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            match item.split_once('=') {
                Some((k, v)) => params.insert(k.trim(), in_value_text(v.trim())),
                None => params.insert(item, "true".into()),
            };
        }
        let status = params.remove("status");
        let default = params.remove("default");
        let when = params.remove("condition");
        let value = status.unwrap_or_else(|| match default {
            Some(d) if d == "true" => "stable".into(),
            _ => String::new(),
        });
        let meta = params
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        collected
            .entry(name.to_string())
            .or_default()
            .push((variant(when, value, &meta), line_no));
        if let Some(doc) = doc {
            docs.entry(name.to_string()).or_insert(doc);
        }
    }

    let (prefs, line_map) = finish(collected, lines);
    ParseOutput {
        prefs,
        docs,
        lines: line_map,
        doc_refs: BTreeMap::new(),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Want {
        name: &'static str,
        when: Option<&'static str>,
        value: &'static str,
        meta: &'static [(&'static str, &'static str)],
    }

    fn w(
        name: &'static str,
        when: Option<&'static str>,
        value: &'static str,
        meta: &'static [(&'static str, &'static str)],
    ) -> Want {
        Want {
            name,
            when,
            value,
            meta,
        }
    }

    struct Case {
        name: &'static str,
        input: &'static str,
        want: Vec<Want>,
        warnings: usize,
    }

    type Got = Vec<(String, Option<String>, String, Vec<(String, String)>)>;

    /// `(name, when, value, meta)` per variant, in output order.
    fn flatten(out: &ParseOutput) -> Got {
        let mut got = Vec::new();
        for (name, vs) in &out.prefs {
            for v in vs {
                assert_eq!(v.ty, "status");
                assert!(v.kind.is_none() && v.mirror.is_none() && !v.locked && !v.sticky);
                let meta = v.meta.iter().map(|(k, v)| (k.clone(), v.clone()));
                got.push((
                    name.clone(),
                    v.when.clone(),
                    v.value.clone(),
                    meta.collect(),
                ));
            }
        }
        got
    }

    fn check(c: &Case, out: &ParseOutput) {
        let want: Got = c
            .want
            .iter()
            .map(|w| {
                let meta = w.meta.iter().map(|(k, v)| (k.to_string(), v.to_string()));
                (
                    w.name.to_string(),
                    w.when.map(String::from),
                    w.value.to_string(),
                    meta.collect(),
                )
            })
            .collect();
        assert_eq!(flatten(out), want, "{}: {:?}", c.name, out.warnings);
        assert_eq!(
            out.warnings.len(),
            c.warnings,
            "{}: {:?}",
            c.name,
            out.warnings
        );
    }

    fn wrap(entries: &str) -> String {
        format!("{{ parameters: {{ status: {{}} }}, data: [\n{entries}\n] }}")
    }

    #[test]
    fn json5_entries() {
        let cases = [
            Case {
                name: "plain status",
                input: "{ name: \"A\", status: \"stable\" },\n{ name: \"B\", status: \"experimental\" },\n{ name: \"C\", status: \"test\" },",
                want: vec![
                    w("A", None, "stable", &[]),
                    w("B", None, "experimental", &[]),
                    w("C", None, "test", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "missing status",
                input: "{ name: \"A\" }",
                want: vec![w("A", None, "", &[])],
                warnings: 0,
            },
            Case {
                name: "per-platform with default",
                input: "{ name: \"A\", status: {\"Android\": \"test\", \"Win\": \"experimental\", \"default\": \"stable\"} }",
                want: vec![
                    w("A", None, "stable", &[]),
                    w("A", Some("platform=Android"), "test", &[]),
                    w("A", Some("platform=Win"), "experimental", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "per-platform without default",
                input: "{ name: \"A\", status: {\"Android\": \"stable\"} }",
                want: vec![
                    w("A", None, "", &[]),
                    w("A", Some("platform=Android"), "stable", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "per-platform with empty default",
                input: "{ name: \"A\", status: {\"Android\": \"test\", \"default\": \"\"} }",
                want: vec![
                    w("A", None, "", &[]),
                    w("A", Some("platform=Android"), "test", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "meta text: string, bool, number, list, object",
                input: "{ name: \"A\", status: \"test\", base_feature: \"none\", public: true, flag: false, n: 12, f: 0.5, depends_on: [\"Z\", \"B\", \"M\"], implied_by: [\"X\"], origin_trial_os: [], cfg: {\"b\": \"x\", \"a\": [1, 2]} }",
                want: vec![w(
                    "A",
                    None,
                    "test",
                    &[
                        ("base_feature", "none"),
                        ("cfg", "{\"a\":[1,2],\"b\":\"x\"}"),
                        ("depends_on", "B, M, Z"),
                        ("f", "0.5"),
                        ("flag", "false"),
                        ("implied_by", "X"),
                        ("n", "12"),
                        ("origin_trial_os", ""),
                        ("public", "true"),
                    ],
                )],
                warnings: 0,
            },
            Case {
                name: "every platform variant carries the same meta",
                input: "{ name: \"A\", status: {\"Mac\": \"stable\"}, public: true }",
                want: vec![
                    w("A", None, "", &[("public", "true")]),
                    w("A", Some("platform=Mac"), "stable", &[("public", "true")]),
                ],
                warnings: 0,
            },
            Case {
                name: "trailing commas, unquoted keys, single quotes, comments",
                input: "{ // c\n name: 'A', /* x */ status: 'stable', depends_on: ['B',], },",
                want: vec![w("A", None, "stable", &[("depends_on", "B")])],
                warnings: 0,
            },
            Case {
                name: "broken entry in the middle costs one entry",
                input: "{ name: \"A\", status: \"stable\" },\n{ name: \"B\", status: stable },\n{ name: \"C\", status: \"test\" },",
                want: vec![w("A", None, "stable", &[]), w("C", None, "test", &[])],
                warnings: 1,
            },
            Case {
                name: "entry without name or with a bad name",
                input: "{ status: \"stable\" },\n{ name: 5 },\n{ name: \"\" },\n{ name: \"A\" },",
                want: vec![w("A", None, "", &[])],
                warnings: 3,
            },
            Case {
                name: "duplicate name keeps all variants and warns",
                input: "{ name: \"A\", status: \"stable\" },\n{ name: \"A\", status: \"test\" },\n{ name: \"A\", status: \"test\" },",
                want: vec![w("A", None, "stable", &[]), w("A", None, "test", &[])],
                warnings: 2,
            },
            Case {
                name: "status of an unexpected type",
                input: "{ name: \"A\", status: true },",
                want: vec![w("A", None, "true", &[])],
                warnings: 1,
            },
            Case {
                name: "feature named like a key",
                input: "{ name: \"data\", status: \"stable\" },",
                want: vec![w("data", None, "stable", &[])],
                warnings: 0,
            },
        ];
        for c in &cases {
            check(c, &parse_json5_with(&wrap(c.input), false));
        }
    }

    #[test]
    fn json5_file_problems() {
        struct Bad {
            name: &'static str,
            input: &'static str,
            names: &'static [&'static str],
            warnings: usize,
        }
        let cases = [
            Bad {
                name: "no data array",
                input: "{ parameters: {} }",
                names: &[],
                warnings: 1,
            },
            Bad {
                name: "truncated file",
                input: "{ data: [ { name: 'A' }, { name: 'B', sta",
                names: &["A"],
                warnings: 1,
            },
            Bad {
                name: "missing comma between entries still parses both",
                input: "{ data: [ { name: 'A' } { name: 'B' } ] }",
                names: &["A", "B"],
                warnings: 0,
            },
            Bad {
                name: "empty",
                input: "",
                names: &[],
                warnings: 1,
            },
        ];
        for c in cases {
            let out = parse_json5_with(c.input, true);
            let names: Vec<&str> = out.prefs.keys().map(String::as_str).collect();
            assert_eq!(names, c.names, "{}", c.name);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
        }
    }

    fn pairs(m: &BTreeMap<String, String>) -> Vec<(&str, &str)> {
        m.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    fn line_pairs(m: &BTreeMap<String, Vec<u32>>) -> Vec<(&str, Vec<u32>)> {
        m.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
    }

    #[test]
    fn json5_docs_and_lines() {
        let text = "{\n  // Header.\n\n  data: [\n    // About A.\n    // Second line.\n    {\n      name: \"A\",\n      status: {\"Mac\": \"test\", default: \"\"},\n    },\n    {\n      // About B.\n      name: \"B\",\n    },\n    // Not about C.\n\n    { name: \"C\" },\n    { name: \"D\" }, // trailing\n    {\n      // Orphan.\n      public: true,\n      name: \"E\",\n    },\n  ],\n}\n";
        let out = parse_json5_with(text, true);
        assert_eq!(
            pairs(&out.docs),
            [("A", "About A.\nSecond line."), ("B", "About B.")]
        );
        assert_eq!(
            line_pairs(&out.lines),
            [
                ("A", vec![8, 8]),
                ("B", vec![13]),
                ("C", vec![17]),
                ("D", vec![18]),
                ("E", vec![22]),
            ]
        );
        let plain = parse_json5_with(text, false);
        assert!(plain.lines.is_empty());
        assert_eq!(plain.prefs, out.prefs);
    }

    #[test]
    fn in_lines() {
        let cases = [
            Case {
                name: "status and settings",
                input: "Accelerated2dCanvas status=stable, settable_from_internals=True\nAudioWorklet status=experimental\nContextMenu status=test",
                want: vec![
                    w(
                        "Accelerated2dCanvas",
                        None,
                        "stable",
                        &[("settable_from_internals", "true")],
                    ),
                    w("AudioWorklet", None, "experimental", &[]),
                    w("ContextMenu", None, "test", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "no status",
                input: "CompositedSelectionUpdate\nOther   ",
                want: vec![
                    w("CompositedSelectionUpdate", None, "", &[]),
                    w("Other", None, "", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "2013 default=true and condition",
                input: "LocalStorage default=true\nWebkitNotifications\nAudioContext condition=WEB_AUDIO\nMediaStream condition=MEDIA_STREAM, default=true\nMedia custom",
                want: vec![
                    w("AudioContext", Some("WEB_AUDIO"), "", &[]),
                    w("LocalStorage", None, "stable", &[]),
                    w("Media", None, "", &[("custom", "true")]),
                    w("MediaStream", Some("MEDIA_STREAM"), "stable", &[]),
                    w("WebkitNotifications", None, "", &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "status wins over default",
                input: "A default=true, status=experimental\nB default=false",
                want: vec![w("A", None, "experimental", &[]), w("B", None, "", &[])],
                warnings: 0,
            },
            Case {
                name: "repeated key keeps the last value",
                input: "CSSPaintAPI status=experimental, depends_on=CSSTypedOM, depends_on=Worklet",
                want: vec![w(
                    "CSSPaintAPI",
                    None,
                    "experimental",
                    &[("depends_on", "Worklet")],
                )],
                warnings: 0,
            },
            Case {
                name: "other keys are meta, key order does not matter",
                input: "WebShare origin_trial_os=android, status=experimental, origin_trial_feature_name=WebShare\nX writeable=True, api_name=Frobulate",
                want: vec![
                    w(
                        "WebShare",
                        None,
                        "experimental",
                        &[
                            ("origin_trial_feature_name", "WebShare"),
                            ("origin_trial_os", "android"),
                        ],
                    ),
                    w(
                        "X",
                        None,
                        "",
                        &[("api_name", "Frobulate"), ("writeable", "true")],
                    ),
                ],
                warnings: 0,
            },
            Case {
                name: "comments, blank lines, CRLF and trailing comments",
                input: "// header\n\r\n// note\r\nA status=stable // why\r\n\nB\n",
                want: vec![w("A", None, "stable", &[]), w("B", None, "", &[])],
                warnings: 0,
            },
            Case {
                name: "garbage line and duplicates",
                input: "A status=stable\n=oops\nA status=test\nA status=test",
                want: vec![w("A", None, "stable", &[]), w("A", None, "test", &[])],
                warnings: 3,
            },
        ];
        for c in &cases {
            check(c, &parse_in_with(c.input, false));
        }
    }

    #[test]
    fn in_docs_and_lines() {
        let text =
            "// File header.\n\n// About A.\n// More.\nA status=stable\n\n// Detached.\n\nB\nC\n";
        let out = parse_in_with(text, true);
        assert_eq!(pairs(&out.docs), [("A", "About A.\nMore.")]);
        assert_eq!(
            line_pairs(&out.lines),
            [("A", vec![5]), ("B", vec![9]), ("C", vec![10])]
        );
    }

    #[test]
    fn conversion_shape_is_identical() {
        let old = "// c\nA status=stable, settable_from_internals=True\nB status=experimental, depends_on=X, depends_on=Y\nC\nD status=experimental, origin_trial_os=android, implied_by=Z\n";
        let new = "{ data: [\n{ name: 'A', settable_from_internals: true, status: 'stable' },\n{ name: 'B', depends_on: ['Y'], status: 'experimental' },\n{ name: 'C' },\n{ name: 'D', implied_by: ['Z'], origin_trial_os: ['android'], status: 'experimental' },\n] }";
        let a = parse_in_with(old, false);
        let b = parse_json5_with(new, false);
        assert!(a.warnings.is_empty() && b.warnings.is_empty());
        assert_eq!(a.prefs, b.prefs);
    }

    #[test]
    fn never_panics_on_garbage() {
        let mut inputs: Vec<String> = [
            "",
            "\0",
            "{",
            "{ data: [",
            "{ data: [ { name: ",
            "{ data: [ { name: 'a', status: { ",
            "{ data: [ { name: 'a', status: { 'x': ",
            "{ data: [ {} ] }",
            "{ data: [ { name: 'a', status: [1, ",
            "/* unterminated",
            "A status=",
            "A =, ,=",
            "=\n\n=",
            "\u{feff}\u{fffd}\r\r\n\n",
            "A \u{e9}=\u{e9}, \u{e9}",
        ]
        .map(String::from)
        .to_vec();
        inputs.push("(".repeat(100_000));
        inputs.push("{ data: [ ".to_string() + &"{ name: ".repeat(50_000));
        inputs.push((0u8..=255).map(char::from).collect::<String>().repeat(50));
        for input in &inputs {
            for want_lines in [true, false] {
                for out in [
                    parse_json5_with(input, want_lines),
                    parse_in_with(input, want_lines),
                ] {
                    assert_eq!(
                        out.lines.len(),
                        if want_lines { out.prefs.len() } else { 0 }
                    );
                }
            }
        }
    }
}
