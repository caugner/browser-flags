//! Line-based reader for `StaticPrefList.yaml`. The file is not valid YAML before
//! preprocessing (`@X@` substitutions, directives inside entries), so this follows the shape
//! documented in the file header instead of using a YAML library.

use std::collections::BTreeMap;

use super::preprocessor::{Define, Dialect, PpLine, Scan, join_when, scan_with_closes};
use super::value::{Comment, decode_escapes, normalize_expr, quote_string, string_end};
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

enum Val {
    /// Quoted or block scalar: the decoded text.
    Quoted(String),
    /// Plain scalar: normalized source text.
    Plain(String),
}

impl Val {
    fn text(&self) -> &str {
        match self {
            Val::Quoted(s) | Val::Plain(s) => s,
        }
    }
}

struct Item {
    key: String,
    when: Option<String>,
    val: Val,
}

struct Entry {
    name: String,
    line: usize,
    doc: Option<String>,
    items: Vec<Item>,
}

fn key_of(t: &str) -> Option<(&str, &str)> {
    let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    if end == 0 || !t[end..].starts_with(':') {
        return None;
    }
    let rest = &t[end + 1..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((&t[..end], rest.trim()))
}

/// Decodes a single-quoted YAML scalar at the start of `s`; `None` if not closed.
fn single_quoted(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s[1..].chars().peekable();
    while let Some(c) = it.next() {
        if c == '\'' {
            if it.peek() == Some(&'\'') {
                it.next();
                out.push('\'');
            } else {
                return Some(out);
            }
        } else {
            out.push(c);
        }
    }
    None
}

fn double_quoted(s: &str) -> Option<String> {
    let end = string_end(s, 0)?;
    Some(decode_escapes(&s[1..end - 1]))
}

fn fold_block(lines: &[String], header: &str) -> String {
    let literal = header.starts_with('|');
    let mut out = String::new();
    if literal {
        out = lines.join("\n");
    } else {
        let mut newlines = 0;
        for l in lines {
            if l.is_empty() {
                newlines += 1;
                continue;
            }
            if !out.is_empty() {
                if newlines > 0 {
                    out.push_str(&"\n".repeat(newlines));
                } else {
                    out.push(' ');
                }
            }
            out.push_str(l);
            newlines = 0;
        }
    }
    if !header.contains('-') && !out.is_empty() {
        out.push('\n');
    }
    out
}

fn is_block_header(v: &str) -> bool {
    let mut it = v.chars();
    matches!(it.next(), Some('>' | '|')) && it.all(|c| matches!(c, '+' | '-' | '0'..='9'))
}

/// Parses the scalar after `key:`; may consume following lines (block and multi-line quoted).
fn scalar(
    v: &str,
    key_indent: usize,
    lines: &[PpLine<'_>],
    idx: &mut usize,
    warnings: &mut Vec<String>,
    line_no: usize,
) -> Val {
    if is_block_header(v) {
        let mut body: Vec<String> = Vec::new();
        let mut block_indent: Option<usize> = None;
        while let Some(l) = lines.get(*idx + 1) {
            if l.is_directive {
                *idx += 1;
                continue;
            }
            let t = l.text.trim();
            if t.is_empty() {
                body.push(String::new());
                *idx += 1;
                continue;
            }
            let indent = l.text.len() - l.text.trim_start().len();
            if indent <= key_indent {
                break;
            }
            block_indent.get_or_insert(indent);
            body.push(t.to_string());
            *idx += 1;
        }
        while body.last().is_some_and(String::is_empty) {
            body.pop();
        }
        return Val::Quoted(fold_block(&body, v));
    }
    if v.starts_with('\'') || v.starts_with('"') {
        let mut buf = v.to_string();
        loop {
            let decoded = if buf.starts_with('\'') {
                single_quoted(&buf)
            } else {
                double_quoted(&buf)
            };
            if let Some(d) = decoded {
                return Val::Quoted(d);
            }
            // Multi-line quoted scalar: fold the next non-directive line in.
            let mut next = None;
            while let Some(l) = lines.get(*idx + 1) {
                *idx += 1;
                if !l.is_directive {
                    next = Some(l.text.trim());
                    break;
                }
            }
            match next {
                Some(t) => {
                    buf.push(' ');
                    buf.push_str(t);
                }
                None => {
                    warn(
                        warnings,
                        format!("line {line_no}: unterminated quoted scalar"),
                    );
                    return Val::Quoted(buf[1..].to_string());
                }
            }
        }
    }
    Val::Plain(normalize_expr(v, Comment::Hash))
}

fn compatible(item_when: &Option<String>, when: &Option<String>) -> bool {
    match (item_when, when) {
        (None, _) => true,
        (Some(a), Some(b)) => a == b || b.starts_with(&format!("{a} && ")),
        (Some(_), None) => false,
    }
}

/// The item of `key` that applies to a value under `when`: exact condition, then an enclosing
/// one. `fallback` additionally accepts any item.
fn pick<'a>(
    items: &'a [Item],
    key: &str,
    when: &Option<String>,
    fallback: bool,
) -> Option<&'a Val> {
    let mut cands = items.iter().filter(|i| i.key == key);
    let best = cands
        .clone()
        .find(|i| i.when == *when)
        .or_else(|| cands.clone().rfind(|i| compatible(&i.when, when)));
    best.or(if fallback { cands.next() } else { None })
        .map(|i| &i.val)
}

