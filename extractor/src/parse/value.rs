//! Literal normalization shared by all parsers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comment {
    /// YAML: trailing ` # comment`.
    Hash,
    /// JS and C: trailing `// comment` and `/* comment */`.
    Slashes,
}

/// Coarse literal class of a value, used to infer JS pref types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lit {
    Bool,
    Int,
    Str,
    Expr,
}

impl Lit {
    pub fn js_type(self) -> &'static str {
        match self {
            Lit::Bool => "bool",
            Lit::Int => "int",
            Lit::Str => "string",
            Lit::Expr => "expr",
        }
    }
}

/// Re-encodes a decoded string as a JSON double-quoted literal.
pub fn quote_string(decoded: &str) -> String {
    serde_json::to_string(decoded).unwrap_or_else(|_| format!("\"{decoded}\""))
}

/// Strips comments, collapses whitespace (outside string literals) and a leading `+`.
pub fn normalize_expr(raw: &str, comment: Comment) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut pending_space = false;
    let mut prev: Option<char> = None;
    let mut it = raw.char_indices().peekable();
    while let Some((i, ch)) = it.next() {
        if let Some(q) = quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            prev = Some(ch);
            continue;
        }
        let rest = &raw[i + ch.len_utf8()..];
        match ch {
            c if c.is_whitespace() => {
                pending_space = !out.is_empty();
            }
            '#' if comment == Comment::Hash && prev.is_none_or(char::is_whitespace) => {
                for (_, c) in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                pending_space = !out.is_empty();
            }
            '/' if comment == Comment::Slashes && rest.starts_with('/') => {
                for (_, c) in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                pending_space = !out.is_empty();
            }
            '/' if comment == Comment::Slashes && rest.starts_with('*') => {
                let body = &rest[1..];
                let skip = body.find("*/").map_or(body.len() + 1, |p| p + 3);
                // `skip` counts the `*` after the slash, the body and `*/`.
                let target = i + 1 + skip;
                while it.peek().is_some_and(|&(j, _)| j < target) {
                    it.next();
                }
                pending_space = !out.is_empty();
            }
            _ => {
                let opens_quote = (ch == '"' || ch == '\'')
                    && (comment == Comment::Slashes || prev.is_none_or(|p| !p.is_alphanumeric()));
                if pending_space {
                    out.push(' ');
                    pending_space = false;
                }
                out.push(ch);
                if opens_quote {
                    quote = Some(ch);
                }
            }
        }
        prev = Some(ch);
    }
    strip_leading_plus(out)
}

fn strip_leading_plus(s: String) -> String {
    if let Some(rest) = s.strip_prefix('+') {
        let rest = rest.trim_start();
        if rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return rest.to_string();
        }
    }
    s
}

