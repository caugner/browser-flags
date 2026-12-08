//! Line scanner for Mozilla preprocessor directives (and the C dialect used by `StaticPrefList.h`).
//! Conditions are not evaluated: every line is annotated with its `when` condition string.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use regex::Regex;

use super::value::{Comment, normalize_expr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Mozilla,
    /// Also allows `# define` and backslash continuations.
    C,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PpLine<'a> {
    /// 1-based.
    pub no: usize,
    pub text: &'a str,
    pub when: Option<Arc<str>>,
    pub is_directive: bool,
}

/// A define is in scope from its line until `end` (the line of an `#undef` or a redefinition).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Define {
    pub name: String,
    pub value: String,
    pub when: Option<String>,
    pub line: usize,
    pub end: Option<usize>,
}

pub struct Scan<'a> {
    pub lines: Vec<PpLine<'a>>,
    pub defines: Vec<Define>,
    pub warnings: Vec<String>,
    /// Lines of the `#if`s still open at EOF, outermost first.
    pub open: Vec<usize>,
}

const COMMANDS: &[&str] = &[
    "if",
    "ifdef",
    "ifndef",
    "elif",
    "elifdef",
    "elifndef",
    "else",
    "endif",
    "define",
    "undef",
    "include",
    "includesubst",
    "filter",
    "unfilter",
    "expand",
    "literal",
    "error",
];

pub fn scan(text: &str, d: Dialect) -> (Vec<PpLine<'_>>, Vec<Define>) {
    let s = scan_full(text, d);
    (s.lines, s.defines)
}

/// Splits on `\n`, `\r\n` and lone `\r`.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::with_capacity(text.len() / 30 + 1);
    let mut start = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                out.push(&text[start..i]);
                if b.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Returns `(command, args)` if the line is a known directive. Unknown commands and text such as
/// `# If ...` are comments, not directives.
pub fn directive(line: &str, d: Dialect) -> Option<(&str, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix('#')?;
    let rest = if d == Dialect::C {
        rest.trim_start_matches([' ', '\t'])
    } else {
        rest
    };
    let end = rest
        .find(|c: char| !c.is_ascii_lowercase())
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let (cmd, after) = rest.split_at(end);
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    COMMANDS.contains(&cmd).then(|| (cmd, after.trim()))
}

struct Frame {
    /// Raw conditions of the earlier branches of this `#if` chain.
    prior: Vec<String>,
    /// Raw condition of the current branch, `None` in `#else`.
    cond: Option<String>,
    /// Condition of the current branch including the negated earlier ones.
    full: String,
    opened: usize,
}

static DEFINED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"defined\s*\(\s*(\w+)\s*\)").unwrap());
static BANG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\s+").unwrap());

fn norm_cond(args: &str) -> String {
    let s = normalize_expr(args, Comment::Slashes);
    let s = DEFINED_RE.replace_all(&s, "defined($1)");
    BANG_RE.replace_all(&s, "!").into_owned()
}

fn first_token(args: &str) -> &str {
    args.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or("")
}

fn branch_cond(cmd: &str, args: &str) -> String {
    match cmd {
        "ifdef" | "elifdef" => format!("defined({})", first_token(args)),
        "ifndef" | "elifndef" => format!("!defined({})", first_token(args)),
        _ => norm_cond(args),
    }
}

/// Negation: `defined(X)` and `!defined(X)` flip, anything else becomes `!(E)`.
pub fn negate(c: &str) -> String {
    if let Some(rest) = c.strip_prefix('!')
        && rest.starts_with("defined(")
        && rest.ends_with(')')
        && !rest[8..rest.len() - 1].contains(['(', ')', ' '])
    {
        return rest.to_string();
    }
    if c.starts_with("defined(") && c.ends_with(')') && !c[8..c.len() - 1].contains(['(', ')', ' '])
    {
        return format!("!{c}");
    }
    format!("!({c})")
}