fn finalize(
    e: Entry,
    prefs: &mut Collect,
    docs: &mut BTreeMap<String, String>,
    warnings: &mut Vec<String>,
) {
    let values: Vec<&Item> = e.items.iter().filter(|i| i.key == "value").collect();
    if values.is_empty() {
        warn(
            warnings,
            format!("line {}: `{}` has no value", e.line, e.name),
        );
        return;
    }
    let mut meta_keys: Vec<&str> = e
        .items
        .iter()
        .map(|i| i.key.as_str())
        .filter(|k| !matches!(*k, "type" | "value" | "mirror"))
        .collect();
    meta_keys.sort_unstable();
    meta_keys.dedup();
    if let Some(doc) = e.doc {
        docs.entry(e.name.clone()).or_insert(doc);
    }
    let variants = prefs.entry(e.name.clone()).or_default();
    for v in values {
        let ty = match pick(&e.items, "type", &v.when, true) {
            Some(t) => t.text().to_string(),
            None => {
                warn(
                    warnings,
                    format!("line {}: `{}` has no type", e.line, e.name),
                );
                String::new()
            }
        };
        let mirror = pick(&e.items, "mirror", &v.when, true).map(|m| m.text().to_string());
        let meta = meta_keys
            .iter()
            .filter_map(|k| {
                pick(&e.items, k, &v.when, false).map(|m| ((*k).to_string(), m.text().to_string()))
            })
            .collect();
        let is_string_type = ty.contains("String");
        let value = match &v.val {
            Val::Quoted(s) => quote_string(s),
            // Unquoted text in a string pref is a string; `@X@` substitutions stay raw.
            Val::Plain(s) if is_string_type && !(s.starts_with('@') && s.ends_with('@')) => {
                quote_string(s)
            }
            Val::Plain(s) => s.clone(),
        };
        let variant = Variant {
            when: v.when.clone(),
            value,
            ty,
            kind: None,
            locked: false,
            sticky: false,
            mirror,
            meta,
        };
        variants.push((variant, e.line as u32));
    }
}

fn is_name_line(l: &PpLine<'_>) -> bool {
    let t = l.text.trim_start();
    !l.is_directive
        && t.strip_prefix('-')
            .filter(|r| r.starts_with(char::is_whitespace))
            .and_then(|r| key_of(r.trim_start()))
            .is_some_and(|(k, _)| k == "name")
}

