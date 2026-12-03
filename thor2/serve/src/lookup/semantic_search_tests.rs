#![cfg(test)]

use super::*;
use model::store;

// The functions under test return a Result (an unreadable log is an error, never an empty
// answer); these fixtures read a log that is there, so the shim unwraps.
fn search(store: &EventStore, query: &str) -> Vec<LookupHit> {
    crate::lookup::search::search(store, query).unwrap()
}

fn report(id: &str, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: Some("2027-01-01".to_string()),
        key: None,
        falsifier: None,
        check: None,
    }
}

#[test]
fn falls_back_to_plain_search_when_no_model_is_present() {
    // Named after the defect it prevents: a build with the feature
    // compiled in, but no model files at the resolved directory, must
    // still answer with exactly `search`'s own hits - never an empty
    // result, never a panic, never a wrong (garbage-scored) result.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r1", "the bbq recipe lives here")).unwrap();

    let empty_model_dir = tempfile::tempdir().unwrap(); // no model files at all
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");

    let plain = search(&db, "bbq");
    let best_effort = search_best_effort(&db, &vectors_path, Some(empty_model_dir.path()), "bbq").unwrap();
    assert_eq!(best_effort.iter().map(|h| &h.id).collect::<Vec<_>>(), plain.iter().map(|h| &h.id).collect::<Vec<_>>());
    assert_eq!(best_effort.len(), 1, "the fixture's own text match must still be found");
}

#[test]
fn refuses_a_vector_sidecar_with_a_mismatched_model_id() {
    // Named after the defect CONTRACT.md calls out directly: "een
    // verouderde vectorenset wordt herkend in plaats van stil verkeerde
    // antwoorden te geven". A sidecar stamped with a DIFFERENT model_id
    // must never be trusted for scoring, even though the model
    // directory itself looks completely valid (every required filename
    // present) - this is checked before the embedder ever loads, so no
    // real ONNX model is touched by this test at all.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r1", "the office thermostat notes")).unwrap();
    // A second item this test's query would only ever find through a
    // (wrongly trusted) semantic hit, never through plain text overlap.
    store::declare(&mut db, "s", "l", "a", &report("r2", "a completely unrelated fact about zebras")).unwrap();

    let model_dir = tempfile::tempdir().unwrap();
    for f in crate::semantic_paths::MODEL_FILES {
        std::fs::write(model_dir.path().join(f), "not a real model, presence check only").unwrap();
    }
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");
    {
        let vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id("some-other-model@v0").unwrap(); // deliberately wrong
    }

    let plain = search(&db, "thermostat");
    let best_effort = search_best_effort(&db, &vectors_path, Some(model_dir.path()), "thermostat").unwrap();
    assert_eq!(
        best_effort.iter().map(|h| &h.id).collect::<Vec<_>>(),
        plain.iter().map(|h| &h.id).collect::<Vec<_>>(),
        "a mismatched model_id must fall back to plain text hits only, never add an untrustworthy semantic hit"
    );
}

