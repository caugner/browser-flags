//! `chrome/browser/about_flags.cc` (and its 2010 predecessor `labs.cc`): the chrome://flags
//! entry table.
//!
//! One flag per entry of `kFeatureEntries[]` (`kExperiments[]` before 2015-10). An entry is
//! `{name, name symbol, description symbol, platform mask, TYPE_MACRO(args)}`; the 2010 shape
//! ends in a bare switch instead of a macro. Entries are compared between commits, so every
//! stored text is whitespace-normalised and comment-free.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::flag_descriptions::{char_def, decode_literals};
use super::preprocessor::{Dialect, PpLine, code_text, directive, scan_full};
use super::static_h::Scanner;
use super::{Collect, finish, warn};
use crate::model::{ParseOutput, Variant};

/// Variants per entry that contains `#if`s itself.
const MAX_BRANCHES: usize = 8;

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Splits at top-level commas. Fields are comment-free, collapse whitespace to one space and
/// drop it next to brackets, commas and `::`, so that reflowing never changes them.
fn split_fields(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::with_capacity(64);
    let mut depth = 0usize;
    let mut space = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = s[i..].find('\n').map_or(b.len(), |n| i + n);
                space = true;
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = s[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                space = true;
                continue;
            }
            _ if c.is_ascii_whitespace() => {
                space = true;
                i += 1;
                continue;
            }
            // The end of the entry, when the text is a rebuilt branch.
            b')' | b']' | b'}' if depth == 0 => break,
            b',' if depth == 0 => {
                out.push(String::from_utf8_lossy(&cur).into_owned());
                cur.clear();
                space = false;
                i += 1;
                continue;
            }
            _ => {}
        }
        if space && let Some(&last) = cur.last() {
            let after_colons = last == b':' && cur.len() >= 2 && cur[cur.len() - 2] == b':';
            let before_colons = c == b':' && b.get(i + 1) == Some(&b':');
            if !matches!(last, b'(' | b'[' | b'{')
                && !matches!(c, b')' | b']' | b'}' | b',')
                && !after_colons
                && !before_colons
            {
                cur.push(b' ');
            }
        }
        space = false;
        match c {
            b'"' | b'\'' => {
                let mut j = i + 1;
                while j < b.len() && b[j] != c && (c == b'"' || b[j] != b'\n') {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let j = (j + 1).min(b.len());
                cur.extend_from_slice(&b[i..j]);
                i = j;
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' => space = true,
            _ => {}
        }
        cur.push(c);
        i += 1;
    }
    if !cur.is_empty() {
        out.push(String::from_utf8_lossy(&cur).into_owned());
    }
    out
}

fn arg_keys(mac: &str) -> &'static [&'static str] {
    match mac {
        "FEATURE_VALUE_TYPE" => &["feature"],
        "FEATURE_WITH_PARAMS_VALUE_TYPE" | "PLATFORM_FEATURE_WITH_PARAMS_VALUE_TYPE" => {
            &["feature", "variations", "trial"]
        }
        "MULTI_VALUE_TYPE" => &["choices"],
        "SINGLE_VALUE_TYPE" | "SINGLE_DISABLE_VALUE_TYPE" => &["switch"],
        "SINGLE_VALUE_TYPE_AND_VALUE"
        | "SINGLE_DISABLE_VALUE_TYPE_AND_VALUE"
        | "ORIGIN_LIST_VALUE_TYPE"
        | "STRING_VALUE_TYPE" => &["switch", "switch_value"],
        "ENABLE_DISABLE_VALUE_TYPE" => &["enable_switch", "disable_switch"],
        "ENABLE_DISABLE_VALUE_TYPE_AND_VALUE" => &[
            "enable_switch",
            "enable_switch_value",
            "disable_switch",
            "disable_switch_value",
        ],
        _ => &[],
    }
}

/// A whole-literal argument is stored decoded, anything else as normalised text.
fn arg_text(arg: &str) -> String {
    decode_literals(arg).unwrap_or_else(|| arg.to_string())
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.bytes().all(is_ident_byte)
}

fn is_symbol(s: &str) -> bool {
    s.split("::").all(is_ident)
}

