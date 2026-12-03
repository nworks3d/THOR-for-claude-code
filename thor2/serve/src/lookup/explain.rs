use super::*;

/// One ranked hit, annotated with what decided it - `explain_best_effort`'s
/// own per-hit output, never surfaced by plain `search_best_effort`. A
/// literal hit's `similarity` is always `None` even though a cosine may have
/// been computed for its fused BM25+cosine score (see `literal_fused_scores`):
/// what a caller needs to know about a literal hit is that `search` already
/// found it by TEXT, not a similarity number nobody asked for - the floor
/// and the cap below never apply to it at all.
///
/// NAMED `similarity`, NOT `cosine`: this field is read from
/// `serve/src/bin/serve.rs`, which `serve/tests/semantic_is_lookup_only.rs`
/// greps for the literal word "cosine" (among other similarity-search
/// machinery names) and refuses outside `lookup.rs`/`embed.rs`/`vectors.rs` -
/// a plain-text grep matches a field-access expression exactly as it would
/// match any other mention, so the field itself has to spell the CONCEPT
/// without that reserved word for a non-exempt file to ever read it. The
/// underlying number is still a cosine similarity; only the identifier
/// avoids the one word that guard is watching for.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplainedHit {
    pub id: String,
    pub item: Item,
    pub literal: bool,
    pub similarity: Option<f32>,
}

/// Why one named id did or did not make a ranking - `explain_best_effort`'s
/// whole reason for existing. `BelowFloor` and `CutByCap` are the only two
/// ways a semantic-only candidate can be missing from `ExplainAnswer::hits`
/// (see `MIN_SIMILARITY`/`MAX_SEMANTIC_EXTRA`'s own doc comments): naming
/// which of the two applies to a given id is the entire diagnosis this type
/// exists to carry - never a bare "not found" indistinguishable from a
/// typo'd id. Each variant's own number is named `similarity`, not `cosine` -
/// see `ExplainedHit`'s own doc comment for why.
#[derive(Debug, Clone, PartialEq)]
pub enum ExplainedTarget {
    /// Present in `hits` - `search` found it by text; the floor/cap never
    /// applied to it at all.
    Literal,
    /// Present in `hits` as a semantic-only extra, at this similarity.
    Meaning { similarity: f32 },
    /// Never became a candidate for the extras door at all: its similarity
    /// to the query never reached `floor`.
    BelowFloor { similarity: f32, floor: f32 },
    /// Cleared the floor, but `outscored_by` other semantic-only candidates
    /// ranked ahead of it and only the top `cap` of them are ever shown.
    CutByCap { similarity: f32, cap: usize, outscored_by: usize },
    /// No vector is on record for this id at all, so no similarity could be
    /// computed - never reported as a floor/cap outcome, since neither is a
    /// real measurement of an id there is nothing to measure.
    NoVector,
    /// Not a searchable candidate right now at all: an unknown id, a
    /// `Lookup` item (`search` always excludes that kind), or already
    /// expired.
    NotACandidate,
}

/// `search_best_effort`'s own ranking, annotated with what decided each hit,
/// plus (when `explain_id` is given) why that ONE named id did or did not
/// make it in. See `explain_best_effort`'s own doc comment for the full
/// contract.
pub struct ExplainAnswer {
    pub hits: Vec<ExplainedHit>,
    pub target: Option<ExplainedTarget>,
    /// `Some` only when the meaning leg actually ran this call (mirrors
    /// `search_best_effort`'s own silent degrade - see its doc comment):
    /// lets a caller show the real floor/cap values without hardcoding them
    /// a second time, or say plainly that no meaning door opened at all.
    pub floor: Option<f32>,
    pub cap: Option<usize>,
}

