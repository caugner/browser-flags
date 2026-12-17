//! A small, tolerant JSON5 reader that keeps the byte offset of each key. It reads what Blink's
//! `runtime_enabled_features.json5` uses: `//` and `/* */` comments, unquoted keys, trailing
//! commas, single and double quoted strings, numbers, `true`/`false`/`null`.
//!
//! The file is `{ parameters: {...}, data: [ {...}, ... ] }`. `data_spans` finds the entries by
//! brace matching, so that one broken entry costs only that entry (parse each span on its own).

use std::ops::Range;

use super::value::quote_string;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The number as written.
    Num(String),
    Str(String),
    List(Vec<Value>),
    Obj(Vec<Member>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub key: String,
    /// Byte offset of the key in the parsed text.
    pub pos: usize,
    pub value: Value,
}

impl Value {
    /// The last member called `key` (as in JSON, a later duplicate wins).
    pub fn member(&self, key: &str) -> Option<&Member> {
        match self {
            Value::Obj(ms) => ms.iter().rev().find(|m| m.key == key),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: usize,
    pub msg: &'static str,
}

fn err<T>(pos: usize, msg: &'static str) -> Result<T, Error> {
    Err(Error { pos, msg })
}

const MAX_DEPTH: usize = 64;

/// Byte offsets of line starts, to turn offsets into 1-based line numbers.
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    /// 0-based line of the byte offset.
    pub fn line(&self, pos: usize) -> usize {
        self.starts.partition_point(|&s| s <= pos) - 1
    }

    /// 1-based line number.
    pub fn number(&self, pos: usize) -> u32 {
        u32::try_from(self.line(pos) + 1).unwrap_or(u32::MAX)
    }

    /// Text of the 0-based line without its line break.
    pub fn text<'a>(&self, text: &'a str, line: usize) -> &'a str {
        let end = self.starts.get(line + 1).copied().unwrap_or(text.len());
        text[self.starts[line]..end].trim_end_matches(['\n', '\r'])
    }
}

fn char_at(s: &str, pos: usize) -> Option<char> {
    s.get(pos..)?.chars().next()
}

/// Advances over whitespace and comments. An unterminated block comment is an error.
fn skip_trivia(s: &str, mut pos: usize) -> Result<usize, Error> {
    let b = s.as_bytes();
    while pos < b.len() {
        match b[pos] {
            b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c => pos += 1,
            b'/' if b.get(pos + 1) == Some(&b'/') => {
                pos = s[pos..].find('\n').map_or(b.len(), |i| pos + i + 1);
            }
            b'/' if b.get(pos + 1) == Some(&b'*') => match s[pos + 2..].find("*/") {
                Some(i) => pos += 2 + i + 2,
                None => return err(pos, "unterminated block comment"),
            },
            c if c < 0x80 => break,
            _ => match char_at(s, pos) {
                Some(c) if c.is_whitespace() || c == '\u{feff}' => pos += c.len_utf8(),
                _ => break,
            },
        }
    }
    Ok(pos)
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn ident_end(s: &str, pos: usize) -> usize {
    s[pos..]
        .find(|c: char| !is_ident_char(c))
        .map_or(s.len(), |i| pos + i)
}

fn hex(it: &mut std::str::CharIndices<'_>, n: usize) -> Option<u32> {
    let mut v = 0;
    for _ in 0..n {
        v = v * 16 + it.next()?.1.to_digit(16)?;
    }
    Some(v)
}

/// Reads the quoted string starting at `start`; returns the decoded text and the end offset.
fn read_string(s: &str, start: usize) -> Result<(String, usize), Error> {
    let quote = s.as_bytes()[start] as char;
    let mut out = String::new();
    let mut it = s[start + 1..].char_indices();
    let at = |i: usize| start + 1 + i;
    while let Some((i, c)) = it.next() {
        match c {
            c if c == quote => return Ok((out, at(i) + 1)),
            '\n' | '\r' => return err(start, "unterminated string"),
            '\\' => {
                let Some((_, e)) = it.next() else {
                    return err(start, "unterminated string");
                };
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'v' => out.push('\u{b}'),
                    '0' => out.push('\0'),
                    'x' => match hex(&mut it, 2).and_then(char::from_u32) {
                        Some(c) => out.push(c),
                        None => return err(at(i), "invalid escape"),
                    },
                    'u' => {
                        let Some(mut cp) = hex(&mut it, 4) else {
                            return err(at(i), "invalid escape");
                        };
                        if (0xD800..0xDC00).contains(&cp) {
                            let mut look = it.clone();
                            let low = match (look.next(), look.next()) {
                                (Some((_, '\\')), Some((_, 'u'))) => hex(&mut look, 4),
                                _ => None,
                            };
                            match low {
                                Some(lo) if (0xDC00..0xE000).contains(&lo) => {
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    it = look;
                                }
                                _ => cp = 0xFFFD,
                            }
                        }
                        out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                    }
                    '\r' => {
                        // Line continuation; swallow a following `\n`.
                        let mut look = it.clone();
                        if let Some((_, '\n')) = look.next() {
                            it = look;
                        }
                    }
                    '\n' | '\u{2028}' | '\u{2029}' => {}
                    other => out.push(other),
                }
            }
            c => out.push(c),
        }
    }
    err(start, "unterminated string")
}