/// `flag_descriptions::kFooName` to `kFooName`. Other namespaces (`foo::flag_descriptions::kX`)
/// stay qualified, as the symbol is defined elsewhere than in `chrome/browser`.
fn doc_symbol(f: &str) -> Option<String> {
    let s = f.strip_prefix("::").unwrap_or(f);
    let s = s.strip_prefix("flag_descriptions::").unwrap_or(s);
    is_symbol(s).then(|| s.to_string())
}

struct Parsed {
    name: String,
    /// The name is a symbol to resolve, not a literal.
    symbolic: bool,
    mask: String,
    ty: String,
    meta: BTreeMap<String, String>,
    refs: Option<(String, String)>,
}

fn interpret(fields: &[String]) -> Result<Parsed, String> {
    if fields.len() < 5 {
        return Err(format!("entry with {} fields", fields.len()));
    }
    let (name, symbolic) = match decode_literals(&fields[0]) {
        Some(n) if !n.is_empty() => (n, false),
        Some(_) => return Err("empty flag name".to_string()),
        None if is_symbol(&fields[0]) => (fields[0].clone(), true),
        None => return Err(format!("unsupported flag name `{}`", fields[0])),
    };
    let mut masks: Vec<&str> = fields[3].split('|').map(str::trim).collect();
    masks.sort_unstable();
    let mask = masks.join(" | ");

    let mut meta = BTreeMap::new();
    let ty_field = &fields[4];
    let call = ty_field
        .find('(')
        .filter(|&p| is_ident(&ty_field[..p]) && ty_field.ends_with(')'));
    let ty = if let Some(p) = call {
        let mac = &ty_field[..p];
        let args = split_fields(&ty_field[p + 1..ty_field.len() - 1]);
        let keys = arg_keys(mac);
        for (n, arg) in args.iter().enumerate() {
            let value = arg_text(arg);
            if value.is_empty() {
                continue;
            }
            let key = keys
                .get(n)
                .map_or_else(|| format!("arg{n}"), |k| (*k).to_string());
            meta.insert(key, value);
        }
        mac.to_string()
    } else {
        let value = arg_text(ty_field);
        if !value.is_empty() {
            meta.insert("switch".to_string(), value);
        }
        "SINGLE_VALUE_TYPE".to_string()
    };
    let refs = doc_symbol(&fields[1]).zip(doc_symbol(&fields[2]));
    Ok(Parsed {
        name,
        symbolic,
        mask,
        ty,
        meta,
        refs,
    })
}

struct Pending {
    parsed: Parsed,
    when: Option<String>,
    line: u32,
}

/// Whether a line under `line_when` belongs to the branch `branch`.
fn covers(line_when: Option<&str>, branch: &str) -> bool {
    line_when.is_none_or(|w| {
        w == branch
            || branch
                .strip_prefix(w)
                .is_some_and(|r| r.starts_with(" && "))
    })
}

fn live(l: &PpLine<'_>) -> bool {
    if l.is_directive {
        return false;
    }
    let t = l.text.trim_start();
    !t.is_empty() && !t.starts_with("//") && !t.starts_with("/*") && !t.starts_with('*')
}

