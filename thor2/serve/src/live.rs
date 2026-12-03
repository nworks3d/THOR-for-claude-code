//! Read every LIVE item out of the store: single-headed, non-retracted,
//! body parses as canonical JSON. Shared by the select path (candidates for
//! a moment/target) and by `audit` (every declared item, served or not).
//!
//! Skips any one entity that is wrong (a diverged head, a body that does not
//! parse). A log that cannot be read at all is an error, never an empty list:
//! every caller decides what an unreadable memory means for it, and a caller
//! that can refuse something refuses.

use crate::input::ServeInput;
use anyhow::Context;
use model::item::{Item, TargetKind};
use thor_core::cas::compute_head_sets;
use thor_core::event_store::{Event, EventKind, EventStore};

/// One live item plus the id of the event log entity that carries it.
#[derive(Clone)]
pub struct LiveItem {
    pub id: String,
    pub item: Item,
}

/// Every entity in the store whose current head is a single, non-retracted
/// revision with a body that parses as a valid `Item`. A diverged entity (more
/// than one head) or a body that fails to parse is skipped, never reported as
/// an error. A log that cannot be read is the one error this returns.
///
/// This runs on EVERY tool call and every session start, so it reads the `head_state`
/// projection (kept current in the same transaction as every append, see
/// `core/src/event_store/schema.rs`) instead of folding the whole event log. The whole-log fold
/// (`live_items_from_fold`) answers whenever the projection is not current (a writer that
/// bypassed it leaves it stale until the next append) or cannot be read, so correctness never
/// depends on the projection, only speed does.
pub fn live_items(store: &EventStore) -> anyhow::Result<Vec<LiveItem>> {
    if store.heads_projection_current() {
        // One row per current head, ordered by entity id; an entity with more than one row is
        // diverged and `rows_to_live_items` drops it, exactly as the fold does.
        if let Ok(rows) = store.projected_head_events() {
            return Ok(rows_to_live_items(rows));
        }
    }
    live_items_from_fold(store)
}

/// Turn `projected_head_events`/`projected_head_events_for`-shaped rows into `LiveItem`s - the
/// one filter every projection-backed reader in this file shares (a diverged or retracted row is
/// dropped, never guessed at, and an unparsable body is skipped rather than treated as an error).
fn rows_to_live_items(rows: Vec<(Event, i64, Option<String>)>) -> Vec<LiveItem> {
    let mut out = Vec::new();
    for (event, head_count, _project) in rows {
        if head_count != 1 {
            continue; // diverged: resolve first, never guess which head is real
        }
        if matches!(event.kind, EventKind::FactRetracted) {
            continue; // a tombstone is not a live item
        }
        let Ok(item) = model::store::parse_body(&event.body) else { continue };
        out.push(LiveItem { id: event.entity_id.clone(), item });
    }
    out
}

/// The always-correct path (see `live_items`): the whole-log fold.
fn live_items_from_fold(store: &EventStore) -> anyhow::Result<Vec<LiveItem>> {
    let events = store.get_all_events().context("the memory log could not be read")?;
    let heads = compute_head_sets(&events);
    let by_hash: std::collections::HashMap<&str, &Event> =
        events.iter().map(|e| (e.this_hash.as_str(), e)).collect();

    let mut out = Vec::new();
    let mut ids: Vec<&String> = heads.keys().collect();
    ids.sort(); // deterministic order: never depend on HashMap iteration order
    for id in ids {
        let head_set = &heads[id];
        if head_set.heads.len() != 1 {
            continue; // diverged: resolve first, never guess which head is real
        }
        let head_hash = head_set.heads.iter().next().expect("len checked above");
        let Some(head_event) = by_hash.get(head_hash.as_str()) else { continue };
        if matches!(head_event.kind, EventKind::FactRetracted) {
            continue; // a tombstone is not a live item
        }
        let Ok(item) = model::store::parse_body(&head_event.body) else { continue };
        out.push(LiveItem { id: id.clone(), item });
    }
    Ok(out)
}

