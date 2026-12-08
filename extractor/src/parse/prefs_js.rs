//! Parser for `pref(...)` files (all.js, firefox.js and friends), following the grammar of
//! `modules/libpref/parser/src/lib.rs` with a few extensions for old files (`config`,
//! `localDefPref`, expression values).

use std::collections::BTreeMap;

use super::preprocessor::{Dialect, PpLine, code_text, scan_full};
use super::value::{Comment, classify, decode_escapes};
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

const FUNCTIONS: &[&str] = &[
    "pref",
    "sticky_pref",
    "user_pref",
    "lockPref",
    "localDefPref",
    "config",
    "defaultPref",
];

struct P<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    line: usize,
}

impl<'a> P<'a> {
    fn eof(&self) -> bool {
        self.i >= self.b.len()
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn adv(&mut self) {
        if self.peek() == Some(b'\n') {
            self.line += 1;
        }
        self.i += 1;
    }

    fn skip_eol(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'\n' {
                break;
            }
            self.i += 1;
        }
    }

    fn skip_block_comment(&mut self, warnings: &mut Vec<String>) {
        let start = self.line;
        self.i += 2;
        while !self.eof() {
            if self.b[self.i] == b'*' && self.b.get(self.i + 1) == Some(&b'/') {
                self.i += 2;
                return;
            }
            self.adv();
        }
        warn(warnings, format!("line {start}: unterminated comment"));
    }

