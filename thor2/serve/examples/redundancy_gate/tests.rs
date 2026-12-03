use super::*;
use model::item::{Binding, Item, Kind, TargetKind};
use model::store;

// ------------------------------------------------------ content_words

#[test]
fn stopwords_are_removed_regardless_of_case() {
    let words = content_words("The rule is that a gate must never fail silently");
    assert!(!words.contains("the"));
    assert!(!words.contains("The"));
    assert!(!words.contains("is"));
    assert!(!words.contains("that"));
    assert!(!words.contains("a"));
    assert!(!words.contains("must"));
    assert!(words.contains("never"), "\"never\" is content, not a stopword, and must survive");
    assert!(words.contains("rule"));
    assert!(words.contains("gate"));
    assert!(words.contains("fail"));
    assert!(words.contains("silently"));
}

#[test]
fn case_is_preserved_not_folded() {
    let words = content_words("Kind kind KIND");
    assert!(words.contains("Kind"));
    assert!(words.contains("kind"));
    assert!(words.contains("KIND"));
    assert_eq!(words.len(), 3, "three distinct casings must stay three distinct content words");
}

#[test]
fn underscore_stays_inside_a_token_but_hyphen_splits() {
    // "gate-topic-cluster", not "same-topic-cluster": "same" is itself one
    // of this tool's own stopwords (see STOPWORDS, "generic hedges"), so
    // it would be filtered regardless of the hyphen question this test
    // exists to pin - picking a probe word that is also a stopword would
    // test the wrong thing.
    let words = content_words("event_store gate-topic-cluster");
    assert!(words.contains("event_store"), "snake_case must survive as one token");
    assert!(!words.contains("gate-topic-cluster"));
    assert!(words.contains("gate"));
    assert!(words.contains("topic"));
    assert!(words.contains("cluster"));
}

#[test]
fn single_character_tokens_are_dropped() {
    let words = content_words("a b c gate");
    assert!(!words.contains("b"));
    assert!(!words.contains("c"));
    assert!(words.contains("gate"));
}

#[test]
fn punctuation_never_survives_inside_a_token() {
    let words = content_words("model::item::Kind, gate.rs (see README).");
    assert!(words.contains("model"));
    assert!(words.contains("item"));
    assert!(words.contains("Kind"));
    assert!(words.contains("gate"));
    assert!(words.contains("rs"));
    assert!(words.contains("README"));
    assert!(!words.iter().any(|w| w.contains(':') || w.contains('.') || w.contains('(') || w.contains(')')));
}

#[test]
fn repetition_does_not_change_the_word_set() {
    let once = content_words("gate gate gate");
    assert_eq!(once.len(), 1);
}

// -------------------------------------------------------- overlap_fraction

#[test]
fn overlap_fraction_is_shared_over_the_items_own_count() {
    let item: HashSet<String> = ["gate", "fail", "silently"].iter().map(|s| s.to_string()).collect();
    let doc: HashSet<String> = ["gate", "fail", "loudly"].iter().map(|s| s.to_string()).collect();
    assert_eq!(overlap_fraction(&item, &doc), Some(2.0 / 3.0));
}

#[test]
fn overlap_fraction_is_none_for_an_empty_item_word_set() {
    let item: HashSet<String> = HashSet::new();
    let doc: HashSet<String> = ["gate"].iter().map(|s| s.to_string()).collect();
    assert_eq!(overlap_fraction(&item, &doc), None, "0/0 must never be reported as a fabricated 0.0");
}

#[test]
fn overlap_fraction_handles_an_empty_document_as_a_real_zero() {
    let item: HashSet<String> = ["gate"].iter().map(|s| s.to_string()).collect();
    let doc: HashSet<String> = HashSet::new();
    assert_eq!(overlap_fraction(&item, &doc), Some(0.0), "nothing in an empty document is a real answer, not an error");
}

// ---------------------------------------------------------------- median

#[test]
fn median_of_odd_count_is_the_middle_value() {
    assert_eq!(median(vec![0.1, 0.5, 0.9]), Some(0.5));
}

#[test]
fn median_of_even_count_is_the_average_of_the_two_middle_values() {
    assert_eq!(median(vec![0.2, 0.4, 0.6, 0.8]), Some(0.5));
}

#[test]
fn median_of_empty_is_none() {
    assert_eq!(median(vec![]), None);
}

// ------------------------------------------------------------ band_label