/// The wire string one `TargetKind` serialises to: the value of the
/// `item_binding.target_kind` column. The match is exhaustive, so a new kind cannot be forgotten
/// here, and a test holds it equal to the serde name `model` writes into a stored body.
fn target_kind_wire(kind: TargetKind) -> String {
    match kind {
        TargetKind::Path => "path",
        TargetKind::Dir => "dir",
        TargetKind::Symbol => "symbol",
        TargetKind::Command => "command",
        TargetKind::Project => "project",
        TargetKind::Route => "route",
        TargetKind::Host => "host",
    }
    .to_string()
}

/// The narrowed candidate pool for one `ServeInput`, read through the binding projection instead
/// of parsing every live item - `None` whenever the projection is not current, so the caller
/// always has a safe, unconditional fallback (`candidates_for`), exactly like `live_items`.
///
/// `live_items` reads `head_state` instead of folding the log, but still parses every live item
/// into a full `Item`; the JSON parse is the remaining cost on the moment-of-action hook. A moment
/// call needs only the items whose binding could match a specific action or `TargetKind`, so this
/// narrows to that set FIRST via `item_binding` (maintained by `core` alongside `head_state`) and
/// only then parses the result.
///
/// The narrowing can only ever OVER-include, never drop a true match: a moment narrows by an
/// EXACT action-string match (the equality `rank::binding_matches` uses for `Binding::Moment`); a
/// target narrows by `TargetKind` ONLY, never by value - the exact value/normalisation comparison
/// (`rank::target_matches`) still runs on the fully parsed candidates this returns. Selection is
/// therefore IDENTICAL to running `rank::select` over `live_items`'s full output; only how many
/// items get parsed changes.
fn candidates_from_projection(
    store: &EventStore,
    moments: &[String],
    target_kinds: &[String],
) -> Option<Vec<LiveItem>> {
    if !store.item_binding_projection_current() {
        return None;
    }
    let ids = store.projected_binding_candidates(moments, target_kinds).ok()?;
    let rows = store.projected_head_events_for(&ids).ok()?;
    Some(rows_to_live_items(rows))
}

/// The candidate pool for one `ServeInput`: narrowed through the binding projection when it is
/// current (see `candidates_from_projection`), or every live item when it is not - correctness
/// never depends on which path ran, only speed does.
pub fn candidates_for(store: &EventStore, input: &ServeInput) -> anyhow::Result<Vec<LiveItem>> {
    let (moments, target_kinds) = candidate_pool_key(input);
    match candidates_from_projection(store, &moments, &target_kinds) {
        Some(pool) => Ok(pool),
        None => live_items(store),
    }
}

/// What `candidates_for` narrows the pool by: the moments and target kinds of
/// `input`. Two inputs with the same key get the same pool from the same
/// store (the pool never looks at the input's project or at a target's
/// value), so a caller that probes thousands of inputs can read each pool
/// once - `ops::health::crowding_line` does.
pub fn candidate_pool_key(input: &ServeInput) -> (Vec<String>, Vec<String>) {
    let moments: Vec<String> = input.moments.iter().map(|a| a.as_str().to_string()).collect();
    let mut target_kinds: Vec<String> = input.targets.iter().map(|(k, _)| target_kind_wire(*k)).collect();
    // A file touch must also fetch the directory rules above it: a Dir anchor reaches the files
    // inside it (`normalize::target_matches`), but the narrowing asks the projection only for the
    // kinds the input literally carries, a Path.
    if target_kinds.iter().any(|k| k == &target_kind_wire(model::item::TargetKind::Path)) {
        target_kinds.push(target_kind_wire(model::item::TargetKind::Dir));
    }
    // A script that holds a host must also fetch the rules bound to that host: a call that names
    // no host on its command line would never make them candidates. (A bound tool name needs
    // nothing extra: a shell call always carries a Command target.)
    if input.routes.iter().any(|r| !r.hosts.is_empty()) {
        target_kinds.push(target_kind_wire(model::item::TargetKind::Host));
    }
    target_kinds.sort();
    target_kinds.dedup();
    (moments, target_kinds)
}

