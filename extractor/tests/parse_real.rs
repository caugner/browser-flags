//! Runs the parsers against a real Firefox checkout. Skipped unless `FIREFOX_REPO` is set.
//! Set `PARSE_REAL_VERBOSE=1` (with `--nocapture`) to print warning statistics.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;
use std::time::Instant;

use browser_flags::model::Format;
use browser_flags::parse::{parse, parse_with_lines};
use regex::Regex;

const PINNED: &str = "d1313403a14814ffd4a0b1625b65ab6abd27d558";
const YAML: &str = "modules/libpref/init/StaticPrefList.yaml";
const ALL_JS: &str = "modules/libpref/init/all.js";
const FIREFOX_JS: &str = "browser/app/profile/firefox.js";

fn repo() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("FIREFOX_REPO")?);
    // Bare repositories have no `.git` entry.
    (p.join(".git").exists() || p.join("HEAD").exists()).then_some(p)
}

fn git(repo: &PathBuf, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git runs");
    out.status.success().then_some(out.stdout)
}

fn blob(repo: &PathBuf, rev: &str, path: &str) -> Option<String> {
    let bytes = git(repo, &["cat-file", "blob", &format!("{rev}:{path}")])?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn names(re: &str, text: &str) -> BTreeSet<String> {
    let re = Regex::new(re).unwrap();
    re.captures_iter(text).map(|c| c[1].to_string()).collect()
}

/// Names the build would see: every `- name:` line (conditional or not).
fn independent_yaml_names(text: &str) -> BTreeSet<String> {
    names(r"(?m)^[ \t]*-[ \t]+name:[ \t]*(\S+)", text)
}

/// Pref names in `pref("name"` form at the start of a line, in either quote style.
fn independent_js_names(text: &str) -> BTreeSet<String> {
    names(
        r#"(?m)^[ \t]*(?:sticky_pref|pref|lockPref|localDefPref|user_pref|defaultPref|config)\([ \t\r\n]*["']([^"']+)["']"#,
        text,
    )
}

#[test]
fn head_static_yaml() {
    let Some(repo) = repo() else { return };
    let text = blob(&repo, PINNED, YAML).expect("pinned yaml exists");
    let out = parse(Format::StaticYaml, &text);
    let expected = independent_yaml_names(&text);
    assert_eq!(out.prefs.keys().cloned().collect::<BTreeSet<_>>(), expected);
    // 3,011 `- name:` lines, all unique, at the pinned revision.
    assert_eq!(out.prefs.len(), 3011);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.prefs
            .values()
            .all(|vs| vs.iter().all(|v| !v.ty.is_empty()))
    );
}

#[test]
fn head_js_files() {
    let Some(repo) = repo() else { return };
    for path in [ALL_JS, FIREFOX_JS] {
        let text = blob(&repo, PINNED, path).expect("pinned file exists");
        let out = parse(Format::PrefsJs, &text);
        let expected = independent_js_names(&text);
        let got: BTreeSet<String> = out.prefs.keys().cloned().collect();
        assert_eq!(
            got,
            expected,
            "{path}: only parsed {:?}, only regex {:?}",
            got.difference(&expected).take(10).collect::<Vec<_>>(),
            expected.difference(&got).take(10).collect::<Vec<_>>()
        );
        assert!(out.warnings.is_empty(), "{path}: {:?}", out.warnings);
        eprintln!("{path}: {} unique names", got.len());
    }
}

#[test]
fn head_webgpu_has_conditional_variants() {
    let Some(repo) = repo() else { return };
    let text = blob(&repo, PINNED, YAML).expect("pinned yaml exists");
    let out = parse(Format::StaticYaml, &text);
    let vs = &out.prefs["dom.webgpu.enabled"];
    let cond = "defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)";
    assert_eq!(vs.len(), 2, "{vs:?}");
    let on = vs.iter().find(|v| v.when.as_deref() == Some(cond)).unwrap();
    assert_eq!(on.value, "true");
    let off = vs
        .iter()
        .find(|v| v.when.as_deref() == Some(&format!("!({cond})")))
        .unwrap();
    assert_eq!(off.value, "@IS_NIGHTLY_BUILD@");
    assert_eq!(on.ty, "RelaxedAtomicBool");
    assert_eq!(on.mirror.as_deref(), Some("always"));
}