fn depth0_find(s: &str, pat: &str) -> bool {
    let b = s.as_bytes();
    let p = pat.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 && b[i..].starts_with(p) => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn has_top_level_or(s: &str) -> bool {
    depth0_find(s, "||")
}

/// Splits on top-level `&&`, unless the string has a top-level `||` (lower precedence).
fn split_top_and(s: &str) -> Vec<&str> {
    let s = s.trim();
    if has_top_level_or(s) {
        return vec![s];
    }
    let b = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'&' if depth == 0 && b.get(i + 1) == Some(&b'&') => {
                parts.push(s[start..i].trim());
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s[start..].trim());
    parts.retain(|p| !p.is_empty());
    parts
}

/// Joins conditions with ` && `, wrapping parts that have a top-level `||` in parentheses and
/// dropping repeated parts.
pub fn join_when(conds: &[&str]) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for c in conds {
        for p in split_top_and(c) {
            if !parts.contains(&p) {
                parts.push(p);
            }
        }
    }
    match parts.len() {
        0 => None,
        1 => Some(parts[0].to_string()),
        _ => Some(
            parts
                .iter()
                .map(|p| {
                    if has_top_level_or(p) {
                        format!("({p})")
                    } else {
                        (*p).to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" && "),
        ),
    }
}

fn stack_when(frames: &[Frame]) -> Option<Arc<str>> {
    let parts: Vec<&str> = frames.iter().map(|f| f.full.as_str()).collect();
    join_when(&parts).map(Arc::from)
}

fn parse_define(args: &str, d: Dialect) -> Option<(String, String)> {
    let end = args
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(args.len());
    if end == 0 {
        return None;
    }
    let name = args[..end].to_string();
    let rest = &args[end..];
    let value = match d {
        Dialect::C => normalize_expr(rest, Comment::Slashes),
        Dialect::Mozilla => rest.trim().to_string(),
    };
    Some((name, value))
}

pub fn scan_full(text: &str, d: Dialect) -> Scan<'_> {
    scan_with_closes(text, d, &BTreeMap::new())
}

/// Like `scan_full`, but pops `n` frames just before line `no` for each `no -> n` in `closes`
/// (a synthetic `#endif`).
pub fn scan_with_closes<'a>(
    text: &'a str,
    d: Dialect,
    closes: &BTreeMap<usize, usize>,
) -> Scan<'a> {
    let raw_lines = split_lines(text);
    let mut lines = Vec::with_capacity(raw_lines.len());
    let mut defines: Vec<Define> = Vec::new();
    let mut warnings = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    let mut when: Option<Arc<str>> = None;
    let mut continued = false;

    for (idx, text) in raw_lines.into_iter().enumerate() {
        let no = idx + 1;
        if let Some(&n) = closes.get(&no) {
            for _ in 0..n {
                frames.pop();
            }
            when = stack_when(&frames);
        }
        if continued {
            continued = text.trim_end().ends_with('\\');
            lines.push(PpLine {
                no,
                text,
                when: when.clone(),
                is_directive: true,
            });
            continue;
        }
        let Some((cmd, args)) = directive(text, d) else {
            lines.push(PpLine {
                no,
                text,
                when: when.clone(),
                is_directive: false,
            });
            continue;
        };
        if d == Dialect::C && text.trim_end().ends_with('\\') {
            continued = true;
        }
        match cmd {
            "if" | "ifdef" | "ifndef" => {
                let cond = branch_cond(cmd, args);
                if cond.is_empty() {
                    warnings.push(format!("line {no}: empty condition in #{cmd}"));
                }
                frames.push(Frame {
                    prior: Vec::new(),
                    full: cond.clone(),
                    cond: Some(cond),
                    opened: no,
                });
                when = stack_when(&frames);
            }
            "elif" | "elifdef" | "elifndef" | "else" => match frames.last_mut() {
                None => warnings.push(format!("line {no}: #{cmd} without #if")),
                Some(f) if f.cond.is_none() => {
                    warnings.push(format!("line {no}: #{cmd} after #else"));
                }
                Some(f) => {
                    f.prior.extend(f.cond.take());
                    let negs: Vec<String> = f.prior.iter().map(|c| negate(c)).collect();
                    let mut parts: Vec<&str> = negs.iter().map(String::as_str).collect();
                    let cond = (cmd != "else").then(|| branch_cond(cmd, args));
                    if let Some(c) = &cond {
                        parts.push(c);
                    }
                    f.full = join_when(&parts).unwrap_or_default();
                    f.cond = cond;
                    when = stack_when(&frames);
                }
            },
            "endif" => {
                if frames.pop().is_none() {
                    warnings.push(format!("line {no}: #endif without #if"));
                }
                when = stack_when(&frames);
            }
            "define" => match parse_define(args, d) {
                None => warnings.push(format!("line {no}: malformed #define")),
                Some((name, value)) => {
                    let w = when.as_deref().map(str::to_string);
                    for old in defines
                        .iter_mut()
                        .filter(|o| o.end.is_none() && o.name == name)
                    {
                        if w.is_none() || old.when == w {
                            old.end = Some(no);
                        }
                    }
                    defines.push(Define {
                        name,
                        value,
                        when: w,
                        line: no,
                        end: None,
                    });
                }
            },
            "undef" => {
                let name = first_token(args);
                for old in defines
                    .iter_mut()
                    .filter(|o| o.end.is_none() && o.name == name)
                {
                    old.end = Some(no);
                }
            }
            _ => {}
        }
        lines.push(PpLine {
            no,
            text,
            when: when.clone(),
            is_directive: true,
        });
    }
    for f in &frames {
        warnings.push(format!("line {}: unterminated #if", f.opened));
    }
    Scan {
        lines,
        defines,
        warnings,
        open: frames.iter().map(|f| f.opened).collect(),
    }
}