/// `(when, inner text)` per branch of an entry with `#if`s inside it, `None` if there are none.
fn branches(
    code: &str,
    lines: &[PpLine<'_>],
    start: usize,
    (first, last): (usize, usize),
) -> Option<Vec<(Option<String>, String)>> {
    if first == 0 || last > lines.len() {
        return None;
    }
    let base = lines[first - 1].when.as_deref();
    let mut whens: Vec<&str> = Vec::new();
    for l in &lines[first..last] {
        if live(l)
            && let Some(w) = l.when.as_deref()
            && Some(w) != base
            && !whens.contains(&w)
        {
            whens.push(w);
        }
    }
    let leaves: Vec<&str> = whens
        .iter()
        .copied()
        .filter(|w| {
            !whens
                .iter()
                .any(|o| o.strip_prefix(w).is_some_and(|r| r.starts_with(" && ")))
        })
        .collect();
    if leaves.is_empty() {
        return None;
    }
    let first_col = start - code[..start].rfind('\n').map_or(0, |n| n + 1);
    let mut out = Vec::new();
    for w in leaves {
        let mut buf = String::new();
        for no in first..=last {
            let l = &lines[no - 1];
            if l.is_directive || !(l.when.as_deref() == base || covers(l.when.as_deref(), w)) {
                continue;
            }
            let mut t = l.text;
            if no == first {
                t = t.get(first_col + 1..).unwrap_or("");
            }
            buf.push_str(t);
            buf.push('\n');
        }
        out.push((Some(w.to_string()), buf));
    }
    Some(out)
}

/// An `#if` opened inside a group: `open` is the bracket depth there, `first_end` the depth at
/// the end of its first branch.
struct Frame {
    open: usize,
    first_end: Option<usize>,
}

/// Skips the bracket group starting at `{` and returns the offset and line of its (last)
/// closing bracket. Each branch of an `#if` inside the group is balanced on its own (e.g. both
/// end in `)}`), so a later branch restarts at the depth of the `#if`, and the group ends after
/// the last `#endif` that follows the closing bracket, or where another item starts inside
/// that branch. On return `p` is just after the closing bracket, or where scanning stopped.
/// `None` if the text ends first.
fn skip_group(p: &mut Scanner<'_>, lines: &[PpLine<'_>]) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut frames: Vec<Frame> = Vec::new();
    let mut close = None;
    let mut seen = p.line;
    while p.i < p.b.len() {
        while seen < p.line {
            seen += 1;
            let Some(l) = lines.get(seen - 1).filter(|l| l.is_directive) else {
                continue;
            };
            match directive(l.text, Dialect::C).map(|(cmd, _)| cmd) {
                Some("if" | "ifdef" | "ifndef") => frames.push(Frame {
                    open: depth,
                    first_end: None,
                }),
                Some("elif" | "elifdef" | "elifndef" | "else") => {
                    if let Some(f) = frames.last_mut() {
                        f.first_end.get_or_insert(depth);
                        depth = f.open;
                    }
                }
                Some("endif") => {
                    if let Some(f) = frames.pop()
                        && let Some(d) = f.first_end
                    {
                        depth = d;
                    }
                }
                _ => {}
            }
        }
        if close.is_some() && depth == 0 {
            let c = p.b[p.i];
            let trivia = c.is_ascii_whitespace() || c == b',' || p.b[p.i..].starts_with(b"/");
            if frames.is_empty() || !trivia {
                return close;
            }
        }
        if p.comment() {
            continue;
        }
        match p.b[p.i] {
            b'"' | b'\'' => {
                p.literal();
                continue;
            }
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some((p.i, p.line));
                    if frames.is_empty() {
                        p.i += 1;
                        return close;
                    }
                }
            }
            _ => {}
        }
        p.adv();
    }
    close
}

/// Skips a table item that is not a brace group, up to the next top-level `,` or brace.
fn skip_item(p: &mut Scanner<'_>) {
    let mut depth = 0usize;
    while p.i < p.b.len() {
        if p.comment() {
            continue;
        }
        match p.b[p.i] {
            b'"' | b'\'' => {
                p.literal();
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' | b'{' | b'}' if depth == 0 => return,
            _ => {}
        }
        p.adv();
    }
}

/// At the end of the table's identifier: skips `[..] = {` and returns whether a body starts.
fn table_open(p: &mut Scanner<'_>) -> bool {
    p.skip_trivia();
    if p.b.get(p.i) != Some(&b'[') {
        return false;
    }
    while p.i < p.b.len() && p.b[p.i] != b']' {
        p.adv();
    }
    p.i = (p.i + 1).min(p.b.len());
    p.skip_trivia();
    if p.b.get(p.i) != Some(&b'=') {
        return false;
    }
    p.i += 1;
    p.skip_trivia();
    if p.b.get(p.i) == Some(&b'{') {
        p.i += 1;
        true
    } else {
        false
    }
}

struct Ctx<'a, 'b> {
    code: &'a str,
    lines: &'a [PpLine<'b>],
}

