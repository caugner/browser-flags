//! `chrome/browser/flag_descriptions.{h,cc}`: the names and descriptions of chrome://flags
//! entries, read only at the ref to fill docs.

use std::collections::BTreeMap;

use super::static_h::Scanner;
use super::value::{decode_escapes, string_end};

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Adjacent string literals separated by whitespace, decoded and joined.
pub(super) fn decode_literals(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut any = false;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i] != b'"' {
            return None;
        }
        let end = string_end(s, i)?;
        out.push_str(&decode_escapes(&s[i + 1..end - 1]));
        any = true;
        i = end;
    }
    any.then_some(out)
}

/// At the end of a `char` token: reads `[*] [const] kName[] = "lit" "lit";` (any whitespace
/// or comments between tokens). Advances `p` past the `;` only on success.
pub(super) fn char_def(p: &mut Scanner<'_>) -> Option<(String, String)> {
    let mut q = Scanner {
        s: p.s,
        b: p.b,
        i: p.i,
        line: p.line,
    };
    let ident = |q: &mut Scanner<'_>| -> Option<(usize, usize)> {
        q.skip_trivia();
        let start = q.i;
        while q.i < q.b.len() && is_ident_byte(q.b[q.i]) {
            q.i += 1;
        }
        (q.i > start).then_some((start, q.i))
    };
    q.skip_trivia();
    if q.b.get(q.i) == Some(&b'*') {
        q.i += 1;
    }
    let (mut start, mut end) = ident(&mut q)?;
    if &q.s[start..end] == "const" {
        (start, end) = ident(&mut q)?;
    }
    let name = &q.s[start..end];
    if !(name.starts_with('k') && name.as_bytes().get(1).is_some_and(u8::is_ascii_uppercase)) {
        return None;
    }
    q.skip_trivia();
    if q.b.get(q.i) == Some(&b'[') {
        while q.i < q.b.len() && q.b[q.i] != b']' && q.b[q.i] != b';' {
            q.i += 1;
        }
        if q.b.get(q.i) != Some(&b']') {
            return None;
        }
        q.i += 1;
        q.skip_trivia();
    }
    if q.b.get(q.i) != Some(&b'=') {
        return None;
    }
    q.i += 1;
    q.skip_trivia();
    let mut lits = String::new();
    while q.b.get(q.i) == Some(&b'"') {
        let from = q.i;
        if !q.literal() {
            return None;
        }
        lits.push_str(&q.s[from..q.i]);
        lits.push(' ');
        q.skip_trivia();
    }
    if q.b.get(q.i) != Some(&b';') {
        return None;
    }
    q.i += 1;
    let value = decode_literals(&lits)?;
    let name = name.to_string();
    p.i = q.i;
    p.line = q.line;
    Some((name, value))
}

/// Symbol (`kFooName`) to its string value.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut p = Scanner {
        s: text,
        b: text.as_bytes(),
        i: 0,
        line: 1,
    };
    while p.i < p.b.len() {
        let c = p.b[p.i];
        if p.comment() {
            continue;
        }
        if c == b'"' || c == b'\'' {
            p.literal();
            continue;
        }
        if !(c.is_ascii_alphabetic() || c == b'_') {
            p.i += 1;
            continue;
        }
        let start = p.i;
        while p.i < p.b.len() && is_ident_byte(p.b[p.i]) {
            p.i += 1;
        }
        if &text[start..p.i] == "char"
            && let Some((name, value)) = char_def(&mut p)
        {
            out.entry(name).or_insert(value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static [(&'static str, &'static str)],
        }
        let cases = [
            Case {
                name: "inline constexpr with concatenation",
                input: "inline constexpr char kAName[] =\n    \"On-Screen\";\ninline constexpr char kADescription[] =\n    \"Enable \"\n    \"it.\";\n",
                want: &[("kADescription", "Enable it."), ("kAName", "On-Screen")],
            },
            Case {
                name: "declaration breaks after char",
                input: "inline constexpr char\n    kFooDescription[] = \"Foo\";\n",
                want: &[("kFooDescription", "Foo")],
            },
            Case {
                name: "old header declarations and cc definitions",
                input: "extern const char kAName[];\nconst char kBName[] = \"B\";\nconstexpr char kC[] = \"C\";\n",
                want: &[("kBName", "B"), ("kC", "C")],
            },
            Case {
                name: "escapes and comments between literals",
                input: "const char kE[] = \"a\\\"b\\n\" /* x */ \"c\"; // done\n",
                want: &[("kE", "a\"b\nc")],
            },
            Case {
                name: "pointer form",
                input: "const char* const kP = \"p\";\nconst char* name = \"no\";\n",
                want: &[("kP", "p")],
            },
            Case {
                name: "commented out and non-literal values",
                input: "// const char kX[] = \"x\";\nconst char kY[] = FOO;\nconst char kZ[] = \"z\" BAR;\n",
                want: &[],
            },
            Case {
                name: "first definition wins",
                input: "const char kD[] = \"1\";\nconst char kD[] = \"2\";\n",
                want: &[("kD", "1")],
            },
        ];
        for c in cases {
            let got = parse(c.input);
            let want: BTreeMap<String, String> = c
                .want
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            assert_eq!(got, want, "{}", c.name);
        }
    }
}