/// Why: (GAP 1): the MCP server keeps ONE cache slot
/// for the life of the process and passes the SAME `&mut
/// Option<Embedder>` to every `lookup` call - a second call sharing that
/// slot must behave exactly like the first, never fight over it, corrupt
/// it, or diverge in its answer. This reuses the same hermetic
/// mismatched-sidecar fixture the test above does, so - like every other
/// test in this module - it never touches a real ONNX model.
///
/// What this does NOT prove: that a SUCCESSFUL load only happens once.
/// Proving that would need the cache to actually hold `Some(Embedder)`
/// at some point, which needs a real ONNX model file loaded through
/// `fastembed`/`ort` - exactly what this module's own doc comment rules
/// out on purpose ("fast and hermetic... never loading the real ONNX
/// model"), and this workspace ships no such fixture (nor should it: the
/// model is a multi-megabyte per-user download, not test data). The
/// "loaded at most once" guarantee instead follows from
/// `search_best_effort_cached`'s own body, which a reader can check
/// directly: the ONLY call to `embed::Embedder::load` in that function
/// sits behind `if embedder_cache.is_none()`, so a cache already holding
/// `Some(_)` can never reach it - the same "read the one place that
/// decides it" proof this workspace already relies on for
/// `Kind::can_fire` and for `decay::is_stale`.
#[test]
fn search_best_effort_cached_reuses_the_same_cache_slot_across_two_calls() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r1", "the office thermostat notes")).unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r2", "a completely unrelated fact about zebras")).unwrap();

    let model_dir = tempfile::tempdir().unwrap();
    for f in crate::semantic_paths::MODEL_FILES {
        std::fs::write(model_dir.path().join(f), "not a real model, presence check only").unwrap();
    }
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");
    {
        let vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id("some-other-model@v0").unwrap(); // deliberately wrong, same as above
    }

    let plain = search(&db, "thermostat");
    let mut cache = None;
    let first = search_best_effort_cached(literal_leg(&live_items(&db).unwrap(), "thermostat"), &vectors_path, Some(model_dir.path()), "thermostat", &mut cache);
    let second = search_best_effort_cached(literal_leg(&live_items(&db).unwrap(), "thermostat"), &vectors_path, Some(model_dir.path()), "thermostat", &mut cache);

    assert_eq!(first.iter().map(|h| &h.id).collect::<Vec<_>>(), plain.iter().map(|h| &h.id).collect::<Vec<_>>());
    assert_eq!(
        second.iter().map(|h| &h.id).collect::<Vec<_>>(),
        first.iter().map(|h| &h.id).collect::<Vec<_>>(),
        "a second call sharing the same cache slot must answer exactly like the first"
    );
    assert!(cache.is_none(), "a sidecar this function never trusts must never populate the embedder cache either");
}

// -------------------------------------------------------------- expiry

/// `subject` is not decoration. Two of these live in one store in the
/// expiry test, and under `--features semantic` the write gate's
/// near-duplicate check compares MEANING, not the id woven into the
/// sentence - "a settled report about stale-1" and "... about fresh-1"
/// read as the same fact and the second declare is refused. Each caller
/// says what its report is actually about; "settled report" stays in the
/// text so one query still reaches them all.
fn report_expiring(id: &str, expires: &str, subject: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: format!("a settled report: {subject}"),
        bindings: vec![],
        severity: None,
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: Some(expires.to_string()),
        key: None,
        falsifier: None,
        check: None,
    }
}

/// Why: found by auditing the migration
/// `expires` was written and validated at the write gate
/// and read by NOTHING: the live store held 169 items with an expiry, 77
/// already past it, and every one came back from a search ranked exactly
/// like a current answer. "Old facts coming back" is one of the two
/// complaints this rebuild exists to answer.
#[test]
fn an_expired_report_is_held_back_from_search() {
    let mut db = EventStore::in_memory().unwrap();
    model::store::declare(&mut db, "s", "l", "a", &report_expiring("stale-1", "2020-01-01", "the courier rollout and why it was rolled back")).unwrap();
    model::store::declare(&mut db, "s", "l", "a", &report_expiring("fresh-1", "2099-01-01", "how the NAS replica was sized for the estimator")).unwrap();

    let (hits, withheld) = search_with_expired(&db, "settled report").unwrap();
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["fresh-1"], "the expired one must not come back as current");
    assert_eq!(withheld, 1, "and the caller must be able to say how many were held back");
}

/// Held back is not hidden: an expired item is still there whole for
/// anyone who asks for it by id. Nothing is deleted.
#[test]
fn an_expired_item_is_still_readable_by_id() {
    let mut db = EventStore::in_memory().unwrap();
    model::store::declare(&mut db, "s", "l", "a", &report_expiring("stale-2", "2020-01-01", "the abandoned quote-number scheme of last spring")).unwrap();
    let shown = model::store::show(&db, "stale-2").expect("still readable whole");
    assert_eq!(shown.id, "stale-2");
    assert_eq!(shown.expires.as_deref(), Some("2020-01-01"), "and it still says when it expired");
}

/// A date this cannot read must never retire anything - guessing what a
/// malformed date meant is worse than ignoring it.
#[test]
fn a_malformed_expiry_expires_nothing() {
    let mut db = EventStore::in_memory().unwrap();
    let mut odd = report_expiring("odd-1", "2020-01-01", "an expiry string nobody can parse");
    odd.expires = Some("soon".to_string());
    // Straight into the log, bypassing the gate's own date validation.
    let body = model::store::canonical_body(&odd).unwrap();
    db.append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, "odd-1", None, &body)
        .unwrap();

    let (hits, withheld) = search_with_expired(&db, "settled report").unwrap();
    assert_eq!(withheld, 0, "an unreadable date retires nothing");
    assert!(hits.iter().any(|h| h.id == "odd-1"));
}

