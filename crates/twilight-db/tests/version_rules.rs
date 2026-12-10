//! Captured from the actual Electron version manager with two homonymous releases.
//! IDs in the fixture are renamed only to make durable reference comparisons reproducible.
use serde::Deserialize;
use serde_json::Value;
use twilight_db::version_rules::{Domain, Graph, Operation as Op, Scope};

#[derive(Deserialize)]
struct Step {
    op: Op,
    keys: Vec<String>,
    label: String,
    after: Vec<Value>,
}
#[test]
fn native_previews_match_all_eight_persisted_electron_edits() {
    let steps: Vec<Step> =
        serde_json::from_str(include_str!("fixtures/version_editor_reference.json")).unwrap();
    let mut ids = ["first", "reissue", "family", "split"].into_iter();
    let mut graph = Graph::default();
    let mut start = String::new();
    for step in steps {
        let next = graph
            .preview(Scope::Albums, step.op, &step.keys, &step.label, || {
                ids.next().unwrap().to_owned()
            })
            .unwrap();
        if step.op == Op::Label {
            start = step.keys[0].clone();
            assert!(graph.albums.versions.is_empty());
        }
        let mut expected = Domain::default();
        for row in step.after {
            if row.get("sources").is_some() {
                expected.versions.push(serde_json::from_value(row).unwrap())
            } else {
                expected.families.push(serde_json::from_value(row).unwrap())
            }
        }
        let mut actual = next.albums.clone();
        expected.versions.sort_by_key(|v| v.id.clone());
        actual.versions.sort_by_key(|v| v.id.clone());
        assert_eq!(actual, expected, "operation {:?}", step.op);
        assert_eq!(next.tracks, Domain::default());
        if matches!(step.op, Op::PreferVersion | Op::PreferSource) {
            assert_eq!(next.albums.preferred(&start).unwrap(), step.keys[0]);
        }
        graph = next;
    }
    assert_eq!(graph, Graph::default());
    assert!(ids.next().is_none());
}
#[test]
fn cross_family_merge_retains_first_family_and_requires_an_unambiguous_preferred_source() {
    let mut g = Graph::default();
    let mut id = 0;
    let mut edit = |g: &Graph, op, keys: &[&str]| {
        g.preview(
            Scope::Tracks,
            op,
            &keys.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "",
            || {
                id += 1;
                id.to_string()
            },
        )
        .unwrap()
    };
    for (op, keys) in [
        (Op::Family, &["a", "b"][..]),
        (Op::Family, &["c", "d"][..]),
        (Op::Sources, &["a", "c"][..]),
        (Op::PreferVersion, &["a"][..]),
    ] {
        g = edit(&g, op, keys);
    }
    assert_eq!(g.tracks.families.len(), 1);
    assert_eq!(g.tracks.families[0].versions.len(), 3);
    assert!(g.tracks.preferred("d").is_err());
    g = edit(&g, Op::PreferSource, &["c"]);
    assert_eq!(g.tracks.preferred("d").unwrap(), "c");
    assert_eq!(g.tracks.preferred("unknown").unwrap(), "unknown");
}
#[test]
fn invalid_previews_leave_source_graph_untouched_and_count_utf16_units() {
    let g = Graph::default();
    for (op, k, label) in [
        (Op::Family, vec!["a", "a"], "ok".into()),
        (Op::Label, vec!["a"], "😀".repeat(51)),
        (Op::PreferVersion, vec!["a"], String::new()),
        (Op::Label, vec!["a"], "\u{feff}".into()),
    ] {
        assert!(
            g.preview(
                Scope::Albums,
                op,
                &k.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                &label,
                || "id".into()
            )
            .is_err()
        );
    }
    assert_eq!(g, Graph::default());
}