/// Whether the 1-based `line` of `src` is where `flag` is defined in a file of `format`.
fn defines_at(format: Format, src: &[&str], line: usize, flag: &str) -> bool {
    let at = src[line - 1];
    let quoted = |l: &str| l.contains(&format!("\"{flag}\"")) || l.contains(&format!("'{flag}'"));
    match format {
        // Some entries have irregular spacing (`-   name:`).
        Format::StaticYaml => {
            at.split_whitespace().collect::<Vec<_>>().join(" ") == format!("- name: {flag}")
        }
        Format::PrefsJs => {
            quoted(at) || (at.contains("pref(") && src.get(line).is_some_and(|n| quoted(n)))
        }
        Format::LookAndFeelCpp => at.contains(&format!("\"{flag}\"")),
        Format::StaticH
        | Format::BlinkJson5
        | Format::BlinkIn
        | Format::AboutFlagsCc
        | Format::FlagMetadataJson
        | Format::FlagListJson => unreachable!(),
    }
}

#[test]
fn definition_lines_point_at_the_pref() {
    struct Case {
        label: &'static str,
        format: Format,
        rev: &'static str,
        path: &'static str,
    }
    let Some(repo) = repo() else { return };
    let mut cases = Vec::new();
    for rev in [PINNED, "origin/main"] {
        for (label, format, path) in [
            ("yaml", Format::StaticYaml, YAML),
            ("all.js", Format::PrefsJs, ALL_JS),
            ("firefox.js", Format::PrefsJs, FIREFOX_JS),
            ("lookandfeel", Format::LookAndFeelCpp, LAF_PATHS[0]),
        ] {
            cases.push(Case {
                label,
                format,
                rev,
                path,
            });
        }
    }
    for c in cases {
        let Some(text) = blob(&repo, c.rev, c.path) else {
            continue;
        };
        let src: Vec<&str> = text.lines().collect();
        let out = parse_with_lines(c.format, &text);
        let what = format!("{} at {}", c.label, c.rev);
        assert!(!out.prefs.is_empty(), "{what}");
        assert_eq!(out.lines.len(), out.prefs.len(), "{what}");
        for (name, lines) in &out.lines {
            assert_eq!(lines.len(), out.prefs[name].len(), "{what}: {name}");
            for &n in lines {
                assert!(
                    defines_at(c.format, &src, n as usize, name),
                    "{what}:{n}: `{name}` is not defined on `{}`",
                    src[n as usize - 1]
                );
            }
        }
    }
}

#[test]
fn head_yaml_parse_is_fast() {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(repo) = repo() else { return };
    let text = blob(&repo, PINNED, YAML).expect("pinned yaml exists");
    parse(Format::StaticYaml, &text);
    let runs = 20;
    let start = Instant::now();
    for _ in 0..runs {
        std::hint::black_box(parse(Format::StaticYaml, &text));
    }
    let each = start.elapsed() / runs;
    eprintln!("yaml parse: {each:?} per run");
    assert!(each.as_millis() < 50, "{each:?}");
}

/// Samples per file; raise with `PARSE_REAL_SAMPLES` for a deeper (slower) run.
fn samples() -> usize {
    std::env::var("PARSE_REAL_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40)
}

/// Every `n`th commit of the history of `path`, always including the oldest and the newest.
fn sample(repo: &PathBuf, path: &str, at_least: usize) -> Vec<String> {
    let log = git(
        repo,
        &["log", "--no-merges", "--format=%H", PINNED, "--", path],
    )
    .expect("git log");
    let shas: Vec<String> = String::from_utf8_lossy(&log)
        .lines()
        .map(str::to_string)
        .collect();
    let step = (shas.len() / (at_least + 10)).max(1);
    let mut out: Vec<String> = shas.iter().step_by(step).cloned().collect();
    if let Some(last) = shas.last()
        && !out.contains(last)
    {
        out.push(last.clone());
    }
    out
}

struct Stats {
    parsed: usize,
    prefs: usize,
    warnings: usize,
    classes: BTreeMap<String, (usize, String)>,
}

fn warning_class(w: &str) -> String {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"line \d+: ").unwrap());
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"`[^`]*`|\{[^}]*\}|"[^"]*""#).unwrap());
    let w = LINE.replace(w, "");
    QUOTED.replace_all(&w, "_").into_owned()
}