fn read_table(
    p: &mut Scanner<'_>,
    cx: &Ctx<'_, '_>,
    pending: &mut Vec<Pending>,
    warnings: &mut Vec<String>,
) {
    let table_line = p.line;
    loop {
        p.skip_trivia();
        let Some(&c) = p.b.get(p.i) else {
            warn(warnings, format!("line {table_line}: unterminated table"));
            return;
        };
        match c {
            b'}' => {
                p.i += 1;
                return;
            }
            b',' => p.i += 1,
            b'{' => {
                let (start, first) = (p.i, p.line);
                let mut q = Scanner {
                    s: p.s,
                    b: p.b,
                    i: start + 1,
                    line: first,
                };
                q.skip_trivia();
                let name_line = u32::try_from(q.line).unwrap_or(u32::MAX);
                let Some((end, last)) = skip_group(p, cx.lines) else {
                    warn(warnings, format!("line {first}: unterminated entry"));
                    return;
                };
                let parts = if last > first {
                    branches(cx.code, cx.lines, start, (first, last))
                } else {
                    None
                };
                let parts: Vec<(Option<String>, Option<String>)> = match parts {
                    None => {
                        let when = cx.lines.get(first - 1).and_then(|l| l.when.as_deref());
                        vec![(when.map(str::to_string), None)]
                    }
                    Some(mut v) => {
                        if v.len() > MAX_BRANCHES {
                            let msg = format!(
                                "line {first}: {} branches in one entry, keeping the first",
                                v.len()
                            );
                            warn(warnings, msg);
                            v.truncate(1);
                        }
                        v.into_iter().map(|(w, t)| (w, Some(t))).collect()
                    }
                };
                for (when, text) in parts {
                    let inner = text.as_deref().unwrap_or(&cx.code[start + 1..end]);
                    match interpret(&split_fields(inner)) {
                        Ok(parsed) => pending.push(Pending {
                            parsed,
                            when,
                            line: name_line,
                        }),
                        Err(msg) => warn(warnings, format!("line {name_line}: {msg}")),
                    }
                }
            }
            _ => {
                let line = p.line;
                skip_item(p);
                warn(
                    warnings,
                    format!("line {line}: unexpected item in flag table"),
                );
            }
        }
    }
}

