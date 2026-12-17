use std::collections::BTreeSet;

use crate::model::{Action, Change, Event, MetaRule, ParsedFile, Variant};

/// How the diff treats one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRules<'a> {
    pub id: &'a str,
    pub move_group: Option<&'static str>,
    pub meta: MetaRule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceDiff {
    pub source: String,
    pub added: Vec<(String, Vec<Variant>)>,
    pub removed: Vec<(String, Vec<Variant>)>,
    /// (name, before, after)
    pub changed: Vec<(String, Vec<Variant>, Vec<Variant>)>,
}

impl SourceDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// Names only in one side are added/removed; names in both with differing variants are
/// `changed` when at least one tracked aspect differs (e.g. `bool` -> `RelaxedAtomicBool` is not).
pub fn diff_source(
    source: &str,
    meta: MetaRule,
    before: &ParsedFile,
    after: &ParsedFile,
) -> SourceDiff {
    let mut diff = SourceDiff {
        source: source.to_string(),
        added: Vec::new(),
        removed: Vec::new(),
        changed: Vec::new(),
    };
    for (name, b) in before {
        match after.get(name) {
            None => diff.removed.push((name.clone(), b.clone())),
            Some(a) if a != b => {
                if !classify_changes(b, a, meta).is_empty() {
                    diff.changed.push((name.clone(), b.clone(), a.clone()));
                }
            }
            Some(_) => {}
        }
    }
    for (name, a) in after {
        if !before.contains_key(name) {
            diff.added.push((name.clone(), a.clone()));
        }
    }
    diff
}

fn coarse_type(ty: &str) -> &str {
    match ty {
        "int32_t" | "uint32_t" | "int" => "int",
        "float" | "AtomicFloat" => "float",
        "String" | "DataMutexString" | "string" => "string",
        t if t.ends_with("Bool") || t == "bool" => "bool",
        t if t.ends_with("Int32") || t.ends_with("Uint32") => "int",
        t => t,
    }
}

fn sorted<T: Ord>(mut v: Vec<T>) -> Vec<T> {
    v.sort();
    v
}

/// Whether a per-variant projection differs. The sets of projected values are compared first,
/// so adding a variant that repeats an existing value is only a condition change. When the
/// conditions are unchanged, a different pairing of conditions and values also counts.
fn differs<T: Ord>(
    before: &[Variant],
    after: &[Variant],
    conditions_equal: bool,
    project: impl Fn(&Variant) -> T,
) -> bool {
    let set = |vs: &[Variant]| vs.iter().map(&project).collect::<BTreeSet<_>>();
    if set(before) != set(after) {
        return true;
    }
    let keyed = |vs: &[Variant]| sorted(vs.iter().map(|v| (v.when.clone(), project(v))).collect());
    conditions_equal && keyed(before) != keyed(after)
}

/// Sorted by `Change` declaration order.
pub fn classify_changes(before: &[Variant], after: &[Variant], meta: MetaRule) -> Vec<Change> {
    let conds = |vs: &[Variant]| vs.iter().map(|v| v.when.clone()).collect::<BTreeSet<_>>();
    let conditions_equal = conds(before) == conds(after);
    let mut changes = Vec::new();
    if !conditions_equal {
        changes.push(Change::Condition);
    }
    if differs(before, after, conditions_equal, |v| v.value.clone()) {
        changes.push(Change::Value);
    }
    if differs(before, after, conditions_equal, |v| {
        coarse_type(&v.ty).to_string()
    }) {
        changes.push(Change::Type);
    }
    // `kind` exists only in prefs-js, so a difference counts only when both sides record it.
    let has = |vs: &[Variant], f: fn(&Variant) -> bool| vs.iter().any(f);
    let both_kind = has(before, |v| v.kind.is_some()) && has(after, |v| v.kind.is_some());
    let track_meta = match meta {
        MetaRule::MirrorGated => {
            has(before, |v| v.mirror.is_some()) && has(after, |v| v.mirror.is_some())
        }
        MetaRule::Always => true,
    };
    if differs(before, after, conditions_equal, |v| {
        (both_kind.then(|| v.kind.clone()), v.locked, v.sticky)
    }) {
        changes.push(Change::Attrs);
    }
    if differs(before, after, conditions_equal, |v| {
        track_meta.then(|| (v.mirror.clone(), v.meta.clone()))
    }) {
        changes.push(Change::Meta);
    }
    changes
}

