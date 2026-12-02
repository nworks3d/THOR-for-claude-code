use super::*;

/// The canonical JSON body for an item: `serde_json::to_string` on the
/// struct directly, never through a `serde_json::Value` map, so the field
/// order is exactly the struct's declared order - deterministic by
/// construction (see `item::Item`'s doc comment and its round-trip tests).
pub fn canonical_body(item: &Item) -> Result<String, serde_json::Error> {
    serde_json::to_string(item)
}

/// Parse a stored body back into an item.
pub fn parse_body(body: &str) -> Result<Item, serde_json::Error> {
    serde_json::from_str(body)
}

/// Validate a new item against the write gate and, only if it passes,
/// append it to the log as a `fact_created` event whose body is its
/// canonical JSON. Nothing is written when the gate refuses.
/// An item with its project put through the one normalisation that decides
/// what a project identity IS (`normalize::normalize_project`). Applied on
/// every write, so a value meaning "the global tier" can never be stored as a
/// project named "global" - see that function for the near-miss that made
/// this necessary.
pub(super) fn normalized(item: &Item) -> Item {
    let mut out = item.clone();
    out.project = crate::normalize::normalize_project(out.project.as_deref());
    out
}

/// How much normalised word-set overlap (Jaccard: |intersection| / |union|
/// over each text's normalised words) between a new declaration and a live
/// item of the same kind counts as the same fact told twice. 0.8 is a
/// judgement call, not a measured value - no labelled corpus of "same fact,
/// reworded" pairs exists yet to calibrate it against. It is set high enough
/// that two sentences sharing a topic but making a different point should
/// still pass, while two close paraphrases of the same fact (the defect this
/// check exists for) should not.
/// Made public so a census can ask "which pairs ALREADY in the store would
/// this rule have refused" using the one definition, rather than a second
/// one that drifts from it. The write gate refuses a near-duplicate on the
/// way in; nothing ever looked at the pairs that were already there.
pub const NEAR_DUPLICATE_JACCARD_THRESHOLD: f64 = 0.8;