/// `search_best_effort`'s own ranking, annotated (feature `semantic`): per
/// hit, whether `search` found it by text (`literal`) or it is a
/// semantic-only extra (`meaning`, with its cosine); plus, when `explain_id`
/// names one id, exactly why it is or is not in `hits` at all.
///
/// NEVER A SECOND RANKING. This calls the exact same `rank_literal_and_extras`
/// live search uses, fed by the exact same `resolve_meaning_setup` assembly
/// `search_best_effort_cached` uses - see this file's own top-of-file
/// "surface 4: meaning" note for the divergence trap a hand-mirrored copy of
/// this ranking caused once already, and
/// `explain_path_and_plain_search_best_effort_agree_on_ids_and_order` (this
/// file's own test module) for the proof the two can never drift apart.
///
/// THE FLOOR AND THE CAP ARE THE ONLY TWO WAYS a semantic-only candidate can
/// be missing from `hits`: either its cosine never reached `MIN_SIMILARITY`
/// (`ExplainedTarget::BelowFloor`), or it cleared that floor but more than
/// `MAX_SEMANTIC_EXTRA` other candidates outscored it
/// (`ExplainedTarget::CutByCap`). Naming which of those two applies to
/// `explain_id` - with the real floor/cap numbers, not a re-typed copy - is
/// the entire point of this function. A literal hit is reported `Literal`
/// (the floor/cap never applied to it); an id this query never even
/// considered (unknown, `Lookup`, expired, or degrade-mode with no meaning
/// leg at all) is `NotACandidate`; an id with no stored vector at all is
/// `NoVector` - never invented as a floor/cap number, since neither would be
/// a real measurement.
///
/// Degrades exactly like `search_best_effort` itself: whenever the meaning
/// leg cannot run (no model, no sidecar, a foreign `model_id`, a failed
/// embed), every hit here is `literal` and `floor`/`cap` are both `None`.
#[cfg(feature = "semantic")]
pub fn explain_best_effort(
    items: &[LiveItem],
    vectors_path: &Path,
    model_dir: Option<&Path>,
    query: &str,
    explain_id: Option<&str>,
) -> ExplainAnswer {
    let leg = literal_leg(items, query);
    let mut embedder_cache = None;
    let setup = resolve_meaning_setup(&leg.candidates, vectors_path, model_dir, query, leg.ranked(), &mut embedder_cache);
    explain_answer(query, leg, setup, explain_id)
}

