//! Parser for the hand-written `StaticPrefList.h` (2018-03 to 2019-07): `PREF(...)` and
//! `VARCACHE_PREF(...)` macro calls with values that may come from `#define`s.

use std::collections::BTreeMap;

use super::preprocessor::{Define, Dialect, PpLine, code_text, join_when, scan_full};
use super::value::{Comment, Lit, classify, decode_string_literals, normalize_expr};
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

pub(super) struct Scanner<'a> {
    pub(super) s: &'a str,
    pub(super) b: &'a [u8],
    pub(super) i: usize,
    pub(super) line: usize,
}

impl Scanner<'_> {
    pub(super) fn adv(&mut self) {
        if self.b[self.i] == b'\n' {
            self.line += 1;
        }
        self.i += 1;
    }

    fn at(&self, pat: &str) -> bool {
        self.b[self.i..].starts_with(pat.as_bytes())
    }

    /// Skips a comment if one starts here.
    pub(super) fn comment(&mut self) -> bool {
        if self.at("//") {
            while self.i < self.b.len() && self.b[self.i] != b'\n' {
                self.i += 1;
            }
            true
        } else if self.at("/*") {
            self.i += 2;
            while self.i < self.b.len() && !self.at("*/") {
                self.adv();
            }
            self.i = (self.i + 2).min(self.b.len());
            true
        } else {
            false
        }
    }

    /// Skips a string or character literal starting at the current quote.
    pub(super) fn literal(&mut self) -> bool {
        let q = self.b[self.i];
        self.adv();
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'\\' => {
                    self.adv();
                    if self.i < self.b.len() {
                        self.adv();
                    }
                }
                c if c == q => {
                    self.i += 1;
                    return true;
                }
                // A stray apostrophe must not swallow the rest of the file.
                b'\n' if q == b'\'' => return false,
                _ => self.adv(),
            }
        }
        false
    }

    pub(super) fn skip_trivia(&mut self) {
        while self.i < self.b.len() {
            if self.b[self.i].is_ascii_whitespace() {
                self.adv();
            } else if !self.comment() {
                break;
            }
        }
    }

    /// Arguments of a macro call; the scanner is at the opening `(`. `None` if unterminated.
    fn args(&mut self) -> Option<Vec<String>> {
        self.i += 1;
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut seg = self.i;
        let mut depth = 1usize;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            match c {
                b'"' | b'\'' => {
                    if !self.literal() {
                        return None;
                    }
                    continue;
                }
                b'/' if self.at("//") || self.at("/*") => {
                    cur.push_str(&self.s[seg..self.i]);
                    cur.push(' ');
                    self.comment();
                    seg = self.i;
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        cur.push_str(&self.s[seg..self.i]);
                        out.push(cur);
                        self.i += 1;
                        return Some(out);
                    }
                }
                b',' if depth == 1 => {
                    cur.push_str(&self.s[seg..self.i]);
                    out.push(std::mem::take(&mut cur));
                    seg = self.i + 1;
                }
                _ => {}
            }
            self.adv();
        }
        None
    }
}

fn is_ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn is_macro_name(s: &str) -> bool {
    s.ends_with("PREF") && s.bytes().all(|c| c.is_ascii_uppercase() || c == b'_')
}