/// Normalise item text for the near-duplicate comparison in `declare`:
/// lowercase, then keep only maximal runs of letters/digits as words, joined
/// by a single space. This collapses every whitespace run to one space AND
/// strips punctuation in the same pass - a punctuation character (a hyphen
/// included) acts as a word boundary rather than being deleted in place, so
/// "force-push" and "force push" normalise to the identical two words
/// instead of "force-push" gluing into one "forcepush" that would then match
/// nothing. This is a content-comparison normalisation, a different job from
/// `normalize::normalize_target` (which normalises a TARGET VALUE for
/// path/host/route identity) - it does not reuse or replace that function.
pub fn normalize_for_comparison(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The set of words in an already-normalised text, for a Jaccard comparison.
/// Splits on the single spaces `normalize_for_comparison` already collapsed
/// every gap down to.
pub fn word_set(normalized_text: &str) -> HashSet<&str> {
    normalized_text.split(' ').filter(|word| !word.is_empty()).collect()
}

/// Jaccard similarity of two word sets: |intersection| / |union|. Two empty
/// sets (two texts with no comparable word at all) count as identical rather
/// than as "no overlap" - an empty text is not a wildcard that matches
/// nothing.
pub fn jaccard_similarity(a: &HashSet<&str>, b: &HashSet<&str>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let intersection = a.intersection(b).count();
    let union = a.union(b).count();
    intersection as f64 / union as f64
}

/// Every live item in the store - single current head, not a retraction
/// tombstone, body parses as a valid `Item` - as `(id, item)` pairs in
/// ascending id order (deterministic; never hashmap order). Only
/// `find_near_duplicate` (below) calls this.
///
/// Mirrors the same live/single-head/non-retracted rule `show` (above) and
/// `serve::live::live_items` already use, reimplemented here rather than
/// imported because `model` cannot depend on `serve` (the dependency runs
/// the other way) and this change may only touch this one file.
///
/// Reads the `head_state` projection (`EventStore::projected_head_events`)
/// instead of folding the whole event log whenever that projection is
/// current (`EventStore::heads_projection_current`), and falls back to the
/// untouched old fold (`live_items_from_fold`) otherwise - the identical
/// fallback rule `serve::live::live_items` already established for this same
/// question (see `serve/src/live.rs`'s own doc comment for the read-side
/// defect this closed; this closes the matching defect on the write side).
/// Correctness therefore never depends on the projection, only speed does: a
/// bypass writer (a direct log restore that skips `append_event`, a pre-M2
/// binary, or a store this binary has never opened with a write handle)
/// simply leaves the fold as the answer until the next append catches the
/// projection up.
pub(super) fn live_items_from_projection(store: &EventStore) -> anyhow::Result<Vec<(String, Item)>> {
    let rows = store.projected_head_events()?;
    Ok(rows
        .into_iter()
        .filter(|(_, head_count, _)| *head_count == 1) // diverged: not a live item, never guessed at
        .filter(|(event, _, _)| event.kind != EventKind::FactRetracted) // a tombstone is not a live item
        .filter_map(|(event, _, _)| {
            parse_body(&event.body).ok().map(|existing| (event.entity_id.clone(), existing))
        })
        .collect())
}

/// The always-correct path (see `live_items_from_projection`): the original
/// whole-log fold, byte-for-byte unchanged in behaviour. Used whenever the
/// `head_state` projection is not current, so a stale or bypassed projection
/// can never change which items a new declaration is compared against.
pub(super) fn live_items_from_fold(store: &EventStore) -> anyhow::Result<Vec<(String, Item)>> {
    let events = store.get_all_events()?;
    let heads = compute_head_sets(&events);
    let by_hash: HashMap<&str, &Event> = events.iter().map(|e| (e.this_hash.as_str(), e)).collect();

    let mut ids: Vec<&String> = heads.keys().collect();
    ids.sort(); // deterministic: never depend on hashmap iteration order
    let mut out = Vec::new();
    for id in ids {
        let head_set = &heads[id];
        if head_set.heads.len() != 1 {
            continue; // diverged: not a live item, never guessed at
        }
        let head_hash = head_set.heads.iter().next().expect("len checked above");
        let Some(head_event) = by_hash.get(head_hash.as_str()) else { continue };
        if head_event.kind == EventKind::FactRetracted {
            continue; // a tombstone is not a live item
        }
        let Ok(existing) = parse_body(&head_event.body) else { continue };
        out.push((id.clone(), existing));
    }
    Ok(out)
}

/// The id of a live item of the SAME kind this new declaration would be a
/// near-duplicate of, if any - the first one found in id order
/// (deterministic; never hashmap order - see `live_items_from_projection`/
/// `live_items_from_fold`). A near-duplicate is an identical normalised
/// text, or a Jaccard word-set overlap at or above
/// `NEAR_DUPLICATE_JACCARD_THRESHOLD`. Only `declare` calls this: `revise`
/// corrects an item that is already allowed to exist, so it never runs
/// through this check.
///
/// COST: bounded by the number of LIVE entities the store holds, not by the
/// number of events ever appended, whenever the `head_state` projection is
/// current - see `live_items_from_projection`'s own doc comment for how and
/// why that is safe to trust. Either way, every live item found is still
/// parsed and normalised here to compare against the new one: no projection
/// narrows by an item's business `kind` (Rule/Orientation/...) or its
/// `text`, only by liveness (`core`'s `item_binding` table projects
/// bindings, not kind or text), so that part of the cost is unavoidable
/// without a schema change.
/// Why a new item collided with a live one. The two need different words: a
/// duplicate TEXT says "revise that item instead"; a duplicate KEY says "that
/// address is taken", and the fix is a different address, not a revise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collision {
    /// Same kind, same or near-same text.
    Text,
    /// Same kind, and a key that normalises to an existing one.
    Key,
}

