use super::*;
use model::item::Item;
use model::store;
use std::path::PathBuf;

fn v(fill: f32) -> Vec<f32> {
    vec![fill; DIM]
}

fn report_item(id: &str, kind: Kind, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: (!kind.can_fire()).then(|| "test-project".to_string()),
        tags: vec![],
        expires: if kind == Kind::Report { Some("2027-01-01".to_string()) } else { None },
        key: if kind == Kind::Lookup { Some(format!("{id}-key")) } else { None },
        falsifier: None,
        check: None,
    }
}

// ------------------------------------------------------- VectorStore CRUD

#[test]
fn roundtrip_and_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    assert_eq!(vs.count().unwrap(), 0);
    vs.set_model_id("m1").unwrap();
    assert_eq!(vs.model_id().as_deref(), Some("m1"));

    vs.upsert_batch(&[("a".to_string(), "hash-a".to_string(), v(0.5)), ("b".to_string(), "hash-b".to_string(), v(-0.25))])
        .unwrap();
    assert_eq!(vs.count().unwrap(), 2);

    let got = vs.get_many(&["a".to_string(), "b".to_string(), "missing".to_string()]).unwrap();
    assert_eq!(got.len(), 2, "a missing id is simply absent, not an error");
    assert!((got["a"][0] - 0.5).abs() < 1e-6);
    assert!((got["b"][7] + 0.25).abs() < 1e-6);
}

#[test]
fn rejects_wrong_dim() {
    let dir = tempfile::tempdir().unwrap();
    let mut vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    let bad = vs.upsert_batch(&[("a".to_string(), "h".to_string(), vec![0.1, 0.2, 0.3])]);
    assert!(bad.is_err(), "a wrong-dimension vector must be rejected, not stored");
}

#[test]
fn clear_resets_the_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let mut vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    vs.upsert_batch(&[("a".to_string(), "h".to_string(), v(1.0))]).unwrap();
    vs.clear().unwrap();
    assert_eq!(vs.count().unwrap(), 0);
}

#[test]
fn corrupt_blob_is_skipped_not_misread() {
    let dir = tempfile::tempdir().unwrap();
    let vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    vs.conn.execute("INSERT INTO vec(id,content_hash,v) VALUES('a','h', ?)", params![vec![1u8, 2, 3]]).unwrap();
    let got = vs.get_many(&["a".to_string()]).unwrap();
    assert!(got.is_empty(), "a corrupt blob is skipped, never misread as a real vector");
}

#[test]
fn delete_ids_removes_only_the_named_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    vs.upsert_batch(&[("a".to_string(), "ha".to_string(), v(0.1)), ("b".to_string(), "hb".to_string(), v(0.2))]).unwrap();
    vs.delete_ids(&["a".to_string()]).unwrap();
    assert_eq!(vs.count().unwrap(), 1);
    assert!(vs.get_many(&["a".to_string()]).unwrap().is_empty());
    assert!(!vs.get_many(&["b".to_string()]).unwrap().is_empty());
}

#[test]
fn delete_ids_on_an_absent_id_is_a_no_op_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let vs = VectorStore::open(&dir.path().join("v.db")).unwrap();
    assert!(vs.delete_ids(&["nope".to_string()]).is_ok());
}

// -------------------------------------------------------------- report

#[test]
fn report_on_a_never_built_sidecar_counts_everything_missing() {
    // Named after the defect it prevents: a status check over a sidecar
    // that was never built must say "0 stored, N missing", never crash
    // or silently claim the vectors are fine.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("r1", Kind::Report, "the bbq recipe lives here")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("never-built.db");

    let r = report(&db, &vectors_path).unwrap();
    assert_eq!(r.stored_count, 0);
    assert_eq!(r.live_count, 1);
    assert_eq!(r.missing, 1);
    assert_eq!(r.stale, 0);
    assert_eq!(r.orphaned, 0);
    assert_eq!(r.model_id_stored, None);
    assert!(!r.model_id_matches());
}