/// Decodes the body of a JS or C string literal (without the quotes).
pub fn decode_escapes(inner: &str) -> String {
    if !inner.contains('\\') {
        return inner.to_string();
    }
    let mut out: Vec<u8> = Vec::with_capacity(inner.len());
    let mut it = inner.chars().peekable();
    let push_char = |out: &mut Vec<u8>, c: char| {
        let mut buf = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    };
    while let Some(c) = it.next() {
        if c != '\\' {
            push_char(&mut out, c);
            continue;
        }
        match it.next() {
            None => out.push(b'\\'),
            Some('n') => out.push(b'\n'),
            Some('r') => out.push(b'\r'),
            Some('t') => out.push(b'\t'),
            Some('b') => out.push(0x08),
            Some('f') => out.push(0x0c),
            Some('v') => out.push(0x0b),
            Some('0') => out.push(0),
            Some('\n') => {}
            Some('x') => match hex(&mut it, 2) {
                // `\xNN` is a raw byte, as in libpref.
                Some(v) => out.push(v as u8),
                None => out.extend_from_slice(b"\\x"),
            },
            Some('u') => match hex(&mut it, 4) {
                Some(hi @ 0xD800..=0xDBFF) => {
                    let mut lookahead = it.clone();
                    let low = (lookahead.next() == Some('\\') && lookahead.next() == Some('u'))
                        .then(|| hex(&mut lookahead, 4))
                        .flatten()
                        .filter(|l| (0xDC00..=0xDFFF).contains(l));
                    match low {
                        Some(lo) => {
                            it = lookahead;
                            let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                            push_char(&mut out, char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        }
                        None => push_char(&mut out, '\u{FFFD}'),
                    }
                }
                Some(v) => push_char(&mut out, char::from_u32(v).unwrap_or('\u{FFFD}')),
                None => out.extend_from_slice(b"\\u"),
            },
            Some(other) => push_char(&mut out, other),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(it: &mut std::iter::Peekable<std::str::Chars<'_>>, n: usize) -> Option<u32> {
    let mut probe = it.clone();
    let mut v = 0u32;
    for _ in 0..n {
        v = v * 16 + probe.next()?.to_digit(16)?;
    }
    *it = probe;
    Some(v)
}

/// Index just past the closing quote of the literal starting at `start` (an opening quote).
pub fn string_end(s: &str, start: usize) -> Option<usize> {
    let b = s.as_bytes();
    let q = *b.get(start)?;
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == q => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Decodes `s` if it is one or more adjacent string literals and nothing else.
pub fn decode_string_literals(s: &str) -> Option<String> {
    let s = s.trim();
    let mut out = String::new();
    let mut i = 0;
    let mut any = false;
    while i < s.len() {
        let c = s.as_bytes()[i];
        if c == b' ' {
            i += 1;
            continue;
        }
        if c != b'"' && c != b'\'' {
            return None;
        }
        let end = string_end(s, i)?;
        out.push_str(&decode_escapes(&s[i + 1..end - 1]));
        any = true;
        i = end;
    }
    any.then_some(out)
}

/// Normalizes a raw value (JS or C): strings are decoded and JSON-quoted, everything else is
/// kept as a whitespace-collapsed expression.
pub fn classify(raw: &str, comment: Comment) -> (String, Lit) {
    let norm = normalize_expr(raw, comment);
    if norm == "true" || norm == "false" {
        return (norm, Lit::Bool);
    }
    let digits = norm.strip_prefix('-').unwrap_or(&norm);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return (norm, Lit::Int);
    }
    if norm.starts_with(['"', '\''])
        && let Some(decoded) = decode_string_literals(&norm)
    {
        return (quote_string(&decoded), Lit::Str);
    }
    (norm, Lit::Expr)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        name: &'static str,
        input: &'static str,
        comment: Comment,
        want: &'static str,
    }

    #[test]
    fn normalize_expr_cases() {
        let cases = [
            Case {
                name: "plain",
                input: "5 * 1024",
                comment: Comment::Hash,
                want: "5 * 1024",
            },
            Case {
                name: "collapses whitespace",
                input: "  5   *\t1024  ",
                comment: Comment::Hash,
                want: "5 * 1024",
            },
            Case {
                name: "yaml trailing comment",
                input: "60 * 60  # one hour",
                comment: Comment::Hash,
                want: "60 * 60",
            },
            Case {
                name: "yaml hash inside quotes is kept",
                input: "\"a # b\" # c",
                comment: Comment::Hash,
                want: "\"a # b\"",
            },
            Case {
                name: "yaml hash glued to text is kept",
                input: "foo#bar",
                comment: Comment::Hash,
                want: "foo#bar",
            },
            Case {
                name: "yaml apostrophe in plain scalar",
                input: "don't # c",
                comment: Comment::Hash,
                want: "don't",
            },
            Case {
                name: "slashes comment",
                input: "0.5f // half",
                comment: Comment::Slashes,
                want: "0.5f",
            },
            Case {
                name: "slashes in url string",
                input: "\"http://x\" // c",
                comment: Comment::Slashes,
                want: "\"http://x\"",
            },
            Case {
                name: "block comment",
                input: "1 /* a */ + /* b",
                comment: Comment::Slashes,
                want: "1 +",
            },
            Case {
                name: "leading plus",
                input: "+5",
                comment: Comment::Slashes,
                want: "5",
            },
            Case {
                name: "plus before non-number stays",
                input: "+foo",
                comment: Comment::Slashes,
                want: "+foo",
            },
            Case {
                name: "substitution",
                input: "@IS_NIGHTLY_BUILD@",
                comment: Comment::Hash,
                want: "@IS_NIGHTLY_BUILD@",
            },
            Case {
                name: "cast",
                input: "(int32_t)0x7FFFFFFF",
                comment: Comment::Slashes,
                want: "(int32_t)0x7FFFFFFF",
            },
            Case {
                name: "empty",
                input: "",
                comment: Comment::Hash,
                want: "",
            },
        ];
        for c in cases {
            assert_eq!(normalize_expr(c.input, c.comment), c.want, "{}", c.name);
        }
    }

    #[test]
    fn classify_cases() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: (&'static str, Lit),
        }
        let cases = [
            Case {
                name: "bool",
                input: "true",
                want: ("true", Lit::Bool),
            },
            Case {
                name: "negative int",
                input: " -12 ",
                want: ("-12", Lit::Int),
            },
            Case {
                name: "plus int",
                input: "+7",
                want: ("7", Lit::Int),
            },
            Case {
                name: "double quoted",
                input: "\"compat\"",
                want: ("\"compat\"", Lit::Str),
            },
            Case {
                name: "single quoted",
                input: "'a\"b'",
                want: ("\"a\\\"b\"", Lit::Str),
            },
            Case {
                name: "escapes",
                input: "\"a\\n\\x41\\u00e9\\\\\"",
                want: ("\"a\\nA\u{e9}\\\\\"", Lit::Str),
            },
            Case {
                name: "adjacent literals",
                input: "\"a\" \"b\"",
                want: ("\"ab\"", Lit::Str),
            },
            Case {
                name: "concatenation is an expression",
                input: "\"a\" + \"b\"",
                want: ("\"a\" + \"b\"", Lit::Expr),
            },
            Case {
                name: "float",
                input: "0.5",
                want: ("0.5", Lit::Expr),
            },
            Case {
                name: "identifier",
                input: "FOO",
                want: ("FOO", Lit::Expr),
            },
            Case {
                name: "trailing comment",
                input: "false // off",
                want: ("false", Lit::Bool),
            },
        ];
        for c in cases {
            let (v, l) = classify(c.input, Comment::Slashes);
            assert_eq!((v.as_str(), l), c.want, "{}", c.name);
        }
    }

    #[test]
    fn decode_escapes_cases() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static str,
        }
        let cases = [
            Case {
                name: "none",
                input: "abc",
                want: "abc",
            },
            Case {
                name: "simple",
                input: "a\\tb\\'c\\\"d",
                want: "a\tb'c\"d",
            },
            Case {
                name: "surrogate pair",
                input: "\\ud83d\\ude00",
                want: "\u{1F600}",
            },
            Case {
                name: "lone surrogate",
                input: "\\ud83dx",
                want: "\u{FFFD}x",
            },
            Case {
                name: "raw bytes form utf-8",
                input: "\\xc3\\xa9",
                want: "\u{e9}",
            },
            Case {
                name: "bad hex stays",
                input: "\\xZZ",
                want: "\\xZZ",
            },
            Case {
                name: "trailing backslash",
                input: "a\\",
                want: "a\\",
            },
        ];
        for c in cases {
            assert_eq!(decode_escapes(c.input), c.want, "{}", c.name);
        }
    }

    #[test]
    fn quote_string_cases() {
        assert_eq!(quote_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(quote_string(""), "\"\"");
        assert_eq!(quote_string("\u{e9}"), "\"\u{e9}\"");
    }
}