/// The text the preprocessor would hand to the next stage: directive lines are blanked (so line
/// numbers stay valid), except `#expand`/`#literal`, which emit their arguments.
pub fn code_text(lines: &[PpLine<'_>], d: Dialect) -> String {
    let mut out = String::with_capacity(lines.iter().map(|l| l.text.len() + 1).sum());
    for l in lines {
        if !l.is_directive {
            out.push_str(l.text);
        } else if let Some((cmd, args)) = directive(l.text, d)
            && (cmd == "expand" || cmd == "literal")
        {
            out.push_str(args);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        name: &'static str,
        input: &'static str,
        /// `(line number, expected when)` for the lines to check.
        want: &'static [(usize, Option<&'static str>)],
    }

    fn whens(input: &str, d: Dialect) -> Vec<Option<String>> {
        scan(input, d)
            .0
            .iter()
            .map(|l| l.when.as_deref().map(str::to_string))
            .collect()
    }

    #[test]
    fn conditions() {
        let cases = [
            Case {
                name: "ifdef/else",
                input: "#ifdef A\nx\n#else\ny\n#endif\nz\n",
                want: &[(2, Some("defined(A)")), (4, Some("!defined(A)")), (6, None)],
            },
            Case {
                name: "ifndef/else",
                input: "#ifndef A\nx\n#else\ny\n#endif\n",
                want: &[(2, Some("!defined(A)")), (4, Some("defined(A)"))],
            },
            Case {
                name: "nested with or gets parentheses",
                input: "#if defined(A) || defined(B)\n#ifndef C\nx\n#endif\n#endif\n",
                want: &[
                    (1, Some("defined(A) || defined(B)")),
                    (3, Some("(defined(A) || defined(B)) && !defined(C)")),
                ],
            },
            Case {
                name: "elif and else chain",
                input: "#ifdef A\na\n#elif defined(B) || defined(C)\nb\n#elif D\nc\n#else\nd\n#endif\n",
                want: &[
                    (2, Some("defined(A)")),
                    (4, Some("!defined(A) && (defined(B) || defined(C))")),
                    (6, Some("!defined(A) && !(defined(B) || defined(C)) && D")),
                    (
                        8,
                        Some("!defined(A) && !(defined(B) || defined(C)) && !(D)"),
                    ),
                ],
            },
            Case {
                name: "else of if without defined",
                input: "#if A && B\nx\n#else\ny\n#endif\n",
                want: &[(2, Some("A && B")), (4, Some("!(A && B)"))],
            },
            Case {
                name: "indented directives",
                input: "  #if defined(XP_WIN)\n  x\n  #else\n  y\n  #endif\n",
                want: &[(2, Some("defined(XP_WIN)")), (4, Some("!defined(XP_WIN)"))],
            },
            Case {
                name: "comment lookalikes are not directives",
                input: "# If foo\n# ifdef X\n#ifdefX\nx\n",
                want: &[(4, None)],
            },
            Case {
                name: "whitespace in expression is normalized",
                input: "#if  ! defined( A )   &&   B\nx\n#endif\n",
                want: &[(2, Some("!defined(A) && B"))],
            },
            Case {
                name: "mixed and/or without parentheses stays as written",
                input: "#if defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)\nx\n#endif\n",
                want: &[(
                    2,
                    Some("defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)"),
                )],
            },
            Case {
                name: "lone CR and CRLF line endings",
                input: "#ifdef A\r\nx\r#endif\ry\n",
                want: &[(2, Some("defined(A)")), (4, None)],
            },
            Case {
                name: "unbalanced endif and unterminated if do not panic",
                input: "#endif\n#else\n#ifdef A\nx\n",
                want: &[(4, Some("defined(A)"))],
            },
        ];
        for c in cases {
            let got = whens(c.input, Dialect::Mozilla);
            for (no, want) in c.want {
                assert_eq!(got[no - 1].as_deref(), *want, "{} line {no}", c.name);
            }
        }
    }

    #[test]
    fn c_dialect_and_defines() {
        let input = "#ifdef A\n# define V true\n#else\n# define V false\n#endif\nuse V\n#undef V\nafter\n#define W 1 // c\n#define W 2\n";
        let (lines, defines) = scan(input, Dialect::C);
        assert!(lines[1].is_directive);
        assert_eq!(defines.len(), 4);
        assert_eq!(defines[0].name, "V");
        assert_eq!(defines[0].value, "true");
        assert_eq!(defines[0].when.as_deref(), Some("defined(A)"));
        assert_eq!(defines[1].when.as_deref(), Some("!defined(A)"));
        assert_eq!((defines[0].end, defines[1].end), (Some(7), Some(7)));
        assert_eq!(defines[2].value, "1");
        assert_eq!(defines[2].end, Some(10));
        assert_eq!(defines[3].end, None);
        // The Mozilla dialect does not allow a space after `#`.
        assert!(!scan("# define V 1\n", Dialect::Mozilla).0[0].is_directive);
    }

    #[test]
    fn continuation_lines_are_directive_lines() {
        let (lines, defines) = scan("#define X \\\n  foo \\\n  bar\nreal\n", Dialect::C);
        assert!(lines[0].is_directive && lines[1].is_directive && lines[2].is_directive);
        assert!(!lines[3].is_directive);
        assert_eq!(defines.len(), 1);
    }

    #[test]
    fn warnings_for_unbalanced_input() {
        let s = scan_full("#endif\n#ifdef A\n#else\n#else\n", Dialect::Mozilla);
        assert_eq!(s.warnings.len(), 3, "{:?}", s.warnings);
    }

    #[test]
    fn garbage_does_not_panic() {
        for input in [
            "",
            "#",
            "#if",
            "#ifdef",
            "\0\0#if\n",
            "#define\n",
            "\u{feff}#if \u{e9}\n",
        ] {
            let _ = scan_full(input, Dialect::Mozilla);
            let _ = scan_full(input, Dialect::C);
        }
    }
}
