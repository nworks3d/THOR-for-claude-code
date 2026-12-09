use super::*;

/// An entity with two current heads, as a hand-made diverged log gives it.
fn diverged() -> (EventStore, String, String) {
    let mut s = EventStore::in_memory().unwrap();
    let a = s.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first").unwrap();
    let b = s.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "second").unwrap();
    (s, a.this_hash, b.this_hash)
}

#[test]
fn resolve_accepts_the_prefix_history_prints() {
    let (mut s, a, b) = diverged();
    let event = s
        .append_resolve("s", "l", "act", "e1", &a[..12], &[b[..12].to_string()])
        .expect("12-char prefixes of the current heads resolve");
    assert!(event.body.contains(&a) && event.body.contains(&b), "the body records full hashes: {}", event.body);
    let heads = crate::cas::compute_head_sets(&s.get_events_by_entity("e1").unwrap());
    assert_eq!(heads["e1"].heads.len(), 1);
    assert!(heads["e1"].heads.contains(&a));
}

#[test]
fn resolve_still_accepts_full_hashes() {
    let (mut s, a, b) = diverged();
    s.append_resolve("s", "l", "act", "e1", &a, &[b]).unwrap();
}

#[test]
fn resolve_refuses_an_unknown_prefix_and_lists_the_heads() {
    let (mut s, a, b) = diverged();
    let before = s.get_all_events().unwrap().len();
    let err = s.append_resolve("s", "l", "act", "e1", "deadbeef0000", std::slice::from_ref(&b)).unwrap_err().to_string();
    assert!(err.contains("matches no current head"), "{err}");
    assert!(err.contains(&a[..12]) && err.contains(&b[..12]), "heads listed by 12-char prefix: {err}");
    assert_eq!(s.get_all_events().unwrap().len(), before, "nothing written");
}

#[test]
fn resolve_refuses_an_ambiguous_prefix() {
    // Hashes are not ours to choose, so make heads that share a prefix by
    // looking for two creates whose hashes start alike on 8 hex characters is
    // impractical; test the expansion directly with a crafted head set.
    let heads: std::collections::HashSet<String> =
        ["abcdef012345aaaa".to_string(), "abcdef012345bbbb".to_string()].into_iter().collect();
    let err = crate::cas::expand_head_cites(&heads, "abcdef01", &["abcdef012345bbbb".to_string()]).unwrap_err();
    assert!(err.contains("more than one current head"), "{err}");
    assert!(err.contains("abcdef012345"), "{err}");
    let ok = crate::cas::expand_head_cites(&heads, "abcdef012345a", &["abcdef012345b".to_string()]).unwrap();
    assert_eq!(ok, ("abcdef012345aaaa".to_string(), vec!["abcdef012345bbbb".to_string()]));
}

#[test]
fn a_prefix_shorter_than_eight_is_not_expanded() {
    let (mut s, a, b) = diverged();
    let err = s.append_resolve("s", "l", "act", "e1", &a[..7], &[b]).unwrap_err().to_string();
    assert!(err.contains("keep_rev is not a current head"), "{err}");
}