// ------------------------------------------------- explain_best_effort

/// The real per-user semantic model, when this machine actually has one -
/// same stance as `serve/src/vectors.rs`'s own `require_model`: a missing
/// model is a normal, supported setup, never a failure, so a test that
/// needs a genuine cosine number skips itself rather than fail or
/// fabricate one.
fn require_model() -> Option<std::path::PathBuf> {
    let dir = crate::semantic_paths::default_model_dir()?;
    crate::semantic_paths::model_present(&dir).then_some(dir)
}

/// A unit vector whose cosine similarity to `query_vec` is EXACTLY
/// `target_cosine` (up to floating-point rounding) - lets a test pick a
/// precise floor/cap outcome without depending on what a real model
/// happens to think two made-up sentences mean. Built the way a 2D
/// `(cos theta, sin theta)` point is: decompose an arbitrary axis into
/// its component along `query_vec` and the component orthogonal to it,
/// then mix the two unit directions in the proportion that produces the
/// wanted angle.
fn vector_at_cosine(query_vec: &[f32], target_cosine: f32) -> Vec<f32> {
    let dim = query_vec.len();
    let q_norm: f32 = query_vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    let q_unit: Vec<f32> = query_vec.iter().map(|x| x / q_norm).collect();
    let mut raw = vec![0.0f32; dim];
    raw[0] = 1.0; // an arbitrary axis - astronomically unlikely to be parallel to a real embedding
    let dot: f32 = raw.iter().zip(&q_unit).map(|(a, b)| a * b).sum();
    let mut orth: Vec<f32> = raw.iter().zip(&q_unit).map(|(a, b)| a - dot * b).collect();
    let orth_norm: f32 = orth.iter().map(|x| x * x).sum::<f32>().sqrt();
    for x in orth.iter_mut() {
        *x /= orth_norm;
    }
    let sin = (1.0 - target_cosine * target_cosine).max(0.0).sqrt();
    q_unit.iter().zip(&orth).map(|(a, b)| target_cosine * a + sin * b).collect()
}

const EXPLAIN_QUERY: &str = "espresso machine descaling schedule";

/// Why: nothing on the plain search surface says
/// whether a hit was found by TEXT or only by MEANING, so a caller can
/// never tell a real match from a semantic guess - and showing a cosine
/// for a literal hit would misleadingly suggest the floor/cap applies to
/// it, which it never does (see `rank_literal_and_extras`'s own doc
/// comment: extras are a semantic-only door).
#[test]
fn explain_reports_a_literal_hit_as_literal_and_a_semantic_only_hit_as_meaning() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping explain_reports_a_literal_hit_as_literal_and_a_semantic_only_hit_as_meaning: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("literal-hit", &format!("the {EXPLAIN_QUERY} is posted on the fridge"))).unwrap();
    store::declare(&mut db, "s", "l", "a", &report("meaning-hit", "the neighborhood cat prefers the porch with morning sun")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let mut embedder = crate::embed::Embedder::load(&model_dir).unwrap();
    let query_vec = embedder.embed_one(EXPLAIN_QUERY).unwrap();
    {
        let mut vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(crate::semantic_paths::MODEL_ID).unwrap();
        vs.upsert_batch(&[
            ("literal-hit".to_string(), "h1".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.4)),
            ("meaning-hit".to_string(), "h2".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.3)),
        ])
        .unwrap();
    }

    let answer = explain_best_effort(&live_items(&db).unwrap(), &vectors_path, Some(&model_dir), EXPLAIN_QUERY, None);
    let literal = answer.hits.iter().find(|h| h.id == "literal-hit").expect("the literal hit must be present");
    assert!(literal.literal, "the text-matching item must be marked literal");
    assert_eq!(literal.similarity, None, "a literal hit must never carry a cosine in the explain output");

    let meaning = answer.hits.iter().find(|h| h.id == "meaning-hit").expect("the semantic-only hit must be present");
    assert!(!meaning.literal, "the non-matching item must be marked meaning, not literal");
    assert!(meaning.similarity.is_some(), "a meaning hit must carry its cosine");
}