#[test]
fn report_recognizes_a_stale_vector_after_the_text_changes() {
    // Named after the exact defect CONTRACT.md calls out: "een
    // verouderde vectorenset wordt herkend in plaats van stil verkeerde
    // antwoorden te geven". A vector stored for the OLD text of a live
    // id must be counted `stale` once the id's current text differs,
    // never silently treated as still valid.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("r1", Kind::Report, "the original wording")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let mut vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(MODEL_ID).unwrap();
        // Stamped with a hash of text that no longer matches what is
        // live now - simulating "embedded before the last revise".
        vs.upsert_batch(&[("r1".to_string(), content_hash("the original wording BEFORE a revise"), v(0.1))]).unwrap();
    }

    let r = report(&db, &vectors_path).unwrap();
    assert_eq!(r.stale, 1, "a hash mismatch against the live text must be counted stale");
    assert_eq!(r.missing, 0);
}

#[test]
fn report_counts_an_orphaned_vector_whose_item_is_no_longer_live() {
    let db = EventStore::in_memory().unwrap(); // nothing declared at all
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let mut vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(MODEL_ID).unwrap();
        vs.upsert_batch(&[("gone".to_string(), content_hash("whatever"), v(0.2))]).unwrap();
    }

    let r = report(&db, &vectors_path).unwrap();
    assert_eq!(r.orphaned, 1, "a vector for an id that is not live must be counted orphaned");
    assert_eq!(r.live_count, 0);
}

#[test]
fn report_flags_a_model_id_mismatch_plainly() {
    let db = EventStore::in_memory().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id("some-other-model@v0").unwrap();
    }
    let r = report(&db, &vectors_path).unwrap();
    assert!(!r.model_id_matches(), "a foreign model_id must never read as matching");
    assert_eq!(r.model_id_stored.as_deref(), Some("some-other-model@v0"));
}

#[test]
fn report_never_counts_a_lookup_item_as_live() {
    // Lookup is excluded from the semantic population the same way
    // `lookup::search` excludes it from text search - a Lookup answers
    // only its own key, never a ranked result.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("l1", Kind::Lookup, "the release checklist lives in RELEASE.md"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let r = report(&db, &vectors_path).unwrap();
    assert_eq!(r.live_count, 0, "a Lookup item must never be counted in the semantic population");
}

// ------------------------------------------------------------- refresh

/// The real per-user semantic model, when this machine actually has one.
/// Every `refresh` test below that needs to embed something for real
/// (there is no seam to fake `Embedder::load`) calls this first and skips
/// itself when it comes back `None` - the same "a missing model is a
/// normal, supported setup, never a failure" stance this whole feature
/// takes everywhere else (see `semantic_paths::SearchMode::ModelMissing`).
fn require_model() -> Option<PathBuf> {
    let dir = crate::semantic_paths::default_model_dir()?;
    crate::semantic_paths::model_present(&dir).then_some(dir)
}

/// Every stored part's vector for one id, in part order. `get_many`/
/// `get_many_best` each deliberately return only ONE vector per id, so a
/// test that must compare a multi-part item's rows bit for bit reads the
/// table directly, the same way `corrupt_blob_is_skipped_not_misread`
/// above already does.
fn all_parts(vs: &VectorStore, id: &str) -> Vec<Vec<f32>> {
    let mut st = vs.conn.prepare("SELECT v FROM vec WHERE id = ? ORDER BY part").unwrap();
    st.query_map(params![id], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|b| blob_to_f32(&b.unwrap()).expect("a freshly-written blob must decode"))
        .collect()
}