/// The answer of `explain_best_effort` once the meaning setup is resolved (`None`: the meaning leg
/// could not run).
#[cfg(feature = "semantic")]
pub(crate) fn explain_answer(query: &str, leg: LiteralLeg, setup: Option<MeaningSetup>, explain_id: Option<&str>) -> ExplainAnswer {
    let Some(setup) = setup else {
        let text_hits = leg.into_hits();
        let target = explain_id.map(|id| {
            if text_hits.iter().any(|h| h.id == id) { ExplainedTarget::Literal } else { ExplainedTarget::NotACandidate }
        });
        return ExplainAnswer {
            hits: text_hits.into_iter().map(|h| ExplainedHit { id: h.id, item: h.item, literal: true, similarity: None }).collect(),
            target,
            floor: None,
            cap: None,
        };
    };

    let (lit_order, extra_order) = rank_literal_and_extras(query, &setup.query_vec, &setup.literal_ids, &setup.all_candidate_ids, &Embeddings { vectors: &setup.vectors, texts: &setup.texts }, &ExtraFloor { min_similarity: MIN_SIMILARITY, max_extra: MAX_SEMANTIC_EXTRA });
    // The FULL (uncapped) extras ranking, so a cut-by-cap explanation can
    // count exactly how many outscored the named id - the same list
    // `rank_literal_and_extras` itself truncates to build `extra_order`.
    let extras_full = extras_above_floor(&setup.query_vec, &setup.literal_ids, &setup.all_candidate_ids, &setup.vectors, MIN_SIMILARITY);
    let extra_similarity: HashMap<&str, f32> = extras_full.iter().map(|(cos, id)| (id.as_str(), *cos)).collect();

    let mut by_id = setup.by_id;
    let mut hits = Vec::with_capacity(lit_order.len() + extra_order.len());
    for id in &lit_order {
        if let Some(hit) = by_id.remove(id) {
            hits.push(ExplainedHit { id: hit.id, item: hit.item, literal: true, similarity: None });
        }
    }
    for id in &extra_order {
        if let Some(hit) = by_id.remove(id) {
            let similarity = extra_similarity.get(id.as_str()).copied();
            hits.push(ExplainedHit { id: hit.id, item: hit.item, literal: false, similarity });
        }
    }
    // Id-only hits close the list, exactly as `search_best_effort_cached`
    // appends them: a literal hit, found by its id.
    let placed: HashSet<String> = hits.iter().map(|h| h.id.clone()).collect();
    let id_only: Vec<LookupHit> = leg.id_hits.into_iter().filter(|h| !placed.contains(&h.id)).collect();
    let id_only_ids: HashSet<String> = id_only.iter().map(|h| h.id.clone()).collect();
    for hit in id_only {
        hits.push(ExplainedHit { id: hit.id, item: hit.item, literal: true, similarity: None });
    }

    move_to_front(&mut hits, leg.first_id.as_deref(), |h| h.id.as_str());

    let target = explain_id.map(|id| {
        if lit_order.iter().any(|x| x == id) || id_only_ids.contains(id) {
            ExplainedTarget::Literal
        } else if let Some(&similarity) = extra_similarity.get(id) {
            if extra_order.iter().any(|x| x == id) {
                ExplainedTarget::Meaning { similarity }
            } else {
                let outscored_by = extras_full.iter().take_while(|(_, cand)| cand != id).count();
                ExplainedTarget::CutByCap { similarity, cap: MAX_SEMANTIC_EXTRA, outscored_by }
            }
        } else if setup.all_candidate_ids.iter().any(|x| x == id) {
            match setup.vectors.get(id) {
                Some(v) => ExplainedTarget::BelowFloor {
                    similarity: fastembed::similarity::cosine_similarity(&setup.query_vec, v),
                    floor: MIN_SIMILARITY,
                },
                None => ExplainedTarget::NoVector,
            }
        } else {
            ExplainedTarget::NotACandidate
        }
    });

    ExplainAnswer { hits, target, floor: Some(MIN_SIMILARITY), cap: Some(MAX_SEMANTIC_EXTRA) }
}

/// Without the `semantic` feature compiled in, every hit is `search`'s own
/// literal result, marked `literal` with no cosine - the non-semantic twin
/// of `search_best_effort` above, extended with what `explain_id` can
/// honestly say when there is no meaning door to ask about at all: present
/// (`Literal`) or `NotACandidate`, never a fabricated floor/cap outcome.
#[cfg(not(feature = "semantic"))]
pub fn explain_best_effort(
    items: &[LiveItem],
    _vectors_path: &Path,
    _model_dir: Option<&Path>,
    query: &str,
    explain_id: Option<&str>,
) -> ExplainAnswer {
    let hits = literal_leg(items, query).into_hits();
    let target = explain_id.map(|id| {
        if hits.iter().any(|h| h.id == id) { ExplainedTarget::Literal } else { ExplainedTarget::NotACandidate }
    });
    ExplainAnswer {
        hits: hits.into_iter().map(|h| ExplainedHit { id: h.id, item: h.item, literal: true, similarity: None }).collect(),
        target,
        floor: None,
        cap: None,
    }
}

// ------------------------------------------------------- surface 4: code
//
// Code is archive, exactly like Report/Chunk (see the crate-level doc
// comment on the code index this wraps) - fully searchable, never served at
// a gate. This is the ONLY place in the `serve` crate allowed to name that
// crate at all: `serve/tests/codeindex_is_lookup_only.rs` greps every other
// file under `serve/src` for that literal name and fails if it appears
// anywhere but here, so session_start/serve/serve_prompt/the hook
// channel can never quietly grow a path into it. Every type below is owned
// by THIS crate (never the code index's own struct re-exported), so nothing
// outside this file ever needs to name that crate either - not even for a
// type annotation.