/// THE WHOLE POINT: an item below `MIN_SIMILARITY` never became a
/// candidate at all, and a caller asking why it is missing must be told
/// exactly that, with the floor's own value - not a bare "not found"
/// indistinguishable from a typo'd id.
#[test]
fn explain_of_a_named_id_below_the_floor_says_so_and_names_the_floor() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping explain_of_a_named_id_below_the_floor_says_so_and_names_the_floor: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("far-away", "a library card expires after three years of no renewal")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let mut embedder = crate::embed::Embedder::load(&model_dir).unwrap();
    let query_vec = embedder.embed_one(EXPLAIN_QUERY).unwrap();
    let below_floor = MIN_SIMILARITY - 0.1;
    {
        let mut vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(crate::semantic_paths::MODEL_ID).unwrap();
        vs.upsert_batch(&[("far-away".to_string(), "h1".to_string(), vector_at_cosine(&query_vec, below_floor))]).unwrap();
    }

    let answer = explain_best_effort(&live_items(&db).unwrap(), &vectors_path, Some(&model_dir), EXPLAIN_QUERY, Some("far-away"));
    match answer.target {
        Some(ExplainedTarget::BelowFloor { similarity, floor }) => {
            assert!((similarity - below_floor).abs() < 0.01, "expected the planted cosine back: {similarity}");
            assert_eq!(floor, MIN_SIMILARITY);
        }
        other => panic!("expected BelowFloor, got {other:?}"),
    }
    assert!(answer.hits.iter().all(|h| h.id != "far-away"), "an item below the floor must never appear in the ranking itself");
}

/// THE OTHER HALF: an item that DID clear the floor but lost to more
/// than `MAX_SEMANTIC_EXTRA` other candidates is missing for a
/// completely different reason, and the two must never be reported as
/// the same thing.
#[test]
fn explain_of_a_named_id_above_the_floor_but_beyond_the_cap_says_so_and_counts_outscorers() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping explain_of_a_named_id_above_the_floor_but_beyond_the_cap_says_so_and_counts_outscorers: no per-user semantic model present");
        return;
    };
    // Genuinely distinct sentences, never a templated "strong candidate
    // N": model::store::find_near_duplicate's Jaccard check compares
    // same-kind items lexically, and a templated set risks tripping it -
    // see this workspace's own DISTINCT_TEXTS convention
    // (serve/tests/why_hint_matches_the_parser.rs and others).
    const STRONG_TEXTS: [&str; MAX_SEMANTIC_EXTRA] = [
        "a bicycle chain needs oil after riding through rain",
        "the community garden assigns plots by a spring lottery",
        "a violin string flattens in pitch as the room cools",
        "the recycling truck skips the street on public holidays",
        "a sourdough starter needs feeding twice a day in summer",
        "the ferry schedule shifts an hour earlier after autumn",
        "a chess clock rewards the player who moves faster",
        "the rooftop solar panels get cleaned once a year",
        "a knitted scarf takes about a week of evenings to finish",
        "the corner bookstore restocks travel guides every March",
    ];
    let mut db = EventStore::in_memory().unwrap();
    for (i, text) in STRONG_TEXTS.iter().enumerate() {
        store::declare(&mut db, "s", "l", "a", &report(&format!("strong-{i}"), text)).unwrap();
    }
    store::declare(&mut db, "s", "l", "a", &report("cut-target", "a library card expires after three years of no renewal")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let mut embedder = crate::embed::Embedder::load(&model_dir).unwrap();
    let query_vec = embedder.embed_one(EXPLAIN_QUERY).unwrap();
    let strong_cosine = MIN_SIMILARITY + 0.4;
    let cut_target_cosine = MIN_SIMILARITY + 0.1;
    {
        let mut vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(crate::semantic_paths::MODEL_ID).unwrap();
        let mut rows = vec![("cut-target".to_string(), "h".to_string(), vector_at_cosine(&query_vec, cut_target_cosine))];
        for i in 0..MAX_SEMANTIC_EXTRA {
            rows.push((format!("strong-{i}"), "h".to_string(), vector_at_cosine(&query_vec, strong_cosine)));
        }
        vs.upsert_batch(&rows).unwrap();
    }

    let answer = explain_best_effort(&live_items(&db).unwrap(), &vectors_path, Some(&model_dir), EXPLAIN_QUERY, Some("cut-target"));
    match answer.target {
        Some(ExplainedTarget::CutByCap { similarity, cap, outscored_by }) => {
            assert!((similarity - cut_target_cosine).abs() < 0.01, "expected the planted cosine back: {similarity}");
            assert_eq!(cap, MAX_SEMANTIC_EXTRA);
            assert_eq!(outscored_by, MAX_SEMANTIC_EXTRA, "every one of the stronger candidates must count as outscoring it");
        }
        other => panic!("expected CutByCap, got {other:?}"),
    }
    assert!(answer.hits.iter().all(|h| h.id != "cut-target"), "an item cut by the cap must never appear in the ranking itself");
}