pub fn parse_with(text: &str, want_lines: bool) -> ParseOutput {
    let sc = scan_full(text, Dialect::C);
    let mut warnings = sc.warnings;
    let code = code_text(&sc.lines, Dialect::C);
    let cx = Ctx {
        code: &code,
        lines: &sc.lines,
    };
    let mut p = Scanner {
        s: &code,
        b: code.as_bytes(),
        i: 0,
        line: 1,
    };
    let mut defs: HashMap<String, String> = HashMap::new();
    let mut pending = Vec::new();
    let mut tables = 0;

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
        while p.i < p.b.len() && is_ident_byte(p.b[p.i]) {
            p.i += 1;
        }
        match &code[start..p.i] {
            "char" => {
                if let Some((name, value)) = char_def(&mut p) {
                    defs.entry(name).or_insert(value);
                }
            }
            "kFeatureEntries" | "kExperiments" if table_open(&mut p) => {
                tables += 1;
                read_table(&mut p, &cx, &mut pending, &mut warnings);
            }
            _ => {}
        }
    }
    if tables == 0 && !text.trim().is_empty() {
        warn(&mut warnings, "no flag table found".to_string());
    }

    let mut collected = Collect::new();
    let mut doc_refs = BTreeMap::new();
    let mut unresolved = HashSet::new();
    for item in pending {
        let Pending { parsed, when, line } = item;
        let mut name = parsed.name;
        if parsed.symbolic {
            let key = name.rsplit("::").next().unwrap_or(&name);
            match defs.get(key) {
                Some(v) => name = v.clone(),
                None => {
                    if unresolved.insert(name.clone()) {
                        let msg = format!("unresolved symbolic flag name `{name}`");
                        warn(&mut warnings, msg);
                    }
                }
            }
        }
        if let Some(r) = parsed.refs {
            doc_refs.entry(name.clone()).or_insert(r);
        }
        let variant = Variant {
            when,
            value: parsed.mask,
            ty: parsed.ty,
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: parsed.meta,
        };
        collected.entry(name).or_default().push((variant, line));
    }
    let (prefs, lines) = finish(collected, want_lines);
    ParseOutput {
        prefs,
        lines,
        doc_refs,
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

    struct Want {
        name: &'static str,
        when: Option<&'static str>,
        value: &'static str,
        ty: &'static str,
        meta: &'static [(&'static str, &'static str)],
        line: u32,
    }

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
                name: "feature, switch and params entries",
                input: "// table\nconst FeatureEntry kFeatureEntries[] = {\n#include \"chrome/browser/unexpire_flags_gen.inc\"\n    {\"b-flag\", flag_descriptions::kBName,\n     flag_descriptions::kBDescription, kOsDesktop | kOsAndroid,\n     SINGLE_VALUE_TYPE(switches::kB)},\n    {\"a-flag\", flag_descriptions::kAName, flag_descriptions::kADescription, kOsAll,\n     FEATURE_WITH_PARAMS_VALUE_TYPE(\n         features::kA,\n         kAVariations,\n         \"ATrial\")},\n};\n",
                want: &[
                    Want {
                        name: "a-flag",
                        when: None,
                        value: "kOsAll",
                        ty: "FEATURE_WITH_PARAMS_VALUE_TYPE",
                        meta: &[
                            ("feature", "features::kA"),
                            ("trial", "ATrial"),
                            ("variations", "kAVariations"),
                        ],
                        line: 7,
                    },
                    Want {
                        name: "b-flag",
                        when: None,
                        value: "kOsAndroid | kOsDesktop",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[("switch", "switches::kB")],
                        line: 4,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "other macros",
                input: "const FeatureEntry kFeatureEntries[] = {\n  {\"m\", kMName, kMDesc, kOsAll, MULTI_VALUE_TYPE(kMChoices)},\n  {\"e\", kEName, kEDesc, kOsAll, ENABLE_DISABLE_VALUE_TYPE(switches::kOn, switches::kOff)},\n  {\"v\", kVName, kVDesc, kOsAll, ENABLE_DISABLE_VALUE_TYPE_AND_VALUE(s::kX, \"1\", s::kX, \"0\")},\n  {\"s\", kSName, kSDesc, kOsAll, STRING_VALUE_TYPE(switches::kS, \"\")},\n  {\"n\", kNName, kNDesc, kOsAll, NEW_VALUE_TYPE(a, b ? c : d)},\n};\n",
                want: &[
                    Want {
                        name: "e",
                        when: None,
                        value: "kOsAll",
                        ty: "ENABLE_DISABLE_VALUE_TYPE",
                        meta: &[
                            ("disable_switch", "switches::kOff"),
                            ("enable_switch", "switches::kOn"),
                        ],
                        line: 3,
                    },
                    Want {
                        name: "m",
                        when: None,
                        value: "kOsAll",
                        ty: "MULTI_VALUE_TYPE",
                        meta: &[("choices", "kMChoices")],
                        line: 2,
                    },
                    Want {
                        name: "n",
                        when: None,
                        value: "kOsAll",
                        ty: "NEW_VALUE_TYPE",
                        meta: &[("arg0", "a"), ("arg1", "b ? c : d")],
                        line: 6,
                    },
                    Want {
                        name: "s",
                        when: None,
                        value: "kOsAll",
                        ty: "STRING_VALUE_TYPE",
                        meta: &[("switch", "switches::kS")],
                        line: 5,
                    },
                    Want {
                        name: "v",
                        when: None,
                        value: "kOsAll",
                        ty: "ENABLE_DISABLE_VALUE_TYPE_AND_VALUE",
                        meta: &[
                            ("disable_switch", "s::kX"),
                            ("disable_switch_value", "0"),
                            ("enable_switch", "s::kX"),
                            ("enable_switch_value", "1"),
                        ],
                        line: 4,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "same name under #if/#else gives variants",
                input: "const FeatureEntry kFeatureEntries[] = {\n#if BUILDFLAG(IS_WIN)\n    {\"z\", kZName, kZDesc, kOsWin, FEATURE_VALUE_TYPE(features::kZWin)},\n#else\n    {\"z\", kZName, kZDesc, kOsAll, FEATURE_VALUE_TYPE(features::kZ)},\n#endif\n};\n",
                want: &[
                    Want {
                        name: "z",
                        when: Some("!(BUILDFLAG(IS_WIN))"),
                        value: "kOsAll",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kZ")],
                        line: 5,
                    },
                    Want {
                        name: "z",
                        when: Some("BUILDFLAG(IS_WIN)"),
                        value: "kOsWin",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kZWin")],
                        line: 3,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "#if inside an entry expands per branch (2010 bare switch)",
                input: "const Experiment kExperiments[] = {\n  {\n    \"expose-for-tabs\",  // FLAGS:RECORD_UMA\n    IDS_LABS_TABPOSE_NAME,\n    IDS_LABS_TABPOSE_DESCRIPTION,\n    kOsMac,\n#if defined(OS_MACOSX)\n    // The switch exists only on OS X.\n    switches::kEnableExposeForTabs\n#else\n    \"\"\n#endif\n  },\n  {\n    \"vertical-tabs\",\n    IDS_LABS_LEFTTABS_NAME,\n    IDS_LABS_LEFTTABS_DESCRIPTION,\n    kOsWin,\n    switches::kEnableVerticalTabs\n  }\n};\n",
                want: &[
                    Want {
                        name: "expose-for-tabs",
                        when: Some("!defined(OS_MACOSX)"),
                        value: "kOsMac",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[],
                        line: 3,
                    },
                    Want {
                        name: "expose-for-tabs",
                        when: Some("defined(OS_MACOSX)"),
                        value: "kOsMac",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[("switch", "switches::kEnableExposeForTabs")],
                        line: 3,
                    },
                    Want {
                        name: "vertical-tabs",
                        when: None,
                        value: "kOsWin",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[("switch", "switches::kEnableVerticalTabs")],
                        line: 15,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "#if around the platform mask, nested in an outer #if",
                input: "const Experiment kExperiments[] = {\n#if defined(A)\n  {\"c\", IDS_C_NAME, IDS_C_DESC,\n#if !defined(B)\n   kOsWin,\n#else\n   0,\n#endif\n   SINGLE_VALUE_TYPE(switches::kC)},\n#endif\n};\n",
                want: &[
                    Want {
                        name: "c",
                        when: Some("defined(A) && !defined(B)"),
                        value: "kOsWin",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[("switch", "switches::kC")],
                        line: 3,
                    },
                    Want {
                        name: "c",
                        when: Some("defined(A) && defined(B)"),
                        value: "0",
                        ty: "SINGLE_VALUE_TYPE",
                        meta: &[("switch", "switches::kC")],
                        line: 3,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "each #if branch closes the entry",
                input: "const FeatureEntry kFeatureEntries[] = {\n    {\"t\", kTName, kTDesc, kOsAndroid,\n#if BUILDFLAG(IS_DESKTOP)\n     FEATURE_VALUE_TYPE(features::kTDesktop)},\n#else\n     FEATURE_VALUE_TYPE(features::kT)},\n#endif\n\n    {\"u\", kUName, kUDesc, kOsAll, FEATURE_VALUE_TYPE(features::kU)},\n};\n",
                want: &[
                    Want {
                        name: "t",
                        when: Some("!(BUILDFLAG(IS_DESKTOP))"),
                        value: "kOsAndroid",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kT")],
                        line: 2,
                    },
                    Want {
                        name: "t",
                        when: Some("BUILDFLAG(IS_DESKTOP)"),
                        value: "kOsAndroid",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kTDesktop")],
                        line: 2,
                    },
                    Want {
                        name: "u",
                        when: None,
                        value: "kOsAll",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kU")],
                        line: 9,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "another entry follows inside the last #if branch",
                input: "const FeatureEntry kFeatureEntries[] = {\n    {\"o\", kOName, kODesc, kOsAura,\n#if defined(OS_ANDROID)\n     FEATURE_WITH_PARAMS_VALUE_TYPE(features::kO, kOVars, \"T\")},\n#else\n     FEATURE_VALUE_TYPE(features::kO)},\n    {\"p\", kPName, kPDesc, kOsAura, MULTI_VALUE_TYPE(kPChoices)},\n#endif\n};\n",
                want: &[
                    Want {
                        name: "o",
                        when: Some("!defined(OS_ANDROID)"),
                        value: "kOsAura",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kO")],
                        line: 2,
                    },
                    Want {
                        name: "o",
                        when: Some("defined(OS_ANDROID)"),
                        value: "kOsAura",
                        ty: "FEATURE_WITH_PARAMS_VALUE_TYPE",
                        meta: &[
                            ("feature", "features::kO"),
                            ("trial", "T"),
                            ("variations", "kOVars"),
                        ],
                        line: 2,
                    },
                    Want {
                        name: "p",
                        when: Some("!defined(OS_ANDROID)"),
                        value: "kOsAura",
                        ty: "MULTI_VALUE_TYPE",
                        meta: &[("choices", "kPChoices")],
                        line: 7,
                    },
                ],
                warnings: 0,
            },
            Case {
                name: "symbolic names resolve through char definitions",
                input: "constexpr char kEnableVulkanInternalName[] =\n    \"enable\" \"-vulkan\";\nconst char kOther[] = \"other-flag\";\nconst FeatureEntry kFeatureEntries[] = {\n    {kEnableVulkanInternalName, kVName, kVDesc, kOsAll, FEATURE_VALUE_TYPE(features::kV)},\n    {about_flags::kOther, kOName, kODesc, kOsAll, FEATURE_VALUE_TYPE(features::kO)},\n    {switches::kMissing, kMName, kMDesc, kOsAll, MULTI_VALUE_TYPE(kMChoices)},\n};\n",
                want: &[
                    Want {
                        name: "enable-vulkan",
                        when: None,
                        value: "kOsAll",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kV")],
                        line: 5,
                    },
                    Want {
                        name: "other-flag",
                        when: None,
                        value: "kOsAll",
                        ty: "FEATURE_VALUE_TYPE",
                        meta: &[("feature", "features::kO")],
                        line: 6,
                    },
                    Want {
                        name: "switches::kMissing",
                        when: None,
                        value: "kOsAll",
                        ty: "MULTI_VALUE_TYPE",
                        meta: &[("choices", "kMChoices")],
                        line: 7,
                    },
                ],
                warnings: 1,
            },
            Case {
                name: "adjacent literal names, comments, escapes",
                input: "const FeatureEntry kFeatureEntries[] = {\n  {\"ab\"\n   \"c\\\"d\", /* x, y */ kNName, kNDesc, kOsAll, // trailing, comma\n   SINGLE_VALUE_TYPE(switches::kN)},\n};\n",
                want: &[Want {
                    name: "abc\"d",
                    when: None,
                    value: "kOsAll",
                    ty: "SINGLE_VALUE_TYPE",
                    meta: &[("switch", "switches::kN")],
                    line: 2,
                }],
                warnings: 0,
            },
            Case {
                name: "entries outside the table and truncated entries",
                input: "const FeatureEntry kOther[] = {{\"x\", 1, 2, 3, 4}};\nconst FeatureEntry kFeatureEntries[] = {\n  {\"short\", kN, kD},\n  {\"ok\", kN, kD, kOsAll, FEATURE_VALUE_TYPE(features::kOk)},\n};\nint f() { return kFeatureEntries[0]; }\n",
                want: &[Want {
                    name: "ok",
                    when: None,
                    value: "kOsAll",
                    ty: "FEATURE_VALUE_TYPE",
                    meta: &[("feature", "features::kOk")],
                    line: 4,
                }],
                warnings: 1,
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let mut got = Vec::new();
            for (name, variants) in &out.prefs {
                for (v, l) in variants.iter().zip(&out.lines[name]) {
                    got.push((
                        name.clone(),
                        v.when.clone(),
                        v.value.clone(),
                        v.ty.clone(),
                        v.meta.clone(),
                        *l,
                    ));
                    assert!(v.kind.is_none() && !v.locked && !v.sticky && v.mirror.is_none());
                }
            }
            let want: Vec<_> = c
                .want
                .iter()
                .map(|w| {
                    (
                        w.name.to_string(),
                        w.when.map(str::to_string),
                        w.value.to_string(),
                        w.ty.to_string(),
                        w.meta
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect::<BTreeMap<_, _>>(),
                        w.line,
                    )
                })
                .collect();
            assert_eq!(got, want, "{}", c.name);
            assert_eq!(
                out.warnings.len(),
                c.warnings,
                "{}: {:?}",
                c.name,
                out.warnings
            );
            assert!(out.docs.is_empty(), "{}", c.name);
            assert_eq!(parse_with(c.input, false).prefs, out.prefs, "{}", c.name);
        }
    }

    #[test]
    fn doc_refs() {
        struct Case {
            name: &'static str,
            input: &'static str,
            want: &'static [(&'static str, &'static str, &'static str)],
        }
        let cases = [
            Case {
                name: "namespace prefix is stripped, also across a line break",
                input: "const FeatureEntry kFeatureEntries[] = {\n  {\"a\", flag_descriptions::kAName,\n   flag_descriptions::\n       kADescription, kOsAll, FEATURE_VALUE_TYPE(features::kA)},\n};\n",
                want: &[("a", "kAName", "kADescription")],
            },
            Case {
                name: "resource ids are recorded",
                input: "const Experiment kExperiments[] = {\n  {\"a\", IDS_FLAGS_A_NAME, IDS_FLAGS_A_DESCRIPTION, kOsAll, SINGLE_VALUE_TYPE(switches::kA)},\n};\n",
                want: &[("a", "IDS_FLAGS_A_NAME", "IDS_FLAGS_A_DESCRIPTION")],
            },
            Case {
                name: "other namespaces stay qualified",
                input: "const FeatureEntry kFeatureEntries[] = {\n  {\"a\", cx::flag_descriptions::kAName, cx::flag_descriptions::kADesc, kOsAll, SINGLE_VALUE_TYPE(switches::kA)},\n};\n",
                want: &[(
                    "a",
                    "cx::flag_descriptions::kAName",
                    "cx::flag_descriptions::kADesc",
                )],
            },
            Case {
                name: "non-identifier fields are not recorded",
                input: "const FeatureEntry kFeatureEntries[] = {\n  {\"a\", \"Name\", \"Desc\", kOsAll, SINGLE_VALUE_TYPE(switches::kA)},\n};\n",
                want: &[],
            },
        ];
        for c in cases {
            let out = parse(c.input);
            let got: Vec<_> = out
                .doc_refs
                .iter()
                .map(|(k, (n, d))| (k.as_str(), n.as_str(), d.as_str()))
                .collect();
            assert_eq!(got, c.want, "{}", c.name);
        }
    }

    #[test]
    fn reflow_and_comments_do_not_change_prefs() {
        let base = "const FeatureEntry kFeatureEntries[] = {\n    {\"a\", flag_descriptions::kAName, flag_descriptions::kADescription, kOsAll | kOsAndroid,\n     FEATURE_WITH_PARAMS_VALUE_TYPE(features::kA, kAVariations, \"ATrial\")},\n#if BUILDFLAG(IS_WIN)\n    {\"b\", kBName, kBDesc, kOsWin, MULTI_VALUE_TYPE(kBChoices)},\n#endif\n};\n";
        let variants = [
            "const FeatureEntry kFeatureEntries[] = {\n    {\"a\",\n     flag_descriptions::kAName,\n     flag_descriptions::kADescription,\n     kOsAndroid | kOsAll,\n     FEATURE_WITH_PARAMS_VALUE_TYPE(\n         features::kA,\n         kAVariations,\n         \"ATrial\")},\n\n\n#if BUILDFLAG(IS_WIN)\n    {\"b\", kBName, kBDesc, kOsWin,\n     MULTI_VALUE_TYPE(kBChoices)},\n#endif  // BUILDFLAG(IS_WIN)\n};\n",
            "// moved and commented\nconst FeatureEntry kFeatureEntries[] = {\n#if BUILDFLAG(IS_WIN)\n    {\"b\", kBName, kBDesc, kOsWin, MULTI_VALUE_TYPE(kBChoices)},  // note\n#endif\n    {\"a\", flag_descriptions::kAName, flag_descriptions::kADescription,\n     kOsAll | kOsAndroid,\n     /* why */ FEATURE_WITH_PARAMS_VALUE_TYPE( features::kA , kAVariations ,\n     \"ATrial\" ) },\n};\n",
        ];
        let want = parse_with(base, false).prefs;
        assert_eq!(want.len(), 2);
        for v in variants {
            assert_eq!(parse_with(v, false).prefs, want);
        }
        let changed = base.replace("kOsAll | kOsAndroid", "kOsDesktop");
        assert_ne!(parse_with(&changed, false).prefs["a"], want["a"]);
    }

    #[test]
    fn too_many_branches_keep_the_first() {
        let mut s = String::from("const FeatureEntry kFeatureEntries[] = {\n  {\"x\", kN, kD,\n");
        for i in 0..9 {
            let kw = if i == 0 { "#if" } else { "#elif" };
            s.push_str(&format!("{kw} defined(C{i})\n   kOs{i},\n"));
        }
        s.push_str("#endif\n   SINGLE_VALUE_TYPE(switches::kX)},\n};\n");
        let out = parse(&s);
        assert_eq!(out.prefs["x"].len(), 1);
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert_eq!(out.prefs["x"][0].value, "kOs0");
    }

    #[test]
    fn no_table_warns() {
        assert_eq!(parse("int x;\n").warnings, ["no flag table found"]);
        assert!(parse("").warnings.is_empty());
    }
}