/// Why: two independent write paths (a full rebuild
/// and an incremental refresh) that quietly embedded the same text
/// differently would be a split-brain no `report` count could ever catch
/// - a search's ranking would silently depend on WHICH path happened to
///   write an item last.
#[test]
fn refresh_embeds_missing_and_stale_but_leaves_unchanged_alone() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping refresh_embeds_missing_and_stale_but_leaves_unchanged_alone: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("missing", Kind::Report, "the espresso machine needs descaling every month"))
        .unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("changed", Kind::Report, "the bicycle tire needs replacing before winter"))
        .unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("unchanged", Kind::Report, "the garden hose has a slow leak near the nozzle"))
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let mut vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(MODEL_ID).unwrap();
        // Stamped under the OLD text - simulates "embedded before a revise".
        vs.upsert_batch(&[("changed".to_string(), content_hash("the bicycle tire needs air before winter"), v(0.111))]).unwrap();
        vs.upsert_batch(&[("unchanged".to_string(), content_hash("the garden hose has a slow leak near the nozzle"), v(0.222))])
            .unwrap();
    }

    let outcome = refresh(&db, &model_dir, &vectors_path, 0).unwrap();
    assert_eq!(outcome.embedded, 2, "missing + changed, never the unchanged one");
    assert_eq!(outcome.deleted, 0);
    assert_eq!(outcome.remaining, 0);
    assert!(!outcome.model_id_mismatch);

    let vs = VectorStore::open(&vectors_path).unwrap();
    let stored: HashMap<String, String> = vs.all_ids_and_hashes().unwrap().into_iter().collect();
    assert_eq!(stored.get("missing").cloned(), Some(content_hash("the espresso machine needs descaling every month")));
    assert_eq!(stored.get("changed").cloned(), Some(content_hash("the bicycle tire needs replacing before winter")));
    assert_eq!(stored.get("unchanged").cloned(), Some(content_hash("the garden hose has a slow leak near the nozzle")));

    // The untouched row must be BYTE IDENTICAL, not merely hash-equal -
    // proof refresh never rewrites something it had no reason to touch.
    assert_eq!(all_parts(&vs, "unchanged"), vec![v(0.222)], "an unchanged item's stored vector must not move at all");
}

/// Why: an id that was retracted, diverged away, or
/// otherwise stopped being live must not go on answering searches forever
/// just because nobody has run a full rebuild since it left.
#[test]
fn refresh_deletes_the_vector_of_an_id_that_is_no_longer_live() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("still-here", Kind::Report, "a fact that is still live")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let mut vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(MODEL_ID).unwrap();
        vs.upsert_batch(&[("still-here".to_string(), content_hash("a fact that is still live"), v(0.5))]).unwrap();
        vs.upsert_batch(&[("gone".to_string(), content_hash("whatever it used to say"), v(0.25))]).unwrap();
    }

    // Deliberately bogus: the one live item is already current, so a
    // correct refresh never has a reason to load an embedder at all -
    // keeping this test hermetic and fast on purpose.
    let bogus_model_dir = dir.path().join("no-such-model");
    let outcome = refresh(&db, &bogus_model_dir, &vectors_path, 0).unwrap();

    assert_eq!(outcome.deleted, 1);
    assert_eq!(outcome.embedded, 0, "the only live item was already current - the embedder must never load");

    let vs = VectorStore::open(&vectors_path).unwrap();
    let stored: HashMap<String, String> = vs.all_ids_and_hashes().unwrap().into_iter().collect();
    assert!(!stored.contains_key("gone"), "the orphaned vector must be gone");
    assert!(stored.contains_key("still-here"), "the still-live item's vector must remain");
}

/// Why: a first catch-up over hundreds of missing
/// items must never turn one hourly run into an unbounded one - `budget`
/// is how `ops::sync`'s hourly job stays short, and this pins that a
/// budget of N really does stop at N, leaving the rest for next time.
#[test]
fn refresh_respects_the_budget() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping refresh_respects_the_budget: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("a1", Kind::Report, "the espresso machine needs descaling every month"))
        .unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("a2", Kind::Report, "the bicycle tire needs replacing before winter"))
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");

    let outcome = refresh(&db, &model_dir, &vectors_path, 1).unwrap();
    assert_eq!(outcome.embedded, 1, "a budget of 1 must embed exactly one item");
    assert_eq!(outcome.remaining, 1, "the other missing item must be counted remaining");
    assert!(outcome.model_id_written, "the first ever write to a fresh sidecar must stamp its model_id");

    let vs = VectorStore::open(&vectors_path).unwrap();
    assert_eq!(vs.all_ids_and_hashes().unwrap().len(), 1);
}