    fn skip_trivia(&mut self, warnings: &mut Vec<String>) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' => self.adv(),
                b'#' => self.skip_eol(),
                b'/' if self.b.get(self.i + 1) == Some(&b'/') => self.skip_eol(),
                b'/' if self.b.get(self.i + 1) == Some(&b'*') => self.skip_block_comment(warnings),
                _ => break,
            }
        }
    }

    /// Skips a string literal starting at an opening quote; returns the body.
    fn string(&mut self) -> Option<&'a str> {
        let q = self.peek()?;
        self.adv();
        let start = self.i;
        while let Some(c) = self.peek() {
            if c == b'\\' {
                self.adv();
                if !self.eof() {
                    self.adv();
                }
            } else if c == q {
                let body = &self.s[start..self.i];
                self.adv();
                return Some(body);
            } else {
                self.adv();
            }
        }
        None
    }

    fn ident(&mut self) -> Option<&'a str> {
        let start = self.i;
        if !self
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.i += 1;
        }
        Some(&self.s[start..self.i])
    }

    /// Error recovery: skips to just after the next `;`.
    fn skip_to_semicolon(&mut self, warnings: &mut Vec<String>) {
        while let Some(c) = self.peek() {
            match c {
                b';' => {
                    self.adv();
                    return;
                }
                b'"' | b'\'' => {
                    if self.string().is_none() {
                        return;
                    }
                }
                b'#' => self.skip_eol(),
                b'/' if self.b.get(self.i + 1) == Some(&b'/') => self.skip_eol(),
                b'/' if self.b.get(self.i + 1) == Some(&b'*') => self.skip_block_comment(warnings),
                _ => self.adv(),
            }
        }
    }

    /// Raw value text up to a depth-0 `,` or `)`, with comments replaced by a space.
    fn value(&mut self, warnings: &mut Vec<String>) -> Option<String> {
        let start = self.i;
        let mut seg = self.i;
        let mut out = String::new();
        let mut depth = 0i32;
        while let Some(c) = self.peek() {
            match c {
                b'"' | b'\'' => {
                    self.string()?;
                    continue;
                }
                b'/' if matches!(self.b.get(self.i + 1), Some(b'/' | b'*')) => {
                    out.push_str(&self.s[seg..self.i]);
                    out.push(' ');
                    if self.b[self.i + 1] == b'/' {
                        self.skip_eol();
                    } else {
                        self.skip_block_comment(warnings);
                    }
                    seg = self.i;
                    continue;
                }
                b'#' if self.i == start || self.b[self.i - 1].is_ascii_whitespace() => {
                    out.push_str(&self.s[seg..self.i]);
                    out.push(' ');
                    self.skip_eol();
                    seg = self.i;
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' if depth == 0 => break,
                b',' if depth == 0 => break,
                // A missing `)` must not swallow the following prefs.
                b';' if depth == 0 => return None,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
            self.adv();
        }
        if self.eof() {
            return None;
        }
        out.push_str(&self.s[seg..self.i]);
        Some(out)
    }
}

fn when_of(lines: &[PpLine<'_>], line: usize) -> Option<String> {
    lines
        .get(line.wrapping_sub(1))
        .and_then(|l| l.when.as_deref())
        .map(str::to_string)
}

pub fn parse_with(text: &str, want_lines: bool) -> ParseOutput {
    // `\0` is EOF in prefs files.
    let text = text.split('\0').next().unwrap_or("");
    let sc = scan_full(text, Dialect::Mozilla);
    let mut warnings = sc.warnings;
    let code = code_text(&sc.lines, Dialect::Mozilla);
    let mut p = P {
        s: &code,
        b: code.as_bytes(),
        i: 0,
        line: 1,
    };
    let mut collected = Collect::new();

    loop {
        p.skip_trivia(&mut warnings);
        if p.eof() {
            break;
        }
        if p.peek() == Some(b';') {
            p.adv();
            continue;
        }
        let line = p.line;
        let Some(func) = p.ident() else {
            warn(
                &mut warnings,
                format!("line {line}: unexpected character, skipping to next `;`"),
            );
            p.skip_to_semicolon(&mut warnings);
            continue;
        };
        let Some(&kind) = FUNCTIONS.iter().find(|f| **f == func) else {
            warn(
                &mut warnings,
                format!("line {line}: unknown statement `{func}`, skipping to next `;`"),
            );
            p.skip_to_semicolon(&mut warnings);
            continue;
        };
        match parse_call(&mut p, kind, &mut warnings) {
            Ok((name, mut variant)) => {
                variant.when = when_of(&sc.lines, line);
                collected
                    .entry(name)
                    .or_default()
                    .push((variant, line as u32));
            }
            Err(msg) => {
                warn(&mut warnings, format!("line {line}: {msg}"));
                p.skip_to_semicolon(&mut warnings);
            }
        }
    }
    let (prefs, lines) = finish(collected, want_lines);
    ParseOutput {
        prefs,
        lines,
        warnings,
        ..Default::default()
    }
}

fn parse_call(
    p: &mut P<'_>,
    kind: &str,
    warnings: &mut Vec<String>,
) -> Result<(String, Variant), String> {
    p.skip_trivia(warnings);
    if p.peek() != Some(b'(') {
        return Err(format!("expected `(` after `{kind}`"));
    }
    p.adv();
    p.skip_trivia(warnings);
    if !matches!(p.peek(), Some(b'"' | b'\'')) {
        return Err("pref name is not a string literal".to_string());
    }
    let name = p
        .string()
        .map(decode_escapes)
        .ok_or("unterminated pref name")?;
    p.skip_trivia(warnings);
    if p.peek() != Some(b',') {
        return Err(format!("expected `,` after pref name `{name}`"));
    }
    p.adv();
    let raw = p
        .value(warnings)
        .ok_or_else(|| format!("unterminated value of `{name}`"))?;
    let (value, lit) = classify(&raw, Comment::Slashes);
    if value.is_empty() {
        return Err(format!("empty value of `{name}`"));
    }
    let mut sticky = kind == "sticky_pref";
    let mut locked = kind == "lockPref";
    while p.peek() == Some(b',') {
        p.adv();
        p.skip_trivia(warnings);
        match p.ident() {
            Some("sticky") => sticky = true,
            Some("locked") => locked = true,
            other => {
                return Err(format!(
                    "unknown attribute {other:?} on `{name}` (expected sticky or locked)"
                ));
            }
        }
        p.skip_trivia(warnings);
        if !matches!(p.peek(), Some(b',' | b')')) {
            return Err(format!("expected `,` or `)` in attributes of `{name}`"));
        }
    }
    p.adv(); // `)`
    p.skip_trivia(warnings);
    if p.peek() == Some(b';') {
        p.adv();
    }
    Ok((
        name,
        Variant {
            when: None,
            value,
            ty: lit.js_type().to_string(),
            kind: Some(kind.to_string()),
            locked,
            sticky,
            mirror: None,
            meta: BTreeMap::new(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ParseOutput {
        parse_with(text, true)
    }

    /// `(name, when, value, type, kind, locked, sticky)`.
    type Want = (
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        &'static str,
        bool,
        bool,
    );

    struct Case {
        name: &'static str,
        input: &'static str,
        want: &'static [Want],
        warnings: usize,
    }

    type Row = (String, Option<String>, String, String, String, bool, bool);

    fn flatten(out: &ParseOutput) -> Vec<Row> {
        out.prefs
            .iter()
            .flat_map(|(n, vs)| {
                vs.iter().map(move |v| {
                    (
                        n.clone(),
                        v.when.clone(),
                        v.value.clone(),
                        v.ty.clone(),
                        v.kind.clone().unwrap_or_default(),
                        v.locked,
                        v.sticky,
                    )
                })
            })
            .collect()
    }

    #[test]
    fn cases() {
        let cases = [
            Case {
                name: "basic types",
                input: "pref(\"a.b\", true);\npref(\"a.i\", -5);\npref(\"a.s\", \"x\");\npref('a.q', 'it\\'s');\n",
                want: &[
                    ("a.b", None, "true", "bool", "pref", false, false),
                    ("a.i", None, "-5", "int", "pref", false, false),
                    ("a.q", None, "\"it's\"", "string", "pref", false, false),
                    ("a.s", None, "\"x\"", "string", "pref", false, false),
                ],
                warnings: 0,
            },
            Case {
                name: "nested if/elif/else",
                input: "#ifdef A\npref(\"x\", 1);\n#elif defined(B) || defined(C)\npref(\"x\", 2);\n#else\n#ifndef D\npref(\"x\", 3);\n#endif\n#endif\n",
                want: &[
                    (
                        "x",
                        Some("!defined(A) && !(defined(B) || defined(C)) && !defined(D)"),
                        "3",
                        "int",
                        "pref",
                        false,
                        false,
                    ),
                    (
                        "x",
                        Some("!defined(A) && (defined(B) || defined(C))"),
                        "2",
                        "int",
                        "pref",
                        false,
                        false,
                    ),
                    ("x", Some("defined(A)"), "1", "int", "pref", false, false),
                ],
                warnings: 0,
            },
            Case {
                name: "indented directives",
                input: "  #if defined(XP_WIN)\n  pref(\"w\", true);\n  #endif\n",
                want: &[(
                    "w",
                    Some("defined(XP_WIN)"),
                    "true",
                    "bool",
                    "pref",
                    false,
                    false,
                )],
                warnings: 0,
            },
            Case {
                name: "hash-space lines are comments",
                input: "# If this is set\n# #ifdef FOO\npref(\"c\", 1);\n",
                want: &[("c", None, "1", "int", "pref", false, false)],
                warnings: 0,
            },
            Case {
                name: "multi-line pref",
                input: "pref(\"m\",\n     \"a\"\n     ,\n     sticky\n);\n",
                want: &[("m", None, "\"a\"", "string", "pref", false, true)],
                warnings: 0,
            },
            Case {
                name: "comments everywhere",
                input: "/* a */ pref(/* b */ \"k\", // c\n 1 /* d */ ); // e\n// pref(\"gone\", 1);\n/* pref(\"gone2\", 1); */\n# pref(\"gone3\", 1);\n",
                want: &[("k", None, "1", "int", "pref", false, false)],
                warnings: 0,
            },
            Case {
                name: "sticky and locked attributes",
                input: "pref(\"s\", true, sticky);\npref(\"l\", 1, locked);\npref(\"sl\", 1, sticky, locked);\nsticky_pref(\"sp\", 2);\nlockPref(\"lp\", false);\n",
                want: &[
                    ("l", None, "1", "int", "pref", true, false),
                    ("lp", None, "false", "bool", "lockPref", true, false),
                    ("s", None, "true", "bool", "pref", false, true),
                    ("sl", None, "1", "int", "pref", true, true),
                    ("sp", None, "2", "int", "sticky_pref", false, true),
                ],
                warnings: 0,
            },
            Case {
                name: "localDefPref config defaultPref user_pref",
                input: "localDefPref(\"a\", 1);\nconfig(\"b\", \"x\");\ndefaultPref(\"c\", true);\nuser_pref(\"d\", 0);\n",
                want: &[
                    ("a", None, "1", "int", "localDefPref", false, false),
                    ("b", None, "\"x\"", "string", "config", false, false),
                    ("c", None, "true", "bool", "defaultPref", false, false),
                    ("d", None, "0", "int", "user_pref", false, false),
                ],
                warnings: 0,
            },
            Case {
                name: "expression values",
                input: "pref(\"e1\", 5 * 1024);\npref(\"e2\", @MOZ_FOO@);\npref(\"e3\", \"a\" + \"b\", sticky);\npref(\"e4\", 0.5);\n",
                want: &[
                    ("e1", None, "5 * 1024", "expr", "pref", false, false),
                    ("e2", None, "@MOZ_FOO@", "expr", "pref", false, false),
                    ("e3", None, "\"a\" + \"b\"", "expr", "pref", false, true),
                    ("e4", None, "0.5", "expr", "pref", false, false),
                ],
                warnings: 0,
            },
            Case {
                name: "string with parens, comment markers and escapes",
                input: "pref(\"p\", \"a) // b # c\\\"\\n\");\n",
                want: &[(
                    "p",
                    None,
                    "\"a) // b # c\\\"\\n\"",
                    "string",
                    "pref",
                    false,
                    false,
                )],
                warnings: 0,
            },
            Case {
                name: "identical definitions are deduplicated",
                input: "pref(\"d\", 1);\npref(\"d\", 1);\n",
                want: &[("d", None, "1", "int", "pref", false, false)],
                warnings: 0,
            },
            Case {
                name: "error recovery skips to the next semicolon",
                input: "pref(\"a\", );\nfoo bar;\npref(\"ok\", 1);\npref(\"b\" 1);\npref(\"ok2\", 2);\n",
                want: &[
                    ("ok", None, "1", "int", "pref", false, false),
                    ("ok2", None, "2", "int", "pref", false, false),
                ],
                warnings: 3,
            },
            Case {
                name: "missing final semicolon and CRLF",
                input: "pref(\"a\", 1);\r\npref(\"b\", 2)",
                want: &[
                    ("a", None, "1", "int", "pref", false, false),
                    ("b", None, "2", "int", "pref", false, false),
                ],
                warnings: 0,
            },
            Case {
                name: "missing close paren recovers at the semicolon",
                input: "pref(\"a\", true;\npref(\"b\", 1);;\n",
                want: &[("b", None, "1", "int", "pref", false, false)],
                warnings: 1,
            },
            Case {
                name: "NUL ends the file",
                input: "pref(\"a\", 1);\0pref(\"b\", 2);",
                want: &[("a", None, "1", "int", "pref", false, false)],
                warnings: 0,
            },
            Case {
                name: "expand directive emits its argument",
                input: "#expand pref(\"v\", \"__X__\");\n",
                want: &[("v", None, "\"__X__\"", "string", "pref", false, false)],
                warnings: 0,
            },
            Case {
                name: "unterminated if and truncated pref",
                input: "#ifdef A\npref(\"t\", 1);\npref(\"u\", ",
                want: &[("t", Some("defined(A)"), "1", "int", "pref", false, false)],
                warnings: 2,
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got = flatten(&out);
            let want: Vec<_> = c
                .want
                .iter()
                .map(|w| {
                    (
                        w.0.to_string(),
                        w.1.map(str::to_string),
                        w.2.to_string(),
                        w.3.to_string(),
                        w.4.to_string(),
                        w.5,
                        w.6,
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
    fn definition_lines() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static [(&'static str, &'static [u32])],
        }
        let cases = [
            Case {
                name: "one line each",
                input: "pref(\"a\", 1);\npref(\"b\", 2);\n",
                want: &[("a", &[1]), ("b", &[2])],
            },
            Case {
                name: "multi-line pref reports its first line",
                input: "\npref(\"m\",\n     \"a\"\n);\npref(\"n\", 1);\n",
                want: &[("m", &[2]), ("n", &[5])],
            },
            Case {
                name: "variants follow sorted variant order",
                input: "#ifdef A\npref(\"x\", 2);\n#else\npref(\"x\", 1);\n#endif\n",
                want: &[("x", &[4, 2])],
            },
            Case {
                name: "block comment above",
                input: "/* a\n b */\npref(\"c\", 1);\n",
                want: &[("c", &[3])],
            },
            Case {
                name: "CRLF",
                input: "pref(\"a\", 1);\r\n\r\npref(\"b\", 2);\r\n",
                want: &[("a", &[1]), ("b", &[3])],
            },
            Case {
                name: "lone CR",
                input: "pref(\"a\", 1);\rpref(\"b\", 2);\r",
                want: &[("a", &[1]), ("b", &[2])],
            },
            Case {
                name: "expand",
                input: "\n#expand pref(\"v\", \"__X__\");\n",
                want: &[("v", &[2])],
            },
            Case {
                name: "duplicates keep the lowest line",
                input: "pref(\"d\", 1);\n\npref(\"d\", 1);\n",
                want: &[("d", &[1])],
            },
            Case {
                name: "NUL cut",
                input: "pref(\"a\", 1);\0\npref(\"b\", 2);",
                want: &[("a", &[1])],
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
    fn variants_are_sorted_per_name() {
        let out = parse("#ifdef A\npref(\"x\", 2);\n#else\npref(\"x\", 1);\n#endif\n");
        let vs = &out.prefs["x"];
        assert_eq!(vs.len(), 2);
        assert!(vs[0] < vs[1]);
    }
}