pub(super) fn when_of(lines: &[PpLine<'_>], line: usize) -> Option<String> {
    lines
        .get(line.wrapping_sub(1))
        .and_then(|l| l.when.as_deref())
        .map(str::to_string)
}

fn mirror_of(policy: Option<&str>, macro_name: &str) -> String {
    match policy {
        Some("Live") => "always".to_string(),
        Some("Once") => "once".to_string(),
        Some(other) => other.to_lowercase(),
        None if macro_name == "PREF" => "never".to_string(),
        None => "always".to_string(),
    }
}

/// One variant per `#define` of the identifier that is in scope at `line`. A define that is
/// never `#undef`ed is a build-wide substitution, kept raw as `@NAME@` like in the yaml format.
fn expand(
    ident: &str,
    line: usize,
    when: &Option<String>,
    defines: &[Define],
) -> Vec<(Option<String>, String)> {
    let hits: Vec<_> = defines
        .iter()
        .filter(|d| d.name == ident && d.line < line && d.end.is_none_or(|e| line < e))
        .collect();
    if hits.is_empty() {
        return vec![(when.clone(), ident.to_string())];
    }
    if hits.iter().any(|d| d.end.is_none()) {
        return vec![(when.clone(), format!("@{ident}@"))];
    }
    hits.iter()
        .map(|d| {
            let parts: Vec<&str> = when
                .iter()
                .chain(d.when.iter())
                .map(String::as_str)
                .collect();
            (join_when(&parts), classify(&d.value, Comment::Slashes).0)
        })
        .collect()
}

/// Whether a line under `line_when` belongs to the branch `branch`.
fn covers(line_when: Option<&str>, branch: &str) -> bool {
    line_when.is_none_or(|w| w == branch || branch.starts_with(&format!("{w} && ")))
}

/// Per-branch arguments of a call with preprocessor directives inside its parentheses, as
/// `(when, args)`; `None` if there are none. Text outside any branch is shared by all of them.
fn branches(
    code: &str,
    paren: usize,
    first: usize,
    last: usize,
    lines: &[PpLine<'_>],
    base: &Option<String>,
) -> Option<Vec<(Option<String>, Vec<String>)>> {
    let base = base.as_deref();
    let text: Vec<&str> = code.split('\n').collect();
    let live = |no: usize| {
        let l = lines.get(no - 1)?;
        (!l.is_directive && !text.get(no - 1)?.trim().is_empty()).then_some(l)
    };
    let mut whens: Vec<Option<&str>> = Vec::new();
    for no in first..=last {
        if let Some(l) = live(no)
            && l.when.as_deref() != base
            && !whens.contains(&l.when.as_deref())
        {
            whens.push(l.when.as_deref());
        }
    }
    let leaves: Vec<String> = whens
        .iter()
        .filter_map(|w| *w)
        .filter(|w| {
            !whens
                .iter()
                .filter_map(|o| *o)
                .any(|o| o.starts_with(&format!("{w} && ")))
        })
        .map(str::to_string)
        .collect();
    if leaves.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for w in leaves {
        let mut buf = String::from(&code[paren..]);
        buf.truncate(buf.find('\n').unwrap_or(buf.len()));
        for no in first + 1..=last {
            if let Some(l) = live(no)
                && (l.when.as_deref() == base || covers(l.when.as_deref(), &w))
            {
                buf.push('\n');
                buf.push_str(text[no - 1]);
            }
        }
        let mut sc = Scanner {
            s: &buf,
            b: buf.as_bytes(),
            i: 0,
            line: 1,
        };
        out.push((Some(w), sc.args()?));
    }
    Some(out)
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
            p.adv();
            continue;
        }
        let start = p.i;
        let line = p.line;
        while p.i < p.b.len() && (p.b[p.i].is_ascii_alphanumeric() || p.b[p.i] == b'_') {
            p.i += 1;
        }
        let ident = &code[start..p.i];
        if !is_macro_name(ident) {
            continue;
        }
        p.skip_trivia();
        if p.i >= p.b.len() || p.b[p.i] != b'(' {
            continue;
        }
        let paren = p.i;
        let paren_line = p.line;
        let Some(args) = p.args() else {
            warn(
                &mut warnings,
                format!("line {line}: unterminated {ident}( call"),
            );
            break;
        };
        let base = when_of(&sc.lines, line);
        let branches = branches(&code, paren, paren_line, p.line, &sc.lines, &base)
            .unwrap_or_else(|| vec![(base.clone(), args)]);
        for (when, args) in branches {
            let args: Vec<String> = args.iter().map(|a| a.trim().to_string()).collect();
            let name_idx = args.iter().position(|a| a.starts_with(['"', '\'']));
            let Some(idx) = name_idx.filter(|i| args.len() >= i + 3) else {
                warn(
                    &mut warnings,
                    format!("line {line}: unrecognized {ident}( arguments"),
                );
                continue;
            };
            let Some(name) = decode_string_literals(&args[idx]) else {
                warn(
                    &mut warnings,
                    format!("line {line}: malformed pref name in {ident}("),
                );
                continue;
            };
            let policy = (idx >= 1).then(|| args[0].as_str());
            let mirror = Some(mirror_of(policy, ident));
            // The yaml format has `do_not_use_directly: true` where the C++ name carries the suffix.
            let meta: BTreeMap<String, String> = args[idx + 1..]
                .first()
                .filter(|a| a.ends_with("_do_not_use_directly"))
                .map(|_| ("do_not_use_directly".to_string(), "true".to_string()))
                .into_iter()
                .collect();
            let ty = normalize_expr(&args[args.len() - 2], Comment::Slashes);
            let (value, lit) = classify(&args[args.len() - 1], Comment::Slashes);
            let values = if lit == Lit::Expr && is_ident(&value) {
                expand(&value, line, &when, &sc.defines)
            } else {
                vec![(when, value)]
            };
            for (when, value) in values {
                let variant = Variant {
                    when,
                    value,
                    ty: ty.clone(),
                    kind: None,
                    locked: false,
                    sticky: false,
                    mirror: mirror.clone(),
                    meta: meta.clone(),
                };
                collected
                    .entry(name.clone())
                    .or_default()
                    .push((variant, line as u32));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ParseOutput {
        parse_with(text, true)
    }

    /// `(name, when, value, type, mirror)`.
    type Want = (
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        &'static str,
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
                name: "2018 four-argument form",
                input: "VARCACHE_PREF(\n  \"network.auth.x\",\n   network_auth_x,\n  uint32_t, 2\n)\nPREF(\"preferences.allow.omt-write\", bool, true)\n",
                want: &[
                    ("network.auth.x", None, "2", "uint32_t", "always"),
                    ("preferences.allow.omt-write", None, "true", "bool", "never"),
                ],
                warnings: 0,
            },
            Case {
                name: "Live and Once policies",
                input: "VARCACHE_PREF(\n  Live,\n  \"a.live\",\n   a_live,\n  RelaxedAtomicBool, true\n)\nVARCACHE_PREF(Once, \"a.once\", a_once, int32_t, -1)\n",
                want: &[
                    ("a.live", None, "true", "RelaxedAtomicBool", "always"),
                    ("a.once", None, "-1", "int32_t", "once"),
                ],
                warnings: 0,
            },
            Case {
                name: "PREF_VALUE define expands to one variant per branch",
                input: "#if !defined(MOZ_WIDGET_ANDROID)\n# define PREF_VALUE true\n#else\n# define PREF_VALUE false\n#endif\nVARCACHE_PREF(\n  Live,\n  \"a.b\",\n   a_b,\n  bool, PREF_VALUE\n)\n#undef PREF_VALUE\n",
                want: &[
                    (
                        "a.b",
                        Some("!defined(MOZ_WIDGET_ANDROID)"),
                        "true",
                        "bool",
                        "always",
                    ),
                    (
                        "a.b",
                        Some("defined(MOZ_WIDGET_ANDROID)"),
                        "false",
                        "bool",
                        "always",
                    ),
                ],
                warnings: 0,
            },
            Case {
                name: "define combined with the entry condition",
                input: "#ifdef RELEASE_OR_BETA\n# define V false\n#else\n# define V true\n#endif\n#ifdef XP_WIN\nVARCACHE_PREF(Live, \"w\", w, bool, V)\n#endif\n#undef V\n",
                want: &[
                    (
                        "w",
                        Some("defined(XP_WIN) && !defined(RELEASE_OR_BETA)"),
                        "true",
                        "bool",
                        "always",
                    ),
                    (
                        "w",
                        Some("defined(XP_WIN) && defined(RELEASE_OR_BETA)"),
                        "false",
                        "bool",
                        "always",
                    ),
                ],
                warnings: 0,
            },
            Case {
                name: "unresolved identifier and expression stay raw",
                input: "VARCACHE_PREF(Live, \"u\", u, int32_t, SOME_CONST)\nVARCACHE_PREF(Live, \"e\", e, int32_t, 60 * 60) // c\n",
                want: &[
                    ("e", None, "60 * 60", "int32_t", "always"),
                    ("u", None, "SOME_CONST", "int32_t", "always"),
                ],
                warnings: 0,
            },
            Case {
                name: "string values and commas inside strings",
                input: "PREF(\"s1\", String, \"\")\nPREF(\"s2\", String, \"a, b) c\")\n",
                want: &[
                    ("s1", None, "\"\"", "String", "never"),
                    ("s2", None, "\"a, b) c\"", "String", "never"),
                ],
                warnings: 0,
            },
            Case {
                name: "macro text in comments is ignored",
                input: "// VARCACHE_PREF(\"no\", no, bool, true)\n/* PREF(\"no2\", bool, true) */\n#define VARCACHE_PREF(a, b) x\nPREF(\"yes\", bool, false)\n",
                want: &[("yes", None, "false", "bool", "never")],
                warnings: 0,
            },
            Case {
                name: "malformed calls warn",
                input: "PREF(\"only\")\nPREF(x, y, z)\nPREF(\"ok\", bool, true)\nVARCACHE_PREF(\"cut\", c",
                want: &[("ok", None, "true", "bool", "never")],
                warnings: 3,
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
                        v.mirror.clone().unwrap_or_default(),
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
                        w.4.to_string(),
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
                name: "multi-line VARCACHE_PREF reports the macro line",
                input: "\nVARCACHE_PREF(\n  Live,\n  \"a.b\",\n   a_b,\n  bool, true\n)\nPREF(\"c\", bool, true)\n",
                want: &[("a.b", &[2]), ("c", &[8])],
            },
            Case {
                name: "PREF_VALUE expansion shares the macro line",
                input: "#if !defined(X)\n# define PREF_VALUE true\n#else\n# define PREF_VALUE false\n#endif\nVARCACHE_PREF(\n  Live,\n  \"a.b\",\n   a_b,\n  bool, PREF_VALUE\n)\n#undef PREF_VALUE\n",
                want: &[("a.b", &[6, 6])],
            },
            Case {
                name: "#if inside parens",
                input: "VARCACHE_PREF(\n  Live,\n  \"x\",\n   x,\n  bool,\n#ifdef ANDROID\n  true\n#else\n  false\n#endif\n)\n",
                want: &[("x", &[1, 1])],
            },
            Case {
                name: "#define with backslash continuation above",
                input: "#define FOO \\\n  bar \\\n  baz\nPREF(\"a\", bool, true)\n",
                want: &[("a", &[4])],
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
    fn directives_inside_calls() {
        struct Case {
            name: &'static str,
            input: &'static str,
            /// `(name, when, value, type, do_not_use_directly)`.
            want: &'static [(
                &'static str,
                Option<&'static str>,
                &'static str,
                &'static str,
                bool,
            )],
        }
        let cases = [
            Case {
                name: "browser.cache.memory.capacity: #ifdef around the value",
                input: "VARCACHE_PREF(\n  Live,\n  \"browser.cache.memory.capacity\",\n   browser_cache_memory_capacity,\n  RelaxedAtomicInt32,\n#ifdef ANDROID\n  1024\n#else\n  -1\n#endif\n)\n",
                want: &[
                    (
                        "browser.cache.memory.capacity",
                        Some("!defined(ANDROID)"),
                        "-1",
                        "RelaxedAtomicInt32",
                        false,
                    ),
                    (
                        "browser.cache.memory.capacity",
                        Some("defined(ANDROID)"),
                        "1024",
                        "RelaxedAtomicInt32",
                        false,
                    ),
                ],
            },
            Case {
                name: "media.av1.use-dav1d: #if/#elif chain around type and value",
                input: "VARCACHE_PREF(\n  Live,\n  \"media.av1.use-dav1d\",\n   media_av1_use_dav1d,\n#if defined(XP_WIN) && !defined(_ARM64_)\n  RelaxedAtomicBool, true\n#elif defined(XP_MACOSX)\n  RelaxedAtomicBool, true\n#else\n  RelaxedAtomicBool, false\n#endif\n)\n",
                want: &[
                    (
                        "media.av1.use-dav1d",
                        Some("!(defined(XP_WIN) && !defined(_ARM64_)) && !defined(XP_MACOSX)"),
                        "false",
                        "RelaxedAtomicBool",
                        false,
                    ),
                    (
                        "media.av1.use-dav1d",
                        Some("!(defined(XP_WIN) && !defined(_ARM64_)) && defined(XP_MACOSX)"),
                        "true",
                        "RelaxedAtomicBool",
                        false,
                    ),
                    (
                        "media.av1.use-dav1d",
                        Some("defined(XP_WIN) && !defined(_ARM64_)"),
                        "true",
                        "RelaxedAtomicBool",
                        false,
                    ),
                ],
            },
            Case {
                name: "call inside an #ifdef with an inner #if keeps the outer condition",
                input: "#ifdef A\nVARCACHE_PREF(Live, \"x\", x, bool,\n#if defined(B)\ntrue\n#else\nfalse\n#endif\n)\n#endif\n",
                want: &[
                    (
                        "x",
                        Some("defined(A) && !defined(B)"),
                        "false",
                        "bool",
                        false,
                    ),
                    ("x", Some("defined(A) && defined(B)"), "true", "bool", false),
                ],
            },
            Case {
                name: "_do_not_use_directly identifier suffix",
                input: "VARCACHE_PREF(\n  Once,\n  \"gfx.max-alloc-size\",\n   gfx_max_alloc_size_do_not_use_directly,\n  int32_t, (int32_t)500000000\n)\n",
                want: &[(
                    "gfx.max-alloc-size",
                    None,
                    "(int32_t)500000000",
                    "int32_t",
                    true,
                )],
            },
            Case {
                name: "NOT_IN_RELEASE_OR_BETA_VALUE is a build-wide define and stays raw",
                input: "#ifdef RELEASE_OR_BETA\n#define NOT_IN_RELEASE_OR_BETA_VALUE false\n#else\n#define NOT_IN_RELEASE_OR_BETA_VALUE true\n#endif\nVARCACHE_PREF(\n  Live,\n  \"dom.forms.inputmode\",\n  dom_forms_inputmode,\n  bool, NOT_IN_RELEASE_OR_BETA_VALUE\n)\n",
                want: &[(
                    "dom.forms.inputmode",
                    None,
                    "@NOT_IN_RELEASE_OR_BETA_VALUE@",
                    "bool",
                    false,
                )],
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<(String, Option<String>, String, String, bool)> = out
                .prefs
                .iter()
                .flat_map(|(n, vs)| {
                    vs.iter().map(move |v| {
                        (
                            n.clone(),
                            v.when.clone(),
                            v.value.clone(),
                            v.ty.clone(),
                            v.meta.contains_key("do_not_use_directly"),
                        )
                    })
                })
                .collect();
            let want: Vec<_> = c
                .want
                .iter()
                .map(|w| {
                    (
                        w.0.to_string(),
                        w.1.map(str::to_string),
                        w.2.to_string(),
                        w.3.to_string(),
                        w.4,
                    )
                })
                .collect();
            assert_eq!(got, want, "{}: {:?}", c.name, out.warnings);
            assert!(out.warnings.is_empty(), "{}: {:?}", c.name, out.warnings);
        }
    }
}