fn history(repo: &PathBuf, label: &str, format: Format, paths: &[&str], at_least: usize) -> Stats {
    let mut st = Stats {
        parsed: 0,
        prefs: 0,
        warnings: 0,
        classes: BTreeMap::new(),
    };
    for path in paths {
        for sha in sample(repo, path, at_least / paths.len()) {
            // The file may be deleted in this commit.
            let Some(text) = blob(repo, &sha, path) else {
                continue;
            };
            let fmt = if path.ends_with(".h") {
                Format::StaticH
            } else {
                format
            };
            let out = parse(fmt, &text);
            st.parsed += 1;
            st.prefs += out.prefs.len();
            st.warnings += out.warnings.len();
            for w in &out.warnings {
                let e = st
                    .classes
                    .entry(warning_class(w))
                    .or_insert((0, format!("{} {path}: {w}", &sha[..12])));
                e.0 += 1;
            }
        }
    }
    if std::env::var_os("PARSE_REAL_VERBOSE").is_some() {
        eprintln!(
            "{label}: {} blobs, {} prefs total, {} warnings",
            st.parsed, st.prefs, st.warnings
        );
        for (class, (n, example)) in &st.classes {
            eprintln!("  {n:6} {class}\n         e.g. {example}");
        }
    }
    st
}

fn check(st: &Stats, label: &str, at_least: usize, max_warning_ratio: f64) {
    assert!(st.parsed >= at_least, "{label}: only {} blobs", st.parsed);
    assert!(st.prefs > 0, "{label}: nothing parsed");
    let ratio = st.warnings as f64 / st.prefs as f64;
    assert!(
        ratio <= max_warning_ratio,
        "{label}: {} warnings for {} prefs: {:?}",
        st.warnings,
        st.prefs,
        st.classes
    );
}

#[test]
fn history_all_js() {
    let Some(repo) = repo() else { return };
    let st = history(
        &repo,
        "all.js",
        Format::PrefsJs,
        &[ALL_JS, "modules/libpref/src/init/all.js"],
        samples(),
    );
    check(&st, "all.js", 40, 0.001);
}

#[test]
fn history_firefox_js() {
    let Some(repo) = repo() else { return };
    let st = history(
        &repo,
        "firefox.js",
        Format::PrefsJs,
        &[FIREFOX_JS, "browser/app/profile/firebird.js"],
        samples(),
    );
    check(&st, "firefox.js", 40, 0.001);
}

#[test]
fn history_static_yaml() {
    let Some(repo) = repo() else { return };
    let st = history(&repo, "yaml", Format::StaticYaml, &[YAML], samples());
    check(&st, "yaml", 40, 0.001);
}

#[test]
fn history_static_h() {
    let Some(repo) = repo() else { return };
    let st = history(
        &repo,
        "h",
        Format::StaticH,
        &["modules/libpref/init/StaticPrefList.h"],
        samples(),
    );
    check(&st, "h", 40, 0.001);
}

const LAF_PATHS: [&str; 3] = [
    "widget/nsXPLookAndFeel.cpp",
    "widget/xpwidgets/nsXPLookAndFeel.cpp",
    "widget/src/xpwidgets/nsXPLookAndFeel.cpp",
];

/// `(name, type)` pairs found by a regex over the raw table text, independent of the parser.
fn independent_laf_names(text: &str) -> BTreeSet<(String, String)> {
    static TABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)s(Int|Float|Color|Font)Prefs\s*(\[\w*\])+\s*=\s*\{(.*?)\}\s*;").unwrap()
    });
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]+)""#).unwrap());
    let mut out = BTreeSet::new();
    for t in TABLE.captures_iter(text) {
        let ty = t[1].to_lowercase();
        for n in NAME.captures_iter(&t[3]) {
            out.insert((n[1].to_string(), ty.clone()));
        }
    }
    out
}

fn laf_names(text: &str) -> BTreeSet<(String, String)> {
    let out = parse(Format::LookAndFeelCpp, text);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    out.prefs
        .iter()
        .flat_map(|(n, vs)| vs.iter().map(move |v| (n.clone(), v.ty.clone())))
        .collect()
}

fn laf_blob(repo: &PathBuf, rev: &str) -> String {
    LAF_PATHS
        .iter()
        .find_map(|p| blob(repo, rev, p))
        .unwrap_or_else(|| panic!("{rev}: no nsXPLookAndFeel.cpp"))
}