fn is_number(tok: &str) -> bool {
    let t = tok.strip_prefix(['+', '-']).unwrap_or(tok);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(t, "Infinity" | "NaN")
        || (t.starts_with(|c: char| c.is_ascii_digit() || c == '.') && t.parse::<f64>().is_ok())
}

fn parse_at(s: &str, pos: usize, depth: usize) -> Result<(Value, usize), Error> {
    let pos = skip_trivia(s, pos)?;
    let b = s.as_bytes();
    let Some(&c) = b.get(pos) else {
        return err(pos, "unexpected end of input");
    };
    match c {
        b'{' | b'[' if depth >= MAX_DEPTH => err(pos, "nested too deeply"),
        b'{' => parse_object(s, pos, depth),
        b'[' => parse_list(s, pos, depth),
        b'"' | b'\'' => {
            let (v, end) = read_string(s, pos)?;
            Ok((Value::Str(v), end))
        }
        _ => {
            let end = s[pos..]
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '+' | '-' | '_')))
                .map_or(s.len(), |i| pos + i);
            let tok = &s[pos..end];
            match tok {
                "true" => Ok((Value::Bool(true), end)),
                "false" => Ok((Value::Bool(false), end)),
                "null" => Ok((Value::Null, end)),
                _ if is_number(tok) => Ok((Value::Num(tok.to_string()), end)),
                _ if end == pos => err(pos, "unexpected character"),
                _ => err(pos, "invalid value"),
            }
        }
    }
}

fn parse_object(s: &str, open: usize, depth: usize) -> Result<(Value, usize), Error> {
    let b = s.as_bytes();
    let mut members = Vec::new();
    let mut pos = open + 1;
    loop {
        pos = skip_trivia(s, pos)?;
        let key_pos = pos;
        let key = match b.get(pos) {
            None => return err(open, "unterminated object"),
            Some(b'}') => return Ok((Value::Obj(members), pos + 1)),
            Some(b'"' | b'\'') => {
                let (k, end) = read_string(s, pos)?;
                pos = end;
                k
            }
            Some(_) => {
                let end = ident_end(s, pos);
                if end == pos {
                    return err(pos, "expected a key");
                }
                let k = s[pos..end].to_string();
                pos = end;
                k
            }
        };
        pos = skip_trivia(s, pos)?;
        if b.get(pos) != Some(&b':') {
            return err(pos, "expected `:`");
        }
        let (value, end) = parse_at(s, pos + 1, depth + 1)?;
        members.push(Member {
            key,
            pos: key_pos,
            value,
        });
        pos = skip_trivia(s, end)?;
        match b.get(pos) {
            Some(b',') => pos += 1,
            Some(b'}') => return Ok((Value::Obj(members), pos + 1)),
            None => return err(open, "unterminated object"),
            Some(_) => return err(pos, "expected `,` or `}`"),
        }
    }
}