pub(super) fn find_near_duplicate(store: &EventStore, item: &Item) -> anyhow::Result<Option<(String, Collision)>> {
    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store)?
    } else {
        live_items_from_fold(store)?
    };

    let new_normalized = normalize_for_comparison(&item.text);
    let new_words = word_set(&new_normalized);

    for (id, existing) in candidates {
        if existing.kind != item.kind {
            continue; // only a live item of the SAME kind can be a near-duplicate
        }
        // A register is found by its KEY, so two registers whose keys differ
        // only in case, spacing or a hyphen are the same address written twice
        // - and the text comparison below can never catch them, because two
        // registers about one subject legitimately hold completely different
        // rows. `by_key` returns the first match, so the second one is
        // unreachable from the moment it is written: a whole collection that
        // exists and cannot be asked for.
        //
        // Checked BEFORE the project rule below on purpose. An address is an
        // address whatever scope it was declared under, and unlike a rule there
        // is no case where two projects each legitimately need their own copy
        // of the same key.
        //
        // Why: food knowledge lived in
        // three places at once ("eten", "BBQ ideetjes", and no scope), and
        // nothing at write time ever said so. This is that guard, on the one
        // field where a second spelling costs a whole collection.
        if let (Some(existing_key), Some(new_key)) = (&existing.key, &item.key) {
            if normalize_for_comparison(existing_key) == normalize_for_comparison(new_key) {
                return Ok(Some((id, Collision::Key)));
            }
        }
        // Two items scoped to DIFFERENT projects are not copies of each other,
        // however alike they read. Two repositories can genuinely carry the
        // same constraint - the same licence wording, the same release step -
        // and each needs its own, because a fact serves the project it is
        // scoped to and no other.
        //
        // Why: and it is the exact opposite of what this
        // function is for. Comparing across every project meant the second
        // project could not have the rule at all, and the only shape that
        // satisfied both was ONE GLOBAL fact - which then fires in every
        // project on the machine, asserting something true of two of them and
        // false everywhere else. with a licence rule: it
        // was global, so it fired on a GPLv3 repository claiming that
        // repository was non-commercial.
        //
        // Global against scoped is still compared, and must be: a global item
        // already fires inside every project, so a scoped copy of it really is
        // a second copy of something already being served there.
        if let (Some(existing_project), Some(new_project)) = (&existing.project, &item.project) {
            if existing_project != new_project {
                continue;
            }
        }
        // TWO EVALUATION REPORTS ARE NEVER "THE SAME FACT TOLD TWICE" (step
        // 15, G15.2): each is the record of one evaluation, and two quiet
        // ones - nothing on any list, the same one-line TLDR - read alike on
        // purpose. Their text collision is skipped; the key rule above
        // still holds.
        if gate::is_evaluation_report(&existing) && gate::is_evaluation_report(item) {
            continue;
        }
        let existing_normalized = normalize_for_comparison(&existing.text);
        if existing_normalized == new_normalized {
            return Ok(Some((id, Collision::Text)));
        }
        let existing_words = word_set(&existing_normalized);
        if jaccard_similarity(&new_words, &existing_words) >= NEAR_DUPLICATE_JACCARD_THRESHOLD
            && !same_rule_for_another_place(item, &existing, &new_words, &existing_words)
        {
            return Ok(Some((id, Collision::Text)));
        }
    }
    Ok(None)
}

/// THE SAME RULE FOR ANOTHER PLACE IS ANOTHER RULE. A long rule
/// written once per file, command or host ("never restart `api` on this host without a
/// drain", then the same for `worker`) differs from its twin in one name, so its word overlap
/// is far past the threshold, but it is not the same fact told twice. Each
/// one fires somewhere else. Two texts count as such twins when each holds one or two words
/// the other lacks (a name swapped for another, never words only added), and the two items
/// are bound to different places. A paraphrase on the SAME bindings is still a near-duplicate,
/// and so is every pair of items that carry no binding at all.
pub(super) fn same_rule_for_another_place(new: &Item, existing: &Item, new_words: &HashSet<&str>, existing_words: &HashSet<&str>) -> bool {
    let swapped = |a: &HashSet<&str>, b: &HashSet<&str>| (1..=2).contains(&a.difference(b).count());
    let other_place = !new.bindings.is_empty()
        && !existing.bindings.is_empty()
        && (new.bindings.iter().any(|b| !existing.bindings.contains(b)) || existing.bindings.iter().any(|b| !new.bindings.contains(b)));
    other_place && swapped(new_words, existing_words) && swapped(existing_words, new_words)
}

/// `Some(refusal)` when a live item's own check is in `gate::
/// check_opposition` (GROUND 29) with `item`'s own check, on the same file -
/// `None` when nothing opposes it, including when `item` carries no check at
/// all, or one that names no file (`Forbidden`/`Requires` - see `crate::
/// check::named_path`). Only `declare` calls this: `revise` corrects an item
/// that is already allowed to exist - and may be the very fix an opposition
/// here asks for - so it never runs through this check, the same reasoning
/// `find_near_duplicate`'s own doc comment gives for the identical choice.
///
/// PROJECT SCOPING is strict equality, `None` matching only `None` - the
/// same rule `unsettled_neighbours` above already established, for the
/// identical reason: "a path is only unique WITHIN a project". This is NOT
/// `find_near_duplicate`'s own looser rule (which also compares a global
/// item against every project-scoped one): a check's `path` names a real
/// FILE on disk, and a global item's own path has no single real file to be
/// compared against - see `gate::check_opposition`'s own doc comment for the
/// full reasoning, and `serve/examples/check_contradictions.rs` for the
/// read-only census that measured this exact rule before this ground
/// existed.
pub(super) fn find_opposing_check(store: &EventStore, item: &Item) -> anyhow::Result<Option<Refusal>> {
    let Some(new_check) = item.check.as_ref() else { return Ok(None) };
    let Some(new_path) = crate::check::named_path(new_check) else { return Ok(None) };
    let new_path = crate::normalize::normalize_target(new_path);

    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store)?
    } else {
        live_items_from_fold(store)?
    };

    for (id, existing) in candidates {
        if id == item.id {
            continue; // revising your own neighbourhood is not a conflict
        }
        if existing.project != item.project {
            continue;
        }
        let Some(existing_check) = existing.check.as_ref() else { continue };
        let Some(existing_path) = crate::check::named_path(existing_check) else { continue };
        if crate::normalize::normalize_target(existing_path) != new_path {
            continue;
        }
        if let Err(refusal) = gate::check_opposition(new_check, &id, &existing.text, existing_check) {
            return Ok(Some(refusal));
        }
    }
    Ok(None)
}