/// THE DIVERGENCE PROOF: `explain_best_effort` must never be a second,
/// possibly-drifting ranking implementation - it has to return exactly
/// what `search_best_effort` returns, in exactly the same order, for the
/// same query (see this file's own "surface 4: meaning" note on the
/// divergence trap a hand-mirrored copy of this ranking caused once
/// already).
#[test]
fn explain_path_and_plain_search_best_effort_agree_on_ids_and_order() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping explain_path_and_plain_search_best_effort_agree_on_ids_and_order: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("literal-hit", &format!("the {EXPLAIN_QUERY} is on the fridge"))).unwrap();
    store::declare(&mut db, "s", "l", "a", &report("meaning-hit-a", "a bicycle chain needs oil after riding through rain")).unwrap();
    store::declare(&mut db, "s", "l", "a", &report("meaning-hit-b", "the community garden assigns plots by a spring lottery")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let mut embedder = crate::embed::Embedder::load(&model_dir).unwrap();
    let query_vec = embedder.embed_one(EXPLAIN_QUERY).unwrap();
    {
        let mut vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(crate::semantic_paths::MODEL_ID).unwrap();
        vs.upsert_batch(&[
            ("literal-hit".to_string(), "h".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.45)),
            ("meaning-hit-a".to_string(), "h".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.35)),
            ("meaning-hit-b".to_string(), "h".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.25)),
        ])
        .unwrap();
    }

    let plain = search_best_effort(&db, &vectors_path, Some(&model_dir), EXPLAIN_QUERY).unwrap();
    let explained = explain_best_effort(&live_items(&db).unwrap(), &vectors_path, Some(&model_dir), EXPLAIN_QUERY, None);
    let plain_ids: Vec<&str> = plain.iter().map(|h| h.id.as_str()).collect();
    let explained_ids: Vec<&str> = explained.hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(explained_ids, plain_ids, "one ranking, not two");
    assert!(plain_ids.contains(&"meaning-hit-a"), "the fixture must actually exercise the meaning leg: {plain_ids:?}");
}

/// THE PRECONDITION `meaning_only_note` relies on: a query that matches
/// nothing literally can still be answered entirely by meaning search -
/// proving the scenario the note describes is real, not hypothetical.
#[test]
fn search_best_effort_can_answer_from_meaning_alone_when_nothing_matches_literally() {
    let Some(model_dir) = require_model() else {
        eprintln!("skipping search_best_effort_can_answer_from_meaning_alone_when_nothing_matches_literally: no per-user semantic model present");
        return;
    };
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("meaning-only", "a violin string flattens in pitch as the room cools")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let vectors_path = dir.path().join("v.db");
    let mut embedder = crate::embed::Embedder::load(&model_dir).unwrap();
    let query_vec = embedder.embed_one(EXPLAIN_QUERY).unwrap();
    {
        let mut vs = crate::vectors::VectorStore::open(&vectors_path).unwrap();
        vs.set_model_id(crate::semantic_paths::MODEL_ID).unwrap();
        vs.upsert_batch(&[("meaning-only".to_string(), "h".to_string(), vector_at_cosine(&query_vec, MIN_SIMILARITY + 0.3))]).unwrap();
    }

    assert!(search(&db, EXPLAIN_QUERY).is_empty(), "the fixture must not match literally at all");
    let hits = search_best_effort(&db, &vectors_path, Some(&model_dir), EXPLAIN_QUERY).unwrap();
    assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["meaning-only"]);
}