/// The `#` comment block directly above the entry starting at line index `at`: no blank line in
/// between, though directive lines may sit between the block and the entry (or inside it).
fn doc_above(lines: &[PpLine<'_>], at: usize) -> Option<String> {
    let mut block: Vec<&str> = Vec::new();
    for l in lines[..at].iter().rev() {
        if l.is_directive {
            continue;
        }
        let Some(c) = l.text.trim_start().strip_prefix('#') else {
            break;
        };
        let c = c.strip_prefix(' ').unwrap_or(c).trim_end();
        // A section banner (`#-----`, title, `#-----`) not followed by a blank line.
        if c.len() >= 10 && c.bytes().all(|b| matches!(b, b'-' | b'=')) {
            break;
        }
        block.push(c);
    }
    block.reverse();
    let start = block.iter().position(|l| !l.is_empty())?;
    let doc = block[start..].join("\n");
    Some(doc.trim_end().to_string())
}

fn is_blank_or_comment(l: &PpLine<'_>) -> bool {
    let t = l.text.trim();
    l.is_directive || t.is_empty() || t.starts_with('#')
}

/// For an `#if` opened on line `opened` that is still open at EOF: the line before which a
/// synthetic `#endif` closes it, if it was opened inside an entry. A frame opened inside an
/// entry (a key line follows) always closes inside it, so a missing `#endif` must not leak into
/// later entries. The `#endif` goes before the comments and directives that precede the next
/// `- name:`, so that frames wrapping that entry stay intact.
fn implicit_close(lines: &[PpLine<'_>], opened: usize) -> Option<usize> {
    let first = lines
        .get(opened..)?
        .iter()
        .find(|l| !is_blank_or_comment(l))?;
    let t = first.text.trim_start();
    let is_key = first.text.len() > t.len() && !t.starts_with('-');
    if !is_key {
        return None;
    }
    let mut at = opened + lines[opened..].iter().position(is_name_line)?;
    while at > opened && is_blank_or_comment(&lines[at - 1]) {
        at -= 1;
    }
    Some(lines[at].no)
}

/// Scans with implicit closes for unterminated entry-level `#if`s; returns the warnings.
fn scan_repaired(text: &str) -> (Scan<'_>, Vec<String>) {
    let mut closes: BTreeMap<usize, usize> = BTreeMap::new();
    let mut notes = Vec::new();
    loop {
        let sc = scan_with_closes(text, Dialect::Mozilla, &closes);
        let mut fixed = false;
        for &opened in &sc.open {
            if let Some(at) = implicit_close(&sc.lines, opened) {
                *closes.entry(at).or_default() += 1;
                notes.push(format!(
                    "line {opened}: unterminated #if inside an entry, closed before line {at}"
                ));
                fixed = true;
            }
        }
        if !fixed || notes.len() > 64 {
            let mut warnings = sc.warnings.clone();
            warnings.extend(notes);
            return (sc, warnings);
        }
    }
}

/// A `value: @X@` whose `#define X` is scoped (later `#undef`ed, as around entries in 2019-2020)
/// becomes one item per define in scope, like `StaticPrefList.h` expansion. Build-wide
/// substitutions such as `@IS_NIGHTLY_BUILD@` are never undefined and stay raw.
fn substitutions(
    key: &str,
    val: &Val,
    no: usize,
    when: &Option<String>,
    defines: &[Define],
) -> Option<Vec<Item>> {
    let Val::Plain(text) = val else { return None };
    let name = text.strip_prefix('@')?.strip_suffix('@')?;
    if key != "value" {
        return None;
    }
    let hits: Vec<&Define> = defines
        .iter()
        .filter(|d| d.name == name && d.line < no && d.end.is_none_or(|e| no < e))
        .collect();
    if hits.is_empty() || hits.iter().any(|d| d.end.is_none()) {
        return None;
    }
    Some(
        hits.iter()
            .map(|d| {
                let parts: Vec<&str> = when
                    .iter()
                    .chain(d.when.iter())
                    .map(String::as_str)
                    .collect();
                Item {
                    key: key.to_string(),
                    when: join_when(&parts),
                    val: Val::Plain(normalize_expr(&d.value, Comment::Hash)),
                }
            })
            .collect(),
    )
}

pub fn parse_with(text: &str, want_lines: bool) -> ParseOutput {
    let (sc, mut warnings) = scan_repaired(text);
    let lines = &sc.lines;
    let mut collected = Collect::new();
    let mut docs: BTreeMap<String, String> = BTreeMap::new();
    let mut entry: Option<Entry> = None;
    let mut idx = 0;
    while idx < lines.len() {
        let l = &lines[idx];
        let (no, when) = (l.no, l.when.as_deref().map(str::to_string));
        let t = l.text.trim_start();
        if l.is_directive || t.is_empty() || t.starts_with('#') {
            idx += 1;
            continue;
        }
        let indent = l.text.len() - t.len();
        if let Some(rest) = t
            .strip_prefix('-')
            .filter(|r| r.starts_with(char::is_whitespace))
        {
            if let Some((_, v)) = key_of(rest.trim_start()).filter(|(k, _)| *k == "name") {
                if let Some(done) = entry.take() {
                    finalize(done, &mut collected, &mut docs, &mut warnings);
                }
                let doc = doc_above(lines, idx);
                let val = scalar(v, indent, lines, &mut idx, &mut warnings, no);
                let name = val.text().to_string();
                if name.is_empty() {
                    warn(&mut warnings, format!("line {no}: empty pref name"));
                } else {
                    entry = Some(Entry {
                        name,
                        line: no,
                        doc,
                        items: Vec::new(),
                    });
                }
            } else {
                warn(
                    &mut warnings,
                    format!("line {no}: list item without `name:`"),
                );
            }
        } else if let (Some(e), true, Some((key, v))) = (entry.as_mut(), indent > 0, key_of(t)) {
            let val = scalar(v, indent, lines, &mut idx, &mut warnings, no);
            match substitutions(key, &val, no, &when, &sc.defines) {
                Some(items) => e.items.extend(items),
                None => e.items.push(Item {
                    key: key.to_string(),
                    when,
                    val,
                }),
            }
        } else {
            warn(
                &mut warnings,
                format!("line {no}: unexpected line outside an entry"),
            );
        }
        idx += 1;
    }
    if let Some(done) = entry.take() {
        finalize(done, &mut collected, &mut docs, &mut warnings);
    }
    let (prefs, lines) = finish(collected, want_lines);
    ParseOutput {
        prefs,
        docs,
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

    /// `(name, when, value, type, mirror, meta)`.
    type Want = (
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        Option<&'static str>,
        &'static [(&'static str, &'static str)],
    );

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
                name: "simple entry",
                input: "# comment\n- name: a.b\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a.b", None, "true", "bool", Some("always"), &[])],
                warnings: 0,
            },
            Case {
                name: "irregular indent and indented directives",
                input: "#ifdef X\n-   name: a.b\n    type:   int32_t\n    value: 5 * 1024  # five\n    mirror: never\n    rust: true\n    include: <cmath>\n#endif\n",
                want: &[(
                    "a.b",
                    Some("defined(X)"),
                    "5 * 1024",
                    "int32_t",
                    Some("never"),
                    &[("include", "<cmath>"), ("rust", "true")],
                )],
                warnings: 0,
            },
            Case {
                name: "inner if around value (dom.webgpu.enabled)",
                input: "- name: dom.webgpu.enabled\n  type: RelaxedAtomicBool\n#if defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)\n  value: true\n#else\n  value: @IS_NIGHTLY_BUILD@\n#endif\n  mirror: always\n",
                want: &[
                    (
                        "dom.webgpu.enabled",
                        Some("!(defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64))"),
                        "@IS_NIGHTLY_BUILD@",
                        "RelaxedAtomicBool",
                        Some("always"),
                        &[],
                    ),
                    (
                        "dom.webgpu.enabled",
                        Some("defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)"),
                        "true",
                        "RelaxedAtomicBool",
                        Some("always"),
                        &[],
                    ),
                ],
                warnings: 0,
            },
            Case {
                name: "block scalar >-",
                input: "- name: fonts\n  type: String\n  value: >-\n    Material Icons,\n    Material Icons Extended,\n    Round\n  mirror: never\n",
                want: &[(
                    "fonts",
                    None,
                    "\"Material Icons, Material Icons Extended, Round\"",
                    "String",
                    Some("never"),
                    &[],
                )],
                warnings: 0,
            },
            Case {
                name: "single-quoted json string",
                input: "- name: j\n  type: String\n  value: '{\"a\": \"it''s\"}'\n  mirror: never\n",
                want: &[(
                    "j",
                    None,
                    "\"{\\\"a\\\": \\\"it's\\\"}\"",
                    "String",
                    Some("never"),
                    &[],
                )],
                warnings: 0,
            },
            Case {
                name: "double-quoted and empty strings",
                input: "- name: s1\n  type: String\n  value: \"a\\tb\"\n  mirror: never\n- name: s2\n  type: String\n  value: ''\n  mirror: never\n",
                want: &[
                    ("s1", None, "\"a\\tb\"", "String", Some("never"), &[]),
                    ("s2", None, "\"\"", "String", Some("never"), &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "plain string pref value is quoted, substitution is not",
                input: "- name: p1\n  type: String\n  value: hello world\n  mirror: never\n- name: p2\n  type: DataMutexString\n  value: @FOO@\n  mirror: never\n",
                want: &[
                    ("p1", None, "\"hello world\"", "String", Some("never"), &[]),
                    ("p2", None, "@FOO@", "DataMutexString", Some("never"), &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "float, cast and negative values",
                input: "- name: f\n  type: float\n  value: 0.5f\n  mirror: always\n- name: c\n  type: int32_t\n  value: (int32_t)0x7FFFFFFF\n  mirror: always\n- name: n\n  type: int32_t\n  value: -1\n  mirror: always\n",
                want: &[
                    (
                        "c",
                        None,
                        "(int32_t)0x7FFFFFFF",
                        "int32_t",
                        Some("always"),
                        &[],
                    ),
                    ("f", None, "0.5f", "float", Some("always"), &[]),
                    ("n", None, "-1", "int32_t", Some("always"), &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "substitution value and spidermonkey meta",
                input: "- name: javascript.options.x\n  type: bool\n  value: @IS_NIGHTLY_BUILD@\n  mirror: always\n  set_spidermonkey_pref: startup\n  fuzzing_safe: false\n",
                want: &[(
                    "javascript.options.x",
                    None,
                    "@IS_NIGHTLY_BUILD@",
                    "bool",
                    Some("always"),
                    &[
                        ("fuzzing_safe", "false"),
                        ("set_spidermonkey_pref", "startup"),
                    ],
                )],
                warnings: 0,
            },
            Case {
                name: "same name in both branches of an if",
                input: "#ifdef A\n- name: x\n  type: bool\n  value: true\n  mirror: always\n#else\n- name: x\n  type: bool\n  value: false\n  mirror: always\n#endif\n",
                want: &[
                    (
                        "x",
                        Some("!defined(A)"),
                        "false",
                        "bool",
                        Some("always"),
                        &[],
                    ),
                    ("x", Some("defined(A)"), "true", "bool", Some("always"), &[]),
                ],
                warnings: 0,
            },
            Case {
                name: "scoped #define substitution expands like the .h parser (apz.keyboard.enabled)",
                input: "#if !defined(MOZ_WIDGET_ANDROID)\n#define PREF_VALUE true\n#else\n#define PREF_VALUE false\n#endif\n- name: apz.keyboard.enabled\n  type: bool\n  value: @PREF_VALUE@\n  mirror: once\n#undef PREF_VALUE\n",
                want: &[
                    (
                        "apz.keyboard.enabled",
                        Some("!defined(MOZ_WIDGET_ANDROID)"),
                        "true",
                        "bool",
                        Some("once"),
                        &[],
                    ),
                    (
                        "apz.keyboard.enabled",
                        Some("defined(MOZ_WIDGET_ANDROID)"),
                        "false",
                        "bool",
                        Some("once"),
                        &[],
                    ),
                ],
                warnings: 0,
            },
            Case {
                name: "build-wide #define substitution stays raw",
                input: "#ifdef NIGHTLY_BUILD\n#define IS_NIGHTLY_BUILD true\n#else\n#define IS_NIGHTLY_BUILD false\n#endif\n- name: a\n  type: bool\n  value: @IS_NIGHTLY_BUILD@\n  mirror: always\n",
                want: &[("a", None, "@IS_NIGHTLY_BUILD@", "bool", Some("always"), &[])],
                warnings: 0,
            },
            Case {
                name: "entry without value, stray lines",
                input: "- name: novalue\n  type: bool\nstray: line\n- notname: x\n- name: ok\n  type: bool\n  value: false\n  mirror: once\n",
                want: &[("ok", None, "false", "bool", Some("once"), &[])],
                warnings: 3,
            },
            Case {
                name: "header comments that look like entries are ignored",
                input: "#   - name: <pref-name>   # mandatory\n#     value: <default-value>\n# #define X 3 # three\n",
                want: &[],
                warnings: 0,
            },
            Case {
                name: "CRLF line endings",
                input: "- name: a\r\n  type: bool\r\n  value: true\r\n  mirror: always\r\n",
                want: &[("a", None, "true", "bool", Some("always"), &[])],
                warnings: 0,
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let mut got = Vec::new();
            for (n, vs) in &out.prefs {
                for v in vs {
                    got.push((
                        n.clone(),
                        v.when.clone(),
                        v.value.clone(),
                        v.ty.clone(),
                        v.mirror.clone(),
                        v.meta.clone(),
                    ));
                }
            }
            let want: Vec<_> = c
                .want
                .iter()
                .map(|w| {
                    (
                        w.0.to_string(),
                        w.1.map(str::to_string),
                        w.2.to_string(),
                        w.3.to_string(),
                        w.4.map(str::to_string),
                        w.5.iter()
                            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                            .collect::<BTreeMap<_, _>>(),
                    )
                })
                .collect();
            assert_eq!(got, want, "{}: {:?}", c.name, out.warnings);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
        }
    }

    #[test]
    fn unterminated_if_inside_entry() {
        struct Case {
            name: &'static str,
            input: &'static str,
            /// `(name, when, value)`.
            want: &'static [(&'static str, Option<&'static str>, &'static str)],
            warnings: usize,
        }
        let cases = [
            Case {
                name: "796c6a9abf1d: fission.autostart lacks #endif, next entry has its own",
                input: "- name: fission.autostart\n  type: bool\n#if defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER)\n  value: false\n#else\n  value: true\n  mirror: never\n\n# Disable storing the session history in the parent process, and accessing it\n# over IPC from the child processes.\n- name: fission.disableSessionHistoryInParent\n  type: bool\n#if defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER)\n  value: true\n#else\n  value: false\n#endif\n  mirror: never\n\n- name: fission.x\n  type: bool\n  value: true\n  mirror: never\n",
                want: &[
                    (
                        "fission.autostart",
                        Some(
                            "!(defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER))",
                        ),
                        "true",
                    ),
                    (
                        "fission.autostart",
                        Some("defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER)"),
                        "false",
                    ),
                    (
                        "fission.disableSessionHistoryInParent",
                        Some(
                            "!(defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER))",
                        ),
                        "false",
                    ),
                    (
                        "fission.disableSessionHistoryInParent",
                        Some("defined(MOZ_WIDGET_ANDROID) && !defined(IS_EARLY_BETA_OR_EARLIER)"),
                        "true",
                    ),
                    ("fission.x", None, "true"),
                ],
                warnings: 1,
            },
            Case {
                name: "596837d4db94: no #endif, a wrapping #ifdef follows",
                input: "- name: browser.cache.disk.metadata_memory_limit\n  type: RelaxedAtomicUint32\n#ifdef NIGHTLY_BUILD\n  value: 1024   # 1 MB\n#else\n  value: 250    # 0.25 MB\n  mirror: always\n\n# Does the user want smart-sizing?\n#ifdef ANDROID\n- name: smart\n  type: bool\n  value: true\n  mirror: always\n#endif\n\n- name: after\n  type: bool\n  value: false\n  mirror: always\n",
                want: &[
                    ("after", None, "false"),
                    (
                        "browser.cache.disk.metadata_memory_limit",
                        Some("!defined(NIGHTLY_BUILD)"),
                        "250",
                    ),
                    (
                        "browser.cache.disk.metadata_memory_limit",
                        Some("defined(NIGHTLY_BUILD)"),
                        "1024",
                    ),
                    ("smart", Some("defined(ANDROID)"), "true"),
                ],
                warnings: 1,
            },
            Case {
                name: "8404b8b49b0f: closed inside the entry",
                input: "- name: fission.autostart\n  type: bool\n#if defined(A)\n  value: false\n#else\n  value: true\n#endif\n  mirror: never\n\n- name: next\n  type: bool\n  value: true\n  mirror: never\n",
                want: &[
                    ("fission.autostart", Some("!defined(A)"), "true"),
                    ("fission.autostart", Some("defined(A)"), "false"),
                    ("next", None, "true"),
                ],
                warnings: 0,
            },
            Case {
                name: "frame outside entries wraps many entries",
                input: "#ifdef X\n- name: a\n  type: bool\n  value: true\n  mirror: always\n\n- name: b\n  type: bool\n  value: true\n  mirror: always\n#endif\n- name: c\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[
                    ("a", Some("defined(X)"), "true"),
                    ("b", Some("defined(X)"), "true"),
                    ("c", None, "true"),
                ],
                warnings: 0,
            },
            Case {
                name: "frame outside entries unclosed at EOF keeps wrapping later entries",
                input: "- name: a\n  type: bool\n  value: true\n  mirror: always\n# comment\n#ifdef X\n- name: b\n  type: bool\n  value: true\n  mirror: always\n- name: c\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[
                    ("a", None, "true"),
                    ("b", Some("defined(X)"), "true"),
                    ("c", Some("defined(X)"), "true"),
                ],
                warnings: 1,
            },
            Case {
                name: "unterminated in the last entry has nothing to leak into",
                input: "- name: a\n  type: bool\n#ifdef X\n  value: true\n  mirror: always\n",
                want: &[("a", Some("defined(X)"), "true")],
                warnings: 1,
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<(String, Option<String>, String)> = out
                .prefs
                .iter()
                .flat_map(|(n, vs)| {
                    vs.iter()
                        .map(move |v| (n.clone(), v.when.clone(), v.value.clone()))
                })
                .collect();
            let want: Vec<(String, Option<String>, String)> = c
                .want
                .iter()
                .map(|(n, w, v)| ((*n).to_string(), w.map(str::to_string), (*v).to_string()))
                .collect();
            assert_eq!(got, want, "{}: {:?}", c.name, out.warnings);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
        }
    }

    #[test]
    fn definition_lines() {
        struct LineCase {
            name: &'static str,
            input: &'static str,
            want: &'static [(&'static str, &'static [u32])],
        }
        let cases = [
            LineCase {
                name: "name line of each entry",
                input: "# c\n- name: a\n  type: bool\n  value: true\n  mirror: always\n\n- name: b\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", &[2]), ("b", &[7])],
            },
            LineCase {
                name: "#if value in an entry shares the entry line",
                input: "- name: a\n  type: bool\n#if defined(X)\n  value: true\n#else\n  value: false\n#endif\n  mirror: always\n",
                want: &[("a", &[1, 1])],
            },
            LineCase {
                name: "same name in #if/#else entries",
                input: "#ifdef A\n- name: x\n  type: bool\n  value: true\n  mirror: always\n#else\n- name: x\n  type: bool\n  value: false\n  mirror: always\n#endif\n",
                want: &[("x", &[7, 2])],
            },
            LineCase {
                name: "folded scalar before the next entry",
                input: "- name: a\n  type: String\n  value: >-\n    one\n    two\n  mirror: always\n\n- name: b\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", &[1]), ("b", &[8])],
            },
            LineCase {
                name: "substitution items share the entry line",
                input: "#if !defined(X)\n#define V true\n#else\n#define V false\n#endif\n- name: a\n  type: bool\n  value: @V@\n  mirror: once\n#undef V\n",
                want: &[("a", &[6, 6])],
            },
            LineCase {
                name: "implicit close keeps later entry lines",
                input: "- name: a\n  type: bool\n#if defined(A)\n  value: false\n#else\n  value: true\n  mirror: never\n\n- name: next\n  type: bool\n  value: true\n  mirror: never\n",
                want: &[("a", &[1, 1]), ("next", &[9])],
            },
            LineCase {
                name: "multi-line quoted name",
                input: "- name: \"a.b\n    c\"\n  type: bool\n  value: true\n  mirror: always\n\n- name: z\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a.b c", &[1]), ("z", &[7])],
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

    #[test]
    fn docs() {
        struct DocCase {
            name: &'static str,
            input: &'static str,
            /// `(flag, comment)`.
            want: &'static [(&'static str, &'static str)],
        }
        let cases = [
            DocCase {
                name: "comment directly above",
                input: "# Enables a.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "Enables a.")],
            },
            DocCase {
                name: "blank line separates the comment from the entry",
                input: "# Not about a.\n\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[],
            },
            DocCase {
                name: "section header is separated by a blank line",
                input: "#------\n# Prefs starting with \"dom.\"\n#------\n\n# About a.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "About a.")],
            },
            DocCase {
                name: "section banner directly above the comment is cut off",
                input: "#--------------\n# Prefs starting with \"a.\"\n#--------------\n# About a.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "About a.")],
            },
            DocCase {
                name: "multi-line keeps blank comment lines and relative indentation",
                input: "# W3C touch events\n#\n# 0 - disabled\n#   nested\n#\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "W3C touch events\n\n0 - disabled\n  nested")],
            },
            DocCase {
                name: "leading blank comment lines and trailing spaces are trimmed",
                input: "#\n#  \n# one  \n#two\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "one\ntwo")],
            },
            DocCase {
                name: "comment above an entry-level directive still attaches",
                input: "# About a.\n#if defined(XP_WIN)\n- name: a\n  type: bool\n  value: true\n  mirror: always\n#endif\n",
                want: &[("a", "About a.")],
            },
            DocCase {
                name: "directive between comment and entry is not part of the text",
                input: "# Before.\n#ifdef X\n# After.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n#endif\n",
                want: &[("a", "Before.\nAfter.")],
            },
            DocCase {
                name: "comment after a directive and a blank line does not attach",
                input: "# Stray.\n#ifdef X\n\n- name: a\n  type: bool\n  value: true\n  mirror: always\n#endif\n",
                want: &[],
            },
            DocCase {
                name: "indented comment inside an #if wrapper attaches",
                input: "#if defined(XP_WIN)\n # On Windows only.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n#endif\n",
                want: &[("a", "On Windows only.")],
            },
            DocCase {
                name: "comment inside an entry is ignored",
                input: "- name: a\n  # inner\n  type: bool\n  value: true # trailing\n  mirror: always\n",
                want: &[],
            },
            DocCase {
                name: "comment after the last key does not attach to the next entry across a blank line",
                input: "- name: a\n  type: bool\n  value: true\n  mirror: always\n  # trailing\n\n- name: b\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[],
            },
            DocCase {
                name: "license header does not attach to the first entry",
                input: "# This Source Code Form is subject to the terms of the Mozilla Public\n# file, You can obtain one at http://mozilla.org/MPL/2.0/. */\n\n- name: a\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[],
            },
            DocCase {
                name: "each entry gets its own comment",
                input: "# A.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n# B.\n- name: b\n  type: bool\n  value: true\n  mirror: always\n- name: c\n  type: bool\n  value: true\n  mirror: always\n",
                want: &[("a", "A."), ("b", "B.")],
            },
            DocCase {
                name: "first comment wins for a pref defined twice",
                input: "# One.\n#ifdef X\n- name: a\n  type: bool\n  value: true\n  mirror: always\n#else\n# Two.\n- name: a\n  type: bool\n  value: false\n  mirror: always\n#endif\n",
                want: &[("a", "One.")],
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<(&str, &str)> = out
                .docs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            assert_eq!(got, c.want, "{}: {:?}", c.name, out.warnings);
        }
    }

    #[test]
    fn comments_do_not_change_prefs() {
        let with = parse("# Doc.\n- name: a\n  type: bool\n  value: true\n  mirror: always\n");
        let without = parse("- name: a\n  type: bool\n  value: true\n  mirror: always\n");
        assert_eq!(with.prefs, without.prefs);
    }
}