fn count_of(names: &BTreeSet<(String, String)>, ty: &str) -> usize {
    names.iter().filter(|(_, t)| t == ty).count()
}

#[test]
fn head_lookandfeel() {
    let Some(repo) = repo() else { return };
    let text = blob(&repo, PINNED, LAF_PATHS[0]).expect("pinned file exists");
    let got = laf_names(&text);
    assert_eq!(got, independent_laf_names(&text));
    let counts: Vec<usize> = ["int", "float", "color", "font"]
        .iter()
        .map(|t| count_of(&got, t))
        .collect();
    assert_eq!(counts, [70, 5, 103, 10]);
}

#[test]
fn history_lookandfeel() {
    let Some(repo) = repo() else { return };
    let mut all = BTreeSet::new();
    let mut revisions = 0;
    for path in LAF_PATHS {
        for sha in sample(&repo, path, samples() / LAF_PATHS.len()) {
            let Some(text) = blob(&repo, &sha, path) else {
                continue;
            };
            let got = laf_names(&text);
            assert_eq!(got, independent_laf_names(&text), "{} {path}", &sha[..12]);
            assert!(
                got.len() >= 20,
                "{} {path}: {} names",
                &sha[..12],
                got.len()
            );
            all.extend(got.into_iter().map(|(n, _)| n));
            revisions += 1;
        }
    }
    if std::env::var_os("PARSE_REAL_VERBOSE").is_some() {
        eprintln!(
            "lookandfeel: {revisions} revisions, {} distinct names",
            all.len()
        );
    }
    assert!(revisions >= 40, "only {revisions} revisions");
}

#[test]
fn lookandfeel_pinned_revisions() {
    let Some(repo) = repo() else { return };
    let has = |rev: &str, name: &str, ty: &str| {
        laf_names(&laf_blob(&repo, rev)).contains(&(name.to_string(), ty.to_string()))
    };

    let first = laf_names(&laf_blob(&repo, "1c0f3bd108d0"));
    assert_eq!(
        (count_of(&first, "int"), count_of(&first, "float")),
        (22, 8)
    );
    assert_eq!(count_of(&first, "color"), 0);

    assert!(has("3e0289c7a6bf", "ui.windowBackground", "color"));
    assert!(has("95ecf8f7a620", "ui.titlebarRadius", "float"));
    assert!(!has("95ecf8f7a620", "ui.titlebarRadius", "int"));
    assert!(has("ba2afe8f455c", "ui.titlebarRadius", "int"));
    assert!(!has("ba2afe8f455c", "ui.titlebarRadius", "float"));
    assert!(has("87eeb156af51^", "accessibility.tabfocus", "int"));
    assert!(!has("87eeb156af51", "accessibility.tabfocus", "int"));
}

mod fixtures {
    use super::*;

    const WEBGPU: &str = "defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64)";