/// Surface 1's candidate pool: every live item bound `Always`, narrowed
/// through the binding projection when it is current, or every live item
/// when it is not. `session_start::select` re-derives kind/project scoping
/// on whatever this returns exactly as it always has, so narrowing here can
/// only ever hand it a smaller-but-sufficient input, never a different
/// answer.
pub fn always_candidates(store: &EventStore) -> anyhow::Result<Vec<LiveItem>> {
    if !store.item_binding_projection_current() {
        return live_items(store);
    }
    let Ok(ids) = store.projected_always_entities() else { return live_items(store) };
    let Ok(rows) = store.projected_head_events_for(&ids) else { return live_items(store) };
    Ok(rows_to_live_items(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::item::{Binding, Item, Kind, TargetKind};
    use model::store;

    fn item(id: &str, kind: Kind) -> Item {
        Item {
            id: id.to_string(),
            kind,
            text: "do the thing".to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            // Archive material needs a scope (gate ground 21); a fireable item
            // is allowed to be global and stays that way here.
            project: (!kind.can_fire()).then(|| "test-project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: if kind.can_fire() {
                Some("this synthetic fixture item turns out to be wrong".to_string())
            } else {
                None
            },
            check: None,
        }
    }

    /// A log in which `id` has two heads, each with a valid body: a create, and a
    /// revise whose parent is not the create.
    fn add_diverged_item(db: &mut EventStore, id: &str) {
        let first = store::canonical_body(&item(id, Kind::Rule)).unwrap();
        let mut second = item(id, Kind::Rule);
        second.text = "do the other thing".to_string();
        let second = store::canonical_body(&second).unwrap();
        db.append_event("s", "l", "a", EventKind::FactCreated, id, None, &first).unwrap();
        db.append_event("s", "l", "a", EventKind::FactRevised, id, Some("stale"), &second).unwrap();
    }

    #[test]
    fn the_target_kind_wire_names_are_the_serde_names_model_writes() {
        use TargetKind::*;
        for kind in [Path, Dir, Symbol, Command, Project, Route, Host] {
            assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::Value::String(target_kind_wire(kind)));
        }
    }

    #[test]
    fn a_declared_item_is_live() {
        let mut db = EventStore::in_memory().unwrap();
        store::declare(&mut db, "s", "l", "a", &item("x1", Kind::Rule)).unwrap();
        let live = live_items(&db).unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].id, "x1");
    }

    #[test]
    fn a_retracted_item_is_not_live() {
        let mut db = EventStore::in_memory().unwrap();
        let it = item("x2", Kind::Rule);
        store::declare(&mut db, "s", "l", "a", &it).unwrap();
        db.append_mutate_checked("s", "l", "a", EventKind::FactRetracted, "x2", None, "tombstone")
            .unwrap();
        assert!(live_items(&db).unwrap().is_empty(), "a retracted entity must not be reported live");
    }

    #[test]
    fn a_diverged_item_is_skipped_not_guessed() {
        let mut db = EventStore::in_memory().unwrap();
        // Two heads under one id never happen through the gate, but the fold must
        // not pick a side for a hand-crafted diverged log. Both bodies parse, so
        // only the divergence can keep the entity out of the answer.
        add_diverged_item(&mut db, "x3");
        assert!(live_items(&db).unwrap().is_empty(), "a diverged entity must be skipped, never guessed at");
    }

    #[test]
    fn an_unparsable_body_is_skipped_not_an_error() {
        let mut db = EventStore::in_memory().unwrap();
        db.append_event("s", "l", "a", EventKind::FactCreated, "x4", None, "not json at all")
            .unwrap();
        assert!(live_items(&db).unwrap().is_empty());
    }

    #[test]
    fn every_kind_is_returned_lookup_report_and_chunk_included() {
        // live_items is a plain reader: it is the SELECT path (rank.rs) and
        // the audit path, not this one, that must refuse to serve archive
        // kinds (Report, Lookup, Chunk) - both of them decide that through
        // the ONE definition, model::item::Kind::can_fire. This pins the
        // neutral-reader design live_items itself depends on: if a future
        // change quietly filtered archive kinds out here too, this count
        // would drop and this test would catch it.
        let mut db = EventStore::in_memory().unwrap();
        let mut report = item("x5", Kind::Report);
        report.bindings = vec![];
        store::declare(&mut db, "s", "l", "a", &report).unwrap();
        let mut lookup = item("x6", Kind::Lookup);
        lookup.bindings = vec![];
        lookup.key = Some("k".to_string());
        store::declare(&mut db, "s", "l", "a", &lookup).unwrap();
        let mut chunk = item("x7", Kind::Chunk);
        chunk.bindings = vec![];
        store::declare(&mut db, "s", "l", "a", &chunk).unwrap();
        let live = live_items(&db).unwrap();
        assert_eq!(live.len(), 3);
    }

    #[test]
    fn iteration_order_is_deterministic() {
        let mut db = EventStore::in_memory().unwrap();
        // Distinct text per item (the near-duplicate gate refuses a second
        // live item of the same kind with the same or near-same text) and
        // deliberately NOT in id order: declared c, a, b, and each item's
        // own text sorts c, a, b too (alphabetically), so a row order that
        // matched TEXT order would read "c, a, b" here, not "a, b, c" - only
        // a sort keyed on id produces the order this test asserts.
        let texts = [("c", "back up the database nightly"), ("a", "rotate the api keys quarterly"), ("b", "run linting before every commit")];
        for (id, text) in texts {
            let mut it = item(id, Kind::Rule);
            it.text = text.to_string();
            store::declare(&mut db, "s", "l", "a", &it).unwrap();
        }
        let items = live_items(&db).unwrap();
        let ids: Vec<&str> = items.iter().map(|li| li.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"], "id order must be stable, never hashmap order");
    }

    #[test]
    fn a_target_binding_round_trips() {
        let mut db = EventStore::in_memory().unwrap();
        let mut it = item("x7", Kind::Orientation);
        // Named project: ground 19 refuses a global item anchored at a source
        // file, and this test is about the binding round-tripping.
        it.project = Some("some-project".to_string());
        it.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "a/b.rs".to_string() }];
        store::declare(&mut db, "s", "l", "a", &it).unwrap();
        let live = live_items(&db).unwrap();
        assert_eq!(live[0].item.bindings, it.bindings);
    }

    fn input_with(moments: &[intent::Action], targets: &[(TargetKind, &str)]) -> ServeInput {
        let mut input = ServeInput::default();
        for action in moments {
            input.add_moment(*action);
        }
        for (kind, value) in targets {
            input.add_target(*kind, value);
        }
        input
    }

    #[test]
    fn a_file_touch_also_asks_for_the_directory_rules_above_it() {
        let input = input_with(&[], &[(TargetKind::Path, "a/b.rs"), (TargetKind::Command, "ls"), (TargetKind::Path, "c.rs")]);
        let (moments, kinds) = candidate_pool_key(&input);
        assert!(moments.is_empty());
        assert_eq!(kinds, vec!["command", "dir", "path"], "sorted, each kind once, Dir added for a Path");
    }

    #[test]
    fn a_script_that_names_a_host_asks_for_the_host_rules() {
        let mut input = input_with(&[intent::Action::Deploy], &[(TargetKind::Command, "sh run.sh")]);
        input.routes = vec![crate::script_routes::RouteTargets {
            script: "run.sh".to_string(),
            hosts: vec!["staging.example.test".to_string()],
            words: Vec::new(),
        }];
        let (moments, kinds) = candidate_pool_key(&input);
        assert_eq!(moments, vec!["deploy"]);
        assert_eq!(kinds, vec!["command", "host"]);

        input.routes[0].hosts.clear();
        assert_eq!(candidate_pool_key(&input).1, vec!["command"], "a script with no host adds no Host kind");
    }

    #[test]
    fn candidates_are_the_items_a_moment_or_a_target_kind_could_match() {
        let mut db = EventStore::in_memory().unwrap();
        let bound = |id: &str, text: &str, binding: Binding| {
            let mut it = item(id, Kind::Rule);
            it.text = text.to_string();
            it.bindings = vec![binding];
            it
        };
        store::declare(&mut db, "s", "l", "a", &bound("on-deploy", "check the deploy target first", Binding::Moment(intent::Action::Deploy))).unwrap();
        store::declare(&mut db, "s", "l", "a", &bound("on-file", "keep the readme short", Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() })).unwrap();
        store::declare(&mut db, "s", "l", "a", &bound("on-host", "the staging box is slow", Binding::Target { kind: TargetKind::Host, value: "staging.example.test".to_string() })).unwrap();

        let ids = |input: &ServeInput| {
            let mut ids: Vec<String> = candidates_for(&db, input).unwrap().into_iter().map(|c| c.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(ids(&input_with(&[intent::Action::Deploy], &[])), vec!["on-deploy"]);
        assert_eq!(ids(&input_with(&[], &[(TargetKind::Path, "docs/other.md")])), vec!["on-file"], "a target narrows by kind, never by value");
        assert!(ids(&input_with(&[intent::Action::Commit], &[])).is_empty(), "a moment nothing is bound to finds nothing");
    }

    #[test]
    fn the_always_pool_holds_only_the_items_bound_always() {
        let mut db = EventStore::in_memory().unwrap();
        store::declare(&mut db, "s", "l", "a", &item("pinned", Kind::Rule)).unwrap();
        let mut moment_only = item("moment-only", Kind::Rule);
        moment_only.text = "check the deploy target first".to_string();
        moment_only.bindings = vec![Binding::Moment(intent::Action::Deploy)];
        store::declare(&mut db, "s", "l", "a", &moment_only).unwrap();

        let ids: Vec<String> = always_candidates(&db).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, vec!["pinned"]);
    }

    #[test]
    fn projection_read_matches_fold_over_plain_revised_retracted_and_diverged() {
        // Why: live_items now reads the
        // head_state projection (rows_to_live_items) instead of
        // folding the whole log (live_items_from_fold) on every call. This
        // pins that the fast path returns EXACTLY what the fold would, across
        // the cases that decide liveness: a plain live item, one whose head
        // moved under a revise, a tombstoned one (must be absent from both),
        // and a diverged one (must be absent from both) - so swapping the
        // read strategy could never quietly change which items are live.
        let mut db = EventStore::in_memory().unwrap();
        // p1: a plain live item. Its text must differ from p2's and p3's
        // (below) so none of these declares trips the near-duplicate gate -
        // all three are live Kind::Rule items at some point in this test.
        let mut p1 = item("p1", Kind::Rule);
        p1.text = "back up the database nightly".to_string();
        store::declare(&mut db, "s", "l", "a", &p1).unwrap();
        // p2: revised - its head must have moved off the original create.
        // The ORIGINAL text only needs to differ from p1's (p3 is declared
        // after p2 is already revised away from it); revise is never
        // subject to the near-duplicate gate, so the revised text is free
        // to be anything, and stays "do the other thing" since that exact
        // string is asserted below.
        let mut original = item("p2", Kind::Rule);
        original.text = "rotate the api keys quarterly".to_string();
        store::declare(&mut db, "s", "l", "a", &original).unwrap();
        let mut updated = original.clone();
        updated.text = "do the other thing".to_string();
        store::revise(&mut db, "s", "l", "a", &original, &updated).unwrap();
        // p3: retracted - a tombstone, must be absent from both paths. Its
        // text must differ from p1's and from p2's now-live revised text.
        let mut p3 = item("p3", Kind::Rule);
        p3.text = "run linting before every commit".to_string();
        store::declare(&mut db, "s", "l", "a", &p3).unwrap();
        db.append_mutate_checked("s", "l", "a", EventKind::FactRetracted, "p3", None, "tombstone")
            .unwrap();
        // p4: diverged - two independent heads with valid bodies (as in
        // a_diverged_item_is_skipped_not_guessed above), must be absent too.
        add_diverged_item(&mut db, "p4");

        assert!(db.heads_projection_current(), "no bypass writes here: projection must be current");
        let fast = live_items(&db).unwrap();
        let slow = live_items_from_fold(&db).unwrap();
        let fast_ids: Vec<&str> = fast.iter().map(|li| li.id.as_str()).collect();
        let slow_ids: Vec<&str> = slow.iter().map(|li| li.id.as_str()).collect();
        assert_eq!(fast_ids, slow_ids, "the projection read must match the fold, same items, same order");
        assert_eq!(fast_ids, vec!["p1", "p2"], "p3 (retracted) and p4 (diverged) must both be absent");
        assert_eq!(fast[1].item.text, "do the other thing", "p2 must carry the REVISED body, not the original");
    }
}