/// Pairs moves across sources of one commit; `rules` are the sources in registry order. A source
/// not in `rules` sorts last and never pairs. Output is sorted by (flag, source, action).
pub fn combine(commit: &str, diffs: Vec<SourceDiff>, rules: &[SourceRules]) -> Vec<Event> {
    let rank = |source: &str| {
        rules
            .iter()
            .position(|r| r.id == source)
            .unwrap_or(usize::MAX)
    };
    let rule = |source: &str| rules.get(rank(source)).copied();
    let group = |source: &str| rule(source).and_then(|r| r.move_group);
    let meta = |source: &str| rule(source).map_or(MetaRule::MirrorGated, |r| r.meta);
    let mut removals: Vec<(usize, String, String, Vec<Variant>)> = Vec::new();
    let mut additions: Vec<(usize, String, String, Vec<Variant>)> = Vec::new();
    let mut events = Vec::new();

    for diff in diffs {
        let r = rank(&diff.source);
        for (name, v) in diff.removed {
            removals.push((r, diff.source.clone(), name, v));
        }
        for (name, v) in diff.added {
            additions.push((r, diff.source.clone(), name, v));
        }
        for (name, before, after) in diff.changed {
            let changes = classify_changes(&before, &after, meta(&diff.source));
            events.push(Event {
                commit: commit.to_string(),
                flag: name,
                source: diff.source.clone(),
                action: Action::Changed,
                from: None,
                before: Some(before),
                after: Some(after),
                changes: Some(changes),
            });
        }
    }
    removals.sort_by(|a, b| (a.0, &a.2, &a.1).cmp(&(b.0, &b.2, &b.1)));
    additions.sort_by(|a, b| (a.0, &a.2, &a.1).cmp(&(b.0, &b.2, &b.1)));

    // Greedy pairing in registry order: removals by (source, name), each taking the first
    // unpaired addition of the same name in another source of its move group.
    let mut paired = vec![false; additions.len()];
    for (_, from, name, before) in removals {
        let slot = group(&from).and_then(|g| {
            additions.iter().enumerate().position(|(i, a)| {
                !paired[i] && a.2 == name && a.1 != from && group(&a.1) == Some(g)
            })
        });
        match slot {
            Some(i) => {
                paired[i] = true;
                let (_, to, _, after) = &additions[i];
                let changes = classify_changes(&before, after, meta(to));
                events.push(Event {
                    commit: commit.to_string(),
                    flag: name,
                    source: to.clone(),
                    action: Action::Moved,
                    from: Some(from),
                    before: Some(before),
                    after: Some(after.clone()),
                    changes: Some(changes),
                });
            }
            None => events.push(Event {
                commit: commit.to_string(),
                flag: name,
                source: from,
                action: Action::Removed,
                from: None,
                before: Some(before),
                after: None,
                changes: None,
            }),
        }
    }
    for (i, (_, source, name, after)) in additions.into_iter().enumerate() {
        if !paired[i] {
            events.push(Event {
                commit: commit.to_string(),
                flag: name,
                source,
                action: Action::Added,
                from: None,
                before: None,
                after: Some(after),
                changes: None,
            });
        }
    }
    events.sort_by(|a, b| (&a.flag, &a.source, a.action).cmp(&(&b.flag, &b.source, b.action)));
    events
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn v(when: Option<&str>, value: &str, ty: &str) -> Variant {
        Variant {
            when: when.map(String::from),
            value: value.into(),
            ty: ty.into(),
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: BTreeMap::new(),
        }
    }

    fn js(value: &str) -> Variant {
        Variant {
            kind: Some("pref".into()),
            ..v(None, value, "bool")
        }
    }

    fn ys(when: Option<&str>, value: &str, mirror: &str) -> Variant {
        Variant {
            mirror: Some(mirror.into()),
            ..v(when, value, "RelaxedAtomicBool")
        }
    }

    struct ClassifyCase {
        name: &'static str,
        before: Vec<Variant>,
        after: Vec<Variant>,
        want: Vec<Change>,
    }

    #[test]
    fn classify() {
        use Change::*;
        let cases = [
            ClassifyCase {
                name: "identical",
                before: vec![v(None, "true", "bool")],
                after: vec![v(None, "true", "bool")],
                want: vec![],
            },
            ClassifyCase {
                name: "value flip",
                before: vec![v(None, "false", "bool")],
                after: vec![v(None, "true", "bool")],
                want: vec![Value],
            },
            ClassifyCase {
                name: "bool to RelaxedAtomicBool is no type change",
                before: vec![v(None, "true", "bool")],
                after: vec![v(None, "true", "RelaxedAtomicBool")],
                want: vec![],
            },
            ClassifyCase {
                name: "int to string",
                before: vec![v(None, "1", "int32_t")],
                after: vec![v(None, "\"1\"", "String")],
                want: vec![Value, Type],
            },
            ClassifyCase {
                name: "int32_t to RelaxedAtomicUint32 is no type change",
                before: vec![v(None, "1", "int32_t")],
                after: vec![v(None, "1", "RelaxedAtomicUint32")],
                want: vec![],
            },
            ClassifyCase {
                name: "variant with a new condition, same values",
                before: vec![v(None, "true", "bool")],
                after: vec![
                    v(None, "true", "bool"),
                    v(Some("defined(XP_WIN)"), "true", "bool"),
                ],
                want: vec![Condition],
            },
            ClassifyCase {
                name: "condition renamed, same value",
                before: vec![v(Some("defined(A)"), "true", "bool")],
                after: vec![v(Some("defined(B)"), "true", "bool")],
                want: vec![Condition],
            },
            ClassifyCase {
                name: "values swapped between conditions",
                before: vec![
                    v(Some("defined(A)"), "true", "bool"),
                    v(Some("!defined(A)"), "false", "bool"),
                ],
                after: vec![
                    v(Some("defined(A)"), "false", "bool"),
                    v(Some("!defined(A)"), "true", "bool"),
                ],
                want: vec![Value],
            },
            ClassifyCase {
                name: "condition added and value changed",
                before: vec![v(None, "false", "bool")],
                after: vec![
                    v(None, "false", "bool"),
                    v(Some("defined(X)"), "true", "bool"),
                ],
                want: vec![Condition, Value],
            },
            ClassifyCase {
                name: "locked",
                before: vec![js("true")],
                after: vec![Variant {
                    locked: true,
                    ..js("true")
                }],
                want: vec![Attrs],
            },
            ClassifyCase {
                name: "kind",
                before: vec![js("true")],
                after: vec![Variant {
                    kind: Some("sticky_pref".into()),
                    sticky: true,
                    ..js("true")
                }],
                want: vec![Attrs],
            },
            ClassifyCase {
                name: "mirror",
                before: vec![ys(None, "true", "always")],
                after: vec![ys(None, "true", "never")],
                want: vec![Meta],
            },
            ClassifyCase {
                name: "meta map",
                before: vec![ys(None, "true", "always")],
                after: vec![Variant {
                    meta: BTreeMap::from([("rust".to_string(), "true".to_string())]),
                    ..ys(None, "true", "always")
                }],
                want: vec![Meta],
            },
            ClassifyCase {
                name: "prefs-js to static prefs: kind and mirror exist on one side only",
                before: vec![js("true")],
                after: vec![ys(None, "true", "always")],
                want: vec![],
            },
            ClassifyCase {
                name: "static prefs to prefs-js with a meta map",
                before: vec![Variant {
                    meta: BTreeMap::from([("rust".to_string(), "true".to_string())]),
                    ..ys(None, "true", "always")
                }],
                after: vec![js("true")],
                want: vec![],
            },
            ClassifyCase {
                name: "locked counts across formats",
                before: vec![ys(None, "true", "always")],
                after: vec![Variant {
                    locked: true,
                    ..js("true")
                }],
                want: vec![Attrs],
            },
            ClassifyCase {
                name: "sticky counts across formats",
                before: vec![Variant {
                    sticky: true,
                    ..js("true")
                }],
                after: vec![ys(None, "true", "always")],
                want: vec![Attrs],
            },
            ClassifyCase {
                name: "everything, in canonical order",
                before: vec![Variant {
                    kind: Some("pref".into()),
                    mirror: Some("always".into()),
                    ..v(None, "1", "int32_t")
                }],
                after: vec![Variant {
                    when: Some("defined(X)".into()),
                    value: "\"a\"".into(),
                    ty: "String".into(),
                    kind: Some("lockPref".into()),
                    locked: true,
                    sticky: false,
                    mirror: Some("never".into()),
                    meta: BTreeMap::new(),
                }],
                want: vec![Condition, Value, Type, Attrs, Meta],
            },
        ];
        for case in cases {
            assert_eq!(
                classify_changes(&case.before, &case.after, MetaRule::MirrorGated),
                case.want,
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn meta_rule_always_compares_meta_without_mirror() {
        let plain = v(None, "stable", "status");
        let with_meta = Variant {
            meta: BTreeMap::from([("origin_trial_feature_name".to_string(), "X".to_string())]),
            ..plain.clone()
        };
        let cases = [
            (MetaRule::MirrorGated, vec![]),
            (MetaRule::Always, vec![Change::Meta]),
        ];
        for (rule, want) in cases {
            let before = std::slice::from_ref(&plain);
            let after = std::slice::from_ref(&with_meta);
            assert_eq!(classify_changes(before, after, rule), want, "{rule:?}");
        }
    }

    fn file(entries: &[(&str, &str)]) -> ParsedFile {
        entries
            .iter()
            .map(|(n, val)| (n.to_string(), vec![js(val)]))
            .collect()
    }

    #[test]
    fn diff_source_splits_added_removed_changed() {
        let before = file(&[("a", "true"), ("b", "true"), ("c", "true")]);
        let after = file(&[("a", "true"), ("b", "false"), ("d", "true")]);
        let diff = diff_source("all-js", MetaRule::MirrorGated, &before, &after);
        assert_eq!(diff.source, "all-js");
        assert_eq!(diff.removed, vec![("c".to_string(), vec![js("true")])]);
        assert_eq!(diff.added, vec![("d".to_string(), vec![js("true")])]);
        assert_eq!(
            diff.changed,
            vec![("b".to_string(), vec![js("true")], vec![js("false")])]
        );
    }

    #[test]
    fn diff_source_ignores_untracked_differences() {
        let before: ParsedFile = [("a".to_string(), vec![v(None, "true", "bool")])].into();
        let after: ParsedFile =
            [("a".to_string(), vec![v(None, "true", "RelaxedAtomicBool")])].into();
        assert!(diff_source("s", MetaRule::MirrorGated, &before, &after).is_empty());
    }

    // (flag, source, action, from, changes)
    type WantEvent = (
        &'static str,
        &'static str,
        Action,
        Option<&'static str>,
        Option<Vec<Change>>,
    );

    struct CombineCase {
        name: &'static str,
        diffs: Vec<SourceDiff>,
        want: Vec<WantEvent>,
    }

    fn rules(sources: &[(&'static str, Option<&'static str>)]) -> Vec<SourceRules<'static>> {
        sources
            .iter()
            .map(|&(id, move_group)| SourceRules {
                id,
                move_group,
                meta: MetaRule::MirrorGated,
            })
            .collect()
    }

    fn sd(
        source: &str,
        added: &[(&str, &str)],
        removed: &[(&str, &str)],
        changed: &[(&str, &str, &str)],
    ) -> SourceDiff {
        let pairs = |xs: &[(&str, &str)]| {
            xs.iter()
                .map(|(n, val)| (n.to_string(), vec![js(val)]))
                .collect()
        };
        SourceDiff {
            source: source.into(),
            added: pairs(added),
            removed: pairs(removed),
            changed: changed
                .iter()
                .map(|(n, b, a)| (n.to_string(), vec![js(b)], vec![js(a)]))
                .collect(),
        }
    }

    #[test]
    fn combine_pairs_moves() {
        use Action::*;
        let rules = rules(&[
            ("static-prefs", Some("prefs")),
            ("all-js", Some("prefs")),
            ("firefox-js", Some("prefs")),
            ("devtools-js", Some("prefs")),
            ("lookandfeel", None),
            ("blink", Some("blink")),
        ]);
        let cases = [
            CombineCase {
                name: "different move groups do not pair",
                diffs: vec![
                    sd("all-js", &[], &[("x", "true")], &[]),
                    sd("blink", &[("x", "true")], &[], &[]),
                ],
                want: vec![
                    ("x", "all-js", Removed, None, None),
                    ("x", "blink", Added, None, None),
                ],
            },
            CombineCase {
                name: "plain events pass through, sorted by flag",
                diffs: vec![sd(
                    "all-js",
                    &[("z", "true")],
                    &[("m", "true")],
                    &[("a", "true", "false")],
                )],
                want: vec![
                    ("a", "all-js", Changed, None, Some(vec![Change::Value])),
                    ("m", "all-js", Removed, None, None),
                    ("z", "all-js", Added, None, None),
                ],
            },
            CombineCase {
                name: "remove + add of one name is a move",
                diffs: vec![
                    sd("devtools-js", &[], &[("x", "true")], &[]),
                    sd("firefox-js", &[("x", "true")], &[], &[]),
                ],
                want: vec![("x", "firefox-js", Moved, Some("devtools-js"), Some(vec![]))],
            },
            CombineCase {
                name: "move with a value change",
                diffs: vec![
                    sd("firefox-js", &[("x", "false")], &[], &[]),
                    sd("devtools-js", &[], &[("x", "true")], &[]),
                ],
                want: vec![(
                    "x",
                    "firefox-js",
                    Moved,
                    Some("devtools-js"),
                    Some(vec![Change::Value]),
                )],
            },
            CombineCase {
                name: "a copy stays an add",
                diffs: vec![sd("firefox-js", &[("x", "true")], &[], &[])],
                want: vec![("x", "firefox-js", Added, None, None)],
            },
            CombineCase {
                name: "one removal and two additions: first source in registry order pairs",
                diffs: vec![
                    sd("firefox-js", &[("x", "true")], &[], &[]),
                    sd("all-js", &[("x", "true")], &[], &[]),
                    sd("devtools-js", &[], &[("x", "true")], &[]),
                ],
                want: vec![
                    ("x", "all-js", Moved, Some("devtools-js"), Some(vec![])),
                    ("x", "firefox-js", Added, None, None),
                ],
            },
            CombineCase {
                name: "two removals and one addition: first removal in registry order pairs",
                diffs: vec![
                    sd("devtools-js", &[], &[("x", "true")], &[]),
                    sd("all-js", &[], &[("x", "true")], &[]),
                    sd("static-prefs", &[("x", "true")], &[], &[]),
                ],
                want: vec![
                    ("x", "devtools-js", Removed, None, None),
                    ("x", "static-prefs", Moved, Some("all-js"), Some(vec![])),
                ],
            },
            CombineCase {
                name: "rename within a commit stays remove + add",
                diffs: vec![sd("all-js", &[("new", "true")], &[("old", "true")], &[])],
                want: vec![
                    ("new", "all-js", Added, None, None),
                    ("old", "all-js", Removed, None, None),
                ],
            },
            CombineCase {
                name: "removal from android-mobile-js + addition in lookandfeel stays removed + added",
                diffs: vec![
                    sd("devtools-js", &[], &[("x", "true")], &[]),
                    sd("lookandfeel", &[("x", "true")], &[], &[]),
                ],
                want: vec![
                    ("x", "devtools-js", Removed, None, None),
                    ("x", "lookandfeel", Added, None, None),
                ],
            },
            CombineCase {
                name: "removal from lookandfeel + addition elsewhere stays removed + added",
                diffs: vec![
                    sd("lookandfeel", &[], &[("x", "true")], &[]),
                    sd("static-prefs", &[("x", "true")], &[], &[]),
                ],
                want: vec![
                    ("x", "lookandfeel", Removed, None, None),
                    ("x", "static-prefs", Added, None, None),
                ],
            },
            CombineCase {
                name: "all-js -> static-prefs move unaffected by a lookandfeel removal in the same commit",
                diffs: vec![
                    sd("lookandfeel", &[], &[("x", "true")], &[]),
                    sd("all-js", &[], &[("x", "true")], &[]),
                    sd("static-prefs", &[("x", "true")], &[], &[]),
                ],
                want: vec![
                    ("x", "lookandfeel", Removed, None, None),
                    ("x", "static-prefs", Moved, Some("all-js"), Some(vec![])),
                ],
            },
        ];
        for case in cases {
            let events = combine("c", case.diffs, &rules);
            let got: Vec<_> = events
                .iter()
                .map(|e| {
                    (
                        e.flag.as_str(),
                        e.source.as_str(),
                        e.action,
                        e.from.as_deref(),
                        e.changes.clone(),
                    )
                })
                .collect();
            assert_eq!(got, case.want, "{}", case.name);
            assert!(events.iter().all(|e| e.commit == "c"), "{}", case.name);
        }
    }

    #[test]
    fn combine_fills_before_and_after_by_action() {
        let events = combine(
            "c",
            vec![
                sd("devtools-js", &[], &[("x", "true")], &[]),
                sd("firefox-js", &[("x", "false"), ("y", "true")], &[], &[]),
            ],
            &rules(&[
                ("firefox-js", Some("prefs")),
                ("devtools-js", Some("prefs")),
            ]),
        );
        let moved = &events[0];
        assert_eq!(moved.before, Some(vec![js("true")]));
        assert_eq!(moved.after, Some(vec![js("false")]));
        let added = &events[1];
        assert_eq!((added.before.clone(), added.changes.clone()), (None, None));
    }
}