/// Validate a new item against the write gate, then refuse it if it is a
/// near-duplicate of a live item of the same kind; only if both checks pass
/// is it appended to the log as a `fact_created` event whose body is its
/// canonical JSON. Nothing is written when either check refuses.
///
/// Why: Storing a second near-identical copy of a fact
/// is not prevented only by an instruction in a tool description telling
/// the caller to search first - a convention, not a mechanism, and it has
/// been observed failing in practice: a caller told a rule already existed
/// stored a second copy of it anyway. `find_near_duplicate` (above) is the
/// mechanism: same `kind`, and either an identical normalised text or a
/// Jaccard word-set overlap at or above `NEAR_DUPLICATE_JACCARD_THRESHOLD`,
/// is refused before anything is appended. `revise` does not call this - an
/// existing item is already allowed to exist, so correcting it is never
/// blocked by this check.
///
/// COST: `find_near_duplicate` reads the `head_state` projection instead of
/// folding the whole event log whenever that projection is current, falling
/// back to the old whole-log fold only when it is not (see
/// `find_near_duplicate`'s own doc comment) - then normalises and compares
/// the new text against every LIVE item of the same kind found that way. No
/// projection narrows by an item's business kind or text, only by liveness,
/// so every live item is still parsed.
/// A live item that shares a target with something being written now, and
/// whose own proof currently comes out FALSE.
#[derive(Debug, Clone)]
pub struct UnsettledNeighbour {
    pub id: String,
    /// The target both items are bound to, as `kind:value`.
    pub target: String,
}

/// The targets an item is bound to, as comparable `kind:value` strings.
pub(super) fn target_keys(item: &Item) -> Vec<String> {
    item.bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind, value } => Some(format!("{kind:?}:{value}")),
            _ => None,
        })
        .collect()
}

/// Live items sharing a target with `item` whose check currently FAILS.
///
/// WHY ONLY `Fails`, AND NEVER `CannotRun`. A `Fails` is a positive
/// statement about this root: the checker looked and the condition was not
/// true, so that neighbour is very probably stale. A `CannotRun` is the
/// absence of information - the file is not here, which usually means this
/// is simply a different checkout - and the doctrine is explicit that an
/// unresolvable check must never block anything. Blocking on it would fire
/// on every write made from the wrong directory, which is how a gate teaches
/// people to route around it.
pub fn unsettled_neighbours(
    store: &EventStore,
    item: &Item,
    root: &Path,
) -> anyhow::Result<Vec<UnsettledNeighbour>> {
    let keys = target_keys(item);
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store)?
    } else {
        live_items_from_fold(store)?
    };

    let mut out = Vec::new();
    for (id, existing) in candidates {
        if id == item.id {
            continue; // revising your own neighbourhood is not a debt
        }
        // A path is only unique WITHIN a project. `README.md` names a
        // different file in every checkout, so a fact about one repo's
        // README must never hold a write to another's hostage - and its
        // check, run against the wrong root, would report a failure that
        // says nothing about the file the writer is actually touching.
        // one revise after attaching the first checks:
        // a fact about the 1.0 README would have blocked writes to this
        // repo's README, which shares only its name.
        if existing.project != item.project {
            continue;
        }
        let Some(check) = existing.check.as_ref() else { continue };
        let shared: Vec<String> = target_keys(&existing).into_iter().filter(|k| keys.contains(k)).collect();
        let Some(target) = shared.into_iter().next() else { continue };
        if crate::check::run(check, root) == crate::check::Outcome::Fails {
            out.push(UnsettledNeighbour { id, target });
        }
    }
    Ok(out)
}