fn parse_list(s: &str, open: usize, depth: usize) -> Result<(Value, usize), Error> {
    let b = s.as_bytes();
    let mut items = Vec::new();
    let mut pos = open + 1;
    loop {
        pos = skip_trivia(s, pos)?;
        match b.get(pos) {
            None => return err(open, "unterminated list"),
            Some(b']') => return Ok((Value::List(items), pos + 1)),
            Some(_) => {}
        }
        let (v, end) = parse_at(s, pos, depth + 1)?;
        items.push(v);
        pos = skip_trivia(s, end)?;
        match b.get(pos) {
            Some(b',') => pos += 1,
            Some(b']') => return Ok((Value::List(items), pos + 1)),
            None => return err(open, "unterminated list"),
            Some(_) => return err(pos, "expected `,` or `]`"),
        }
    }
}

/// Parses the value starting at or after `pos`; returns it with the offset after it.
pub fn parse_value(s: &str, pos: usize) -> Result<(Value, usize), Error> {
    parse_at(s, pos, 0)
}

/// Appends compact JSON with sorted object keys (numbers as written).
pub fn write_compact(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => out.push_str(n),
        Value::Str(t) => out.push_str(&quote_string(t)),
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_compact(item, out);
            }
            out.push(']');
        }
        Value::Obj(members) => {
            // Later duplicates win, as in `Value::member`.
            let mut sorted: Vec<&Member> = Vec::new();
            for m in members {
                match sorted.iter().position(|x| x.key == m.key) {
                    Some(i) => sorted[i] = m,
                    None => sorted.push(m),
                }
            }
            sorted.sort_by(|a, b| a.key.cmp(&b.key));
            out.push('{');
            for (i, m) in sorted.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&quote_string(&m.key));
                out.push(':');
                write_compact(&m.value, out);
            }
            out.push('}');
        }
    }
}

/// End offset of a quoted string for scanning only: stops at the closing quote or at a line
/// break, so a stray quote cannot swallow the rest of the file.
fn skip_string(s: &str, start: usize) -> usize {
    let b = s.as_bytes();
    let quote = b[start];
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == quote => return i + 1,
            b'\n' | b'\r' => return i,
            _ => i += 1,
        }
    }
    b.len()
}

/// Offset after the bracket that closes the one at `open`, `None` if the text ends first.
fn match_close(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' | b'\'' => {
                i = skip_string(s, i);
                continue;
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => match skip_trivia(s, i) {
                Ok(next) if next > i => {
                    i = next;
                    continue;
                }
                Ok(_) => {}
                Err(_) => return None,
            },
            _ => {}
        }
        i += 1;
    }
    None
}

/// Byte ranges of the objects in the top-level `data` array, plus problems found on the way.
pub fn data_spans(s: &str) -> (Vec<Range<usize>>, Vec<Error>) {
    let b = s.as_bytes();
    let spans = Vec::new();
    let mut errors = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0;
    while pos < b.len() {
        match skip_trivia(s, pos) {
            Ok(next) => pos = next,
            Err(e) => {
                errors.push(e);
                return (spans, errors);
            }
        }
        let Some(&c) = b.get(pos) else { break };
        match c {
            b'{' | b'[' => {
                depth += 1;
                pos += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                pos += 1;
            }
            b'"' | b'\'' => {
                let end = skip_string(s, pos);
                let is_data = depth == 1 && s.get(pos + 1..end.saturating_sub(1)) == Some("data");
                pos = end;
                if is_data && let Some(next) = array_start(s, pos) {
                    return read_array(s, next, spans, errors);
                }
            }
            _ => match char_at(s, pos) {
                Some(ch) if is_ident_char(ch) => {
                    let end = ident_end(s, pos);
                    let is_data = depth == 1 && &s[pos..end] == "data";
                    pos = end;
                    if is_data && let Some(next) = array_start(s, pos) {
                        return read_array(s, next, spans, errors);
                    }
                }
                Some(ch) => pos += ch.len_utf8(),
                None => pos += 1,
            },
        }
    }
    errors.push(Error {
        pos: 0,
        msg: "no `data` array",
    });
    (spans, errors)
}

/// Offset of the `[` in `: [` at `pos`, if that is what follows.
fn array_start(s: &str, pos: usize) -> Option<usize> {
    let b = s.as_bytes();
    let pos = skip_trivia(s, pos).ok()?;
    if b.get(pos) != Some(&b':') {
        return None;
    }
    let pos = skip_trivia(s, pos + 1).ok()?;
    (b.get(pos) == Some(&b'[')).then_some(pos)
}