/// THE MIXING THIS REFUSAL PREVENTS: a sidecar stamped by a different
/// model must never gain even one new vector from this binary - doing so
/// would leave some rows in one embedding space and some in another with
/// nothing on the row itself to tell them apart afterwards. The write-side
/// twin of `report_flags_a_model_id_mismatch_plainly` above.
#[test]
fn refresh_refuses_a_mismatched_model_id_without_writing_anything() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("r1", Kind::Report, "a fact that would need embedding")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id("some-other-model@v0").unwrap();
    }

    // Bogus on purpose: a refusal must never even try to load it.
    let bogus_model_dir = dir.path().join("no-such-model");
    let outcome = refresh(&db, &bogus_model_dir, &vectors_path, 0).unwrap();

    assert!(outcome.model_id_mismatch);
    assert_eq!(outcome.embedded, 0);
    assert_eq!(outcome.deleted, 0);
    assert_eq!(outcome.remaining, 0);
    assert!(!outcome.model_id_written);

    let vs = VectorStore::open(&vectors_path).unwrap();
    assert_eq!(vs.model_id().as_deref(), Some("some-other-model@v0"), "refresh must never overwrite a foreign model_id");
    assert_eq!(vs.count().unwrap(), 0, "refresh must not write anything at all when it refuses");
}

/// THE EQUIVALENCE PROOF: `build` and `refresh` must write BIT IDENTICAL
/// rows for the same item, or a search's ranking would silently depend on
/// which of the two write paths happened to touch an id last - exactly
/// the split-brain `embed_rows`'s own doc comment names. Covers a short
/// item (one part) and a long one (several parts), so both of
/// `embed_rows`'s branches are compared, not just the easy case.
#[test]
fn refresh_from_empty_matches_build_from_scratch_bit_for_bit() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping refresh_from_empty_matches_build_from_scratch_bit_for_bit: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("short", Kind::Report, "a short fact about the bbq recipe")).unwrap();
    let long_text = format!("{}\n\n{}\n\n{}", "first paragraph ".repeat(200), "second paragraph ".repeat(200), "third paragraph ".repeat(200));
    store::declare(&mut db, "s", "l", "a", &report_item("long", Kind::Report, &long_text)).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let built_path = dir.path().join("built.db");
    let refreshed_path = dir.path().join("refreshed.db");

    let n = build(&db, &model_dir, &built_path).unwrap();
    assert_eq!(n, 2);
    let outcome = refresh(&db, &model_dir, &refreshed_path, 0).unwrap();
    assert_eq!(outcome.embedded, 2);

    let built = VectorStore::open(&built_path).unwrap();
    let refreshed = VectorStore::open(&refreshed_path).unwrap();
    let mut built_rows = built.all_ids_and_hashes().unwrap();
    let mut refreshed_rows = refreshed.all_ids_and_hashes().unwrap();
    built_rows.sort();
    refreshed_rows.sort();
    assert_eq!(built_rows, refreshed_rows, "the same ids with the same content hashes must come out of both paths");

    for id in ["short", "long"] {
        let built_vecs = all_parts(&built, id);
        let refreshed_vecs = all_parts(&refreshed, id);
        assert!(!built_vecs.is_empty(), "id {id}: build must have stored at least one part");
        assert_eq!(built_vecs.len(), refreshed_vecs.len(), "id {id}: same number of parts from both paths");
        for (part, (a, b)) in built_vecs.iter().zip(&refreshed_vecs).enumerate() {
            assert_eq!(a, b, "id {id} part {part}: build and refresh must store bit-identical vectors");
        }
    }
}

#[test]
fn a_rebuild_that_cannot_embed_leaves_the_old_sidecar_alone() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report_item("r1", Kind::Report, "something to embed")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    {
        let mut vs = VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id("an-older-model").unwrap();
        vs.upsert_batch(&[("old".to_string(), "h".to_string(), v(0.3))]).unwrap();
    }
    let no_model_here = dir.path().join("no-model");
    assert!(build(&db, &no_model_here, &vectors_path).is_err(), "the model cannot load");
    let vs = VectorStore::open(&vectors_path).unwrap();
    assert_eq!(vs.model_id().as_deref(), Some("an-older-model"), "the old stamp stays");
    assert_eq!(vs.count().unwrap(), 1, "the old vectors stay");
}