#[test]
fn band_boundaries_are_half_open_except_the_last() {
    assert_eq!(band_label(0.0), "0.0-0.2");
    assert_eq!(band_label(0.199), "0.0-0.2");
    assert_eq!(band_label(0.2), "0.2-0.4");
    assert_eq!(band_label(0.79999), "0.6-0.8");
    assert_eq!(band_label(0.8), "0.8-1.0");
    assert_eq!(band_label(1.0), "0.8-1.0");
}

// --------------------------------------------------- filesystem/resolve

#[test]
fn resolve_one_prefers_the_shortest_real_match() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
    std::fs::write(tmp.path().join("gate.rs"), "short match").unwrap();
    std::fs::write(tmp.path().join("a/b/gate.rs"), "long match").unwrap();
    let listing = build_listing(tmp.path());
    let anchor = components("gate.rs");
    let entry = resolve_one(&listing, TargetKind::Path, &anchor).expect("must resolve");
    assert_eq!(entry.components, vec!["gate.rs".to_string()], "the shortest real match must win");
}

#[test]
fn resolve_one_breaks_a_same_length_tie_on_path_text() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("a")).unwrap();
    std::fs::create_dir_all(tmp.path().join("b")).unwrap();
    std::fs::write(tmp.path().join("a/gate.rs"), "one").unwrap();
    std::fs::write(tmp.path().join("b/gate.rs"), "two").unwrap();
    let listing = build_listing(tmp.path());
    let anchor = components("gate.rs");
    let entry = resolve_one(&listing, TargetKind::Path, &anchor).expect("must resolve");
    assert_eq!(
        entry.components,
        vec!["a".to_string(), "gate.rs".to_string()],
        "the lexicographically smaller path must win a same-length tie"
    );
}

#[test]
fn resolve_one_is_none_when_nothing_matches() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("other.rs"), "content").unwrap();
    let listing = build_listing(tmp.path());
    let anchor = components("gate.rs");
    assert!(resolve_one(&listing, TargetKind::Path, &anchor).is_none());
}

// ----------------------------------------------------- document_content

#[test]
fn a_path_documents_content_is_the_files_own_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("doc.md"), "the rule lives here").unwrap();
    let listing = build_listing(tmp.path());
    let entry = resolve_one(&listing, TargetKind::Path, &components("doc.md")).unwrap();
    assert_eq!(document_content(TargetKind::Path, entry), Some("the rule lives here".to_string()));
}

#[test]
fn a_dir_documents_content_is_direct_files_only_never_recursive() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("docs/nested")).unwrap();
    std::fs::write(tmp.path().join("docs/top.md"), "top level content").unwrap();
    std::fs::write(tmp.path().join("docs/nested/deep.md"), "buried content").unwrap();
    let listing = build_listing(tmp.path());
    let entry = resolve_one(&listing, TargetKind::Dir, &components("docs")).unwrap();
    let doc = document_content(TargetKind::Dir, entry).unwrap();
    assert!(doc.contains("top level content"));
    assert!(!doc.contains("buried content"), "a Dir document must never pull in a sub-directory's content");
}

#[test]
fn a_dir_with_no_direct_files_has_no_document() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("empty/nested")).unwrap();
    std::fs::write(tmp.path().join("empty/nested/deep.md"), "buried content").unwrap();
    let listing = build_listing(tmp.path());
    let entry = resolve_one(&listing, TargetKind::Dir, &components("empty")).unwrap();
    assert_eq!(document_content(TargetKind::Dir, entry), None);
}

// --------------------------------------------------------- end to end

#[test]
fn a_declared_rule_scores_against_its_own_anchored_files_real_content() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("STYLE.md"), "never use an em dash in committed prose").unwrap();

    let mut db = EventStore::in_memory().unwrap();
    let item = Item {
        id: "r1".to_string(),
        kind: Kind::Rule,
        text: "never use an em dash".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "STYLE.md".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("an em dash lands in committed prose and survives review".to_string()),
        check: None,
    };
    store::declare(&mut db, "s", "l", "a", &item).unwrap();

    let listing = build_listing(tmp.path());
    let live = live_items(&db).unwrap();
    assert_eq!(live.len(), 1);
    let anchor = components("STYLE.md");
    let entry = resolve_one(&listing, TargetKind::Path, &anchor).expect("STYLE.md must resolve");
    let doc_text = document_content(TargetKind::Path, entry).expect("STYLE.md has content");
    let fraction = overlap_fraction(&content_words(&live[0].item.text), &content_words(&doc_text)).unwrap();
    // item content words: never, use, em, dash (4). All four appear in the
    // document's own text, so this must resolve to a full 1.0 - not a
    // measured value, a fixture built by hand to pin the formula end to
    // end.
    assert_eq!(fraction, 1.0);
}