fn read_array(
    s: &str,
    open: usize,
    mut spans: Vec<Range<usize>>,
    mut errors: Vec<Error>,
) -> (Vec<Range<usize>>, Vec<Error>) {
    let b = s.as_bytes();
    let mut pos = open + 1;
    let mut in_junk = false;
    loop {
        match skip_trivia(s, pos) {
            Ok(next) => pos = next,
            Err(e) => {
                errors.push(e);
                break;
            }
        }
        match b.get(pos) {
            None => {
                errors.push(Error {
                    pos: open,
                    msg: "unterminated `data` array",
                });
                break;
            }
            Some(b']') => break,
            Some(b',') => {
                in_junk = false;
                pos += 1;
            }
            Some(b'{') => {
                in_junk = false;
                match match_close(s, pos) {
                    Some(end) => {
                        spans.push(pos..end);
                        pos = end;
                    }
                    None => {
                        errors.push(Error {
                            pos,
                            msg: "unterminated entry",
                        });
                        break;
                    }
                }
            }
            Some(_) => {
                if !in_junk {
                    errors.push(Error {
                        pos,
                        msg: "unexpected text between entries",
                    });
                    in_junk = true;
                }
                pos += char_at(s, pos).map_or(1, char::len_utf8);
            }
        }
    }
    (spans, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compact(text: &str) -> String {
        let (v, _) = parse_value(text, 0).expect("parses");
        let mut out = String::new();
        write_compact(&v, &mut out);
        out
    }

    #[test]
    fn values() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static str,
        }
        let cases = [
            Case {
                name: "scalars",
                input: "[true, false, null, 1, -2.5, +3, 0x1F, .5, 1e3]",
                want: "[true,false,null,1,-2.5,+3,0x1F,.5,1e3]",
            },
            Case {
                name: "unquoted and quoted keys sorted",
                input: "{ b: 1, 'a': 2, \"c\": 3 }",
                want: "{\"a\":2,\"b\":1,\"c\":3}",
            },
            Case {
                name: "trailing commas",
                input: "{ a: [1, 2,], b: {c: 1,}, }",
                want: "{\"a\":[1,2],\"b\":{\"c\":1}}",
            },
            Case {
                name: "comments everywhere",
                input: "{ // one\n a: /* two */ 1, /* three */ b: [ // four\n 2 ] }",
                want: "{\"a\":1,\"b\":[2]}",
            },
            Case {
                name: "single quoted string with escapes",
                input: "['it\\'s', \"say \\\"hi\\\"\", 'a\\tb', '\\x41\\u0042', '\\ud83d\\ude00', 'l\\\nc']",
                want: "[\"it's\",\"say \\\"hi\\\"\",\"a\\tb\",\"AB\",\"\u{1f600}\",\"lc\"]",
            },
            Case {
                name: "lone surrogate becomes U+FFFD",
                input: "['\\ud83dx']",
                want: "[\"\u{fffd}x\"]",
            },
            Case {
                name: "duplicate keys: last wins",
                input: "{ a: 1, a: 2 }",
                want: "{\"a\":2}",
            },
            Case {
                name: "bom and unicode whitespace",
                input: "\u{feff}\u{a0}{ a: 1 }",
                want: "{\"a\":1}",
            },
        ];
        for c in cases {
            assert_eq!(compact(c.input), c.want, "{}", c.name);
        }
    }

    #[test]
    fn invalid_values() {
        struct Case {
            name: &'static str,
            input: &'static str,
            msg: &'static str,
        }
        let cases = [
            Case {
                name: "unterminated object",
                input: "{ a: 1",
                msg: "unterminated object",
            },
            Case {
                name: "unterminated string",
                input: "{ a: \"x }",
                msg: "unterminated string",
            },
            Case {
                name: "string with a line break",
                input: "{ a: 'x\ny' }",
                msg: "unterminated string",
            },
            Case {
                name: "missing colon",
                input: "{ a 1 }",
                msg: "expected `:`",
            },
            Case {
                name: "missing comma",
                input: "{ a: 1 b: 2 }",
                msg: "expected `,` or `}`",
            },
            Case {
                name: "bare word",
                input: "{ a: stable }",
                msg: "invalid value",
            },
            Case {
                name: "unterminated block comment",
                input: "{ a: 1 /* x",
                msg: "unterminated block comment",
            },
            Case {
                name: "unterminated list",
                input: "[1, 2",
                msg: "unterminated list",
            },
            Case {
                name: "too deep",
                input: "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[",
                msg: "nested too deeply",
            },
        ];
        for c in cases {
            let got = parse_value(c.input, 0).expect_err(c.name);
            assert_eq!(got.msg, c.msg, "{}", c.name);
        }
    }

    #[test]
    fn member_positions() {
        let text = "{\n  a: 1,\n  'b': 2,\n}";
        let (v, end) = parse_value(text, 0).unwrap();
        assert_eq!(end, text.len());
        let idx = LineIndex::new(text);
        let lines: Vec<u32> = match &v {
            Value::Obj(ms) => ms.iter().map(|m| idx.number(m.pos)).collect(),
            _ => panic!("object"),
        };
        assert_eq!(lines, [2, 3]);
        assert_eq!(idx.text(text, 1), "  a: 1,");
    }

    #[test]
    fn spans() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static [&'static str],
            errors: &'static [&'static str],
        }
        let cases = [
            Case {
                name: "plain file",
                input: "{ parameters: { data: [ { x: 1 } ] }, data: [ { name: 'a' }, { name: \"b\", s: { c: [1] } }, ] }",
                want: &["{ name: 'a' }", "{ name: \"b\", s: { c: [1] } }"],
                errors: &[],
            },
            Case {
                name: "braces in strings and comments",
                input: "{ data: [ { name: 'a}', // }\n s: \"{\" /* } */ }, { name: 'b' } ] }",
                want: &["{ name: 'a}', // }\n s: \"{\" /* } */ }", "{ name: 'b' }"],
                errors: &[],
            },
            Case {
                name: "quoted data key",
                input: "{ \"data\": [ {a: 1} ] }",
                want: &["{a: 1}"],
                errors: &[],
            },
            Case {
                name: "no data",
                input: "{ parameters: {} }",
                want: &[],
                errors: &["no `data` array"],
            },
            Case {
                name: "unterminated last entry",
                input: "{ data: [ {a: 1}, {b: 2 ",
                want: &["{a: 1}"],
                errors: &["unterminated entry"],
            },
            Case {
                name: "junk between entries is reported once",
                input: "{ data: [ {a: 1} oops oops, {b: 2} ] }",
                want: &["{a: 1}", "{b: 2}"],
                errors: &["unexpected text between entries"],
            },
            Case {
                name: "unterminated array",
                input: "{ data: [ {a: 1}",
                want: &["{a: 1}"],
                errors: &["unterminated `data` array"],
            },
        ];
        for c in cases {
            let (spans, errors) = data_spans(c.input);
            let got: Vec<&str> = spans.iter().map(|r| &c.input[r.clone()]).collect();
            assert_eq!(got, c.want, "{}", c.name);
            let msgs: Vec<&str> = errors.iter().map(|e| e.msg).collect();
            assert_eq!(msgs, c.errors, "{}", c.name);
        }
    }

    #[test]
    fn never_panics() {
        let mut inputs: Vec<String> = [
            "",
            "{",
            "[",
            "'",
            "\"\\",
            "\"\\u12",
            "\"\\ud83d\\u",
            "/*",
            "//",
            "{ data: [",
            "{ data: [ {",
            "{ data: [ { a: '",
            "{ data",
            "{ data:",
            "\u{feff}",
            "{ a: 0x }",
            "{ \u{fffd}: 1 }",
            "{ data: [ \u{e9}\u{e9} ] }",
        ]
        .map(String::from)
        .to_vec();
        inputs.push("[".repeat(100_000));
        inputs.push("{ data: [ ".to_string() + &"{".repeat(100_000));
        inputs.push((0u8..=255).map(char::from).collect::<String>().repeat(20));
        for input in &inputs {
            let _ = parse_value(input, 0);
            let (spans, _) = data_spans(input);
            for r in spans {
                let _ = parse_value(input, r.start);
            }
        }
    }
}