    struct Case {
        name: &'static str,
        file: &'static str,
        format: Format,
        pref: &'static str,
        /// `(when, value, type)` per variant, in canonical order.
        want: &'static [(Option<&'static str>, &'static str, &'static str)],
    }

    fn read(file: &str) -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(file);
        std::fs::read_to_string(path).expect("fixture exists")
    }

    #[test]
    fn real_excerpts() {
        let cases = [
            Case {
                name: "yaml: inner #if around value",
                file: "static-prefs.yaml",
                format: Format::StaticYaml,
                pref: "dom.webgpu.enabled",
                want: &[
                    (
                        Some("!(defined(XP_WIN) || defined(XP_MACOSX) && defined(MOZ_AARCH64))"),
                        "@IS_NIGHTLY_BUILD@",
                        "RelaxedAtomicBool",
                    ),
                    (Some(WEBGPU), "true", "RelaxedAtomicBool"),
                ],
            },
            Case {
                name: "yaml: irregular indent inside #ifdef",
                file: "static-prefs.yaml",
                format: Format::StaticYaml,
                pref: "android.touch_resampling.enabled",
                want: &[(Some("defined(ANDROID)"), "false", "RelaxedAtomicBool")],
            },
            Case {
                name: "yaml: folded block scalar",
                file: "static-prefs.yaml",
                format: Format::StaticYaml,
                pref: "browser.display.use_document_fonts.icon_font_allowlist",
                want: &[(
                    None,
                    "\"Material Icons, Material Icons Extended, Material Icons Outlined, Material Icons Round, Material Icons Sharp, Material Icons Two Tone, Google Material Icons, Google Material Icons Filled, Material Symbols Outlined, Material Symbols Round, Material Symbols Rounded, Material Symbols Sharp, Google Symbols, FontAwesome\"",
                    "String",
                )],
            },
            Case {
                name: "js: #ifdef with indented directives",
                file: "all-excerpt.js",
                format: Format::PrefsJs,
                pref: "media.peerconnection.sdp.parser",
                want: &[
                    (Some("!defined(NIGHTLY_BUILD)"), "\"sipcc\"", "string"),
                    (Some("defined(NIGHTLY_BUILD)"), "\"webrtc-sdp\"", "string"),
                ],
            },
            Case {
                name: "js: #if/#elif/#else chain",
                file: "all-excerpt.js",
                format: Format::PrefsJs,
                pref: "toolkit.asyncshutdown.crash_timeout",
                want: &[
                    (
                        Some(
                            "!defined(MOZ_ASAN) && !defined(MOZ_TSAN) && !defined(MOZ_CODE_COVERAGE)",
                        ),
                        "60000",
                        "int",
                    ),
                    (
                        Some(
                            "!defined(MOZ_ASAN) && !defined(MOZ_TSAN) && defined(MOZ_CODE_COVERAGE)",
                        ),
                        "180000",
                        "int",
                    ),
                    (
                        Some("!defined(MOZ_ASAN) && defined(MOZ_TSAN)"),
                        "360000",
                        "int",
                    ),
                    (Some("defined(MOZ_ASAN)"), "300000", "int"),
                ],
            },
            Case {
                name: "js: pref continued on the next line",
                file: "all-excerpt.js",
                format: Format::PrefsJs,
                pref: "extensions.formautofill.useml.hint.fields",
                want: &[(
                    None,
                    "\"[\\\"email\\\",\\\"tel\\\",\\\"tel-country-code\\\",\\\"street-address\\\",\\\"address-line1\\\",\\\"address-line2\\\",\\\"address-line3\\\",\\\"postal-code\\\",\\\"address-level1\\\",\\\"address-level2\\\",\\\"organization\\\",\\\"country\\\",\\\"name\\\",\\\"given-name\\\",\\\"family-name\\\",\\\"cc-name\\\",\\\"cc-type\\\"]\"",
                    "string",
                )],
            },
            Case {
                name: "js 1998: config",
                file: "all-1998.js",
                format: Format::PrefsJs,
                pref: "timebomb.relative_timebomb_secret_name",
                want: &[(None, "\"general.bproxy_cert_digest\"", "string")],
            },
            Case {
                name: "h 2018: four-argument VARCACHE_PREF",
                file: "static-prefs-2018.h",
                format: Format::StaticH,
                pref: "network.auth.subresource-http-auth-allow",
                want: &[(None, "2", "uint32_t")],
            },
            Case {
                name: "h 2019: PREF_VALUE define",
                file: "static-prefs-2019.h",
                format: Format::StaticH,
                pref: "apz.keyboard.enabled",
                want: &[
                    (Some("!defined(MOZ_WIDGET_ANDROID)"), "true", "bool"),
                    (Some("defined(MOZ_WIDGET_ANDROID)"), "false", "bool"),
                ],
            },
            Case {
                name: "h 2019: build-wide define stays raw like in the yaml",
                file: "static-prefs-2019.h",
                format: Format::StaticH,
                pref: "consoleservice.logcat",
                want: &[(None, "@NOT_IN_RELEASE_OR_BETA_VALUE@", "RelaxedAtomicBool")],
            },
        ];
        for c in cases {
            let out = parse(c.format, &read(c.file));
            assert!(out.warnings.is_empty(), "{}: {:?}", c.name, out.warnings);
            let got: Vec<_> = out.prefs[c.pref]
                .iter()
                .map(|v| (v.when.as_deref(), v.value.as_str(), v.ty.as_str()))
                .collect();
            assert_eq!(got, c.want, "{}", c.name);
        }
    }

    #[test]
    fn fixtures_carry_an_origin_sha() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let sha = Regex::new(r"\b[0-9a-f]{12,40}\b").unwrap();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let header = text.lines().next().unwrap_or("");
            assert!(sha.is_match(header), "{}: {header}", path.display());
        }
    }
}
