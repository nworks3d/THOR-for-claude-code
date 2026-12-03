use super::*;

/// Surface 4 with meaning added on top of `search`'s plain text match
/// (feature `semantic`). `vectors_path` is the sidecar file (see
/// `semantic_paths::default_vectors_path`); `model_dir` overrides
/// `semantic_paths::default_model_dir` when given.
///
/// Every failure mode here degrades SILENTLY to exactly `search`'s own
/// result, never an error and never a panic - CONTRACT: "een ontbrekend
/// model is geen fout maar een stille terugval". That covers: no per-user
/// model directory resolves at all; the directory exists but is missing a
/// model file; the vector sidecar cannot be opened; the sidecar's own
/// `model_id` does not match `semantic_paths::MODEL_ID` (a stale or foreign
/// sidecar - checked BEFORE the embedder is ever loaded, so this is cheap
/// and, crucially, never trusts vectors from a different embedding space
/// for scoring); or the embedder itself fails to load or to embed the
/// query. `status`/`doctor` are what states which of these applies, never
/// this function - see `semantic_paths::mode_line`.
///
/// This is the throwaway-cache convenience form: a one-shot caller (the CLI)
/// pays the ONNX load cost every call regardless, so it has nothing to gain
/// from keeping a cache alive between calls. A long-lived caller (the MCP
/// server) should call `search_best_effort_cached` instead and keep its own
/// `Option<Embedder>` alive across calls - see that function's own doc
/// comment for the defect this split exists to close.
#[cfg(feature = "semantic")]
pub fn search_best_effort(
    store: &EventStore,
    vectors_path: &Path,
    model_dir: Option<&Path>,
    query: &str,
) -> anyhow::Result<Vec<LookupHit>> {
    let mut throwaway_cache = None;
    let leg = literal_leg(&live_items(store)?, query);
    Ok(search_best_effort_cached(leg, vectors_path, model_dir, query, &mut throwaway_cache))
}

/// Everything both `search_best_effort_cached` and `explain_best_effort`
/// need once the meaning leg's own setup has succeeded: the query's own
/// vector, the semantic-only candidates alongside the literal hits, and the
/// vectors covering both - one assembly, so the two functions can never
/// resolve a different candidate set for the same query.
#[cfg(feature = "semantic")]
pub(crate) struct MeaningSetup {
    pub(crate) query_vec: Vec<f32>,
    pub(crate) literal_ids: Vec<String>,
    /// The literal hits plus the semantic-only candidates - every id this
    /// query may rank over.
    pub(crate) all_candidate_ids: Vec<String>,
    pub(crate) vectors: HashMap<String, Vec<f32>>,
    pub(crate) texts: HashMap<String, String>,
    pub(crate) by_id: HashMap<String, LookupHit>,
}

/// Resolves everything `MeaningSetup` needs, or `None` at the first sign the
/// meaning leg cannot run right now - EXACTLY the silent-degrade conditions
/// `search_best_effort`'s own doc comment lists (no model directory, no
/// model files, an unreadable sidecar, a foreign `model_id`, or the embedder
/// failing to load/embed) - so a caller getting `None` here must fall back
/// to plain `text_hits`, never treat it as an error. Factored out of
/// `search_best_effort_cached` so `explain_best_effort` shares this ONE
/// assembly rather than re-deriving it.
#[cfg(feature = "semantic")]
pub(crate) fn resolve_meaning_setup(
    candidates: &[LookupHit],
    vectors_path: &Path,
    model_dir: Option<&Path>,
    query: &str,
    text_hits: &[LookupHit],
    embedder_cache: &mut Option<crate::embed::Embedder>,
) -> Option<MeaningSetup> {
    let model_dir = model_dir.map(Path::to_path_buf).or_else(crate::semantic_paths::default_model_dir)?;
    if !crate::semantic_paths::model_present(&model_dir) {
        return None;
    }
    let vs = crate::vectors::VectorStore::open(vectors_path).ok()?;
    if vs.model_id().as_deref() != Some(crate::semantic_paths::MODEL_ID) {
        // A stale or foreign sidecar: its numbers live in some other
        // embedding space entirely. Never trusted for scoring, no matter how
        // plausible a cosine value it might produce.
        return None;
    }
    if embedder_cache.is_none() {
        *embedder_cache = Some(crate::embed::Embedder::load(&model_dir).ok()?);
    }
    let embedder = embedder_cache.as_mut()?;
    let query_vec = embedder.embed_one(query).ok()?;
    meaning_setup_from(candidates, &vs, query_vec, text_hits)
}

/// The part of `resolve_meaning_setup` that needs no model: the query's own vector and the
/// opened sidecar are given, so a test can supply a hand-made query vector instead of loading
/// the ONNX embedder.
#[cfg(feature = "semantic")]
pub(crate) fn meaning_setup_from(
    candidates: &[LookupHit],
    vs: &crate::vectors::VectorStore,
    query_vec: Vec<f32>,
    text_hits: &[LookupHit],
) -> Option<MeaningSetup> {
    let already: HashSet<&str> = text_hits.iter().map(|h| h.id.as_str()).collect();
    // The same expiry rule the text side applies. Without this an item that
    // text search correctly held back could walk straight back in through the
    // meaning door - a filter with a second entrance is not a filter.
    let today = today();
    let sem_candidates: Vec<&LookupHit> = candidates
        .iter()
        .filter(|c| !already.contains(c.id.as_str()))
        .filter(|c| !is_expired(&c.item, &today))
        .collect();

    // One vector fetch covering BOTH the literal hits (to reorder them by
    // cosine) and the semantic-only candidates (the extras). If the sidecar
    // cannot be read right now, the caller keeps `search`'s own id order
    // rather than guess.
    let mut want_ids: Vec<String> = text_hits.iter().map(|h| h.id.clone()).collect();
    want_ids.extend(sem_candidates.iter().map(|li| li.id.clone()));
    // Best PART per item, not the item's single average: a long item is stored
    // as several vectors and answers with whichever piece the question is
    // actually about. A short item has exactly one part, so this is identical
    // to the old fetch for everything the current ranking was tuned on.
    let vectors = vs.get_many_best(&want_ids, &query_vec).ok()?;

    // `by_id` lets the ranking core work in plain ids and hand `LookupHit`s
    // back at the end. `text_hits` is only borrowed here (the caller may
    // still need it in its own degrade path), so its hits are cloned in.
    let literal_ids: Vec<String> = text_hits.iter().map(|h| h.id.clone()).collect();
    let mut by_id: HashMap<String, LookupHit> = HashMap::with_capacity(want_ids.len());
    for h in text_hits {
        by_id.insert(h.id.clone(), LookupHit { id: h.id.clone(), item: h.item.clone() });
    }
    for c in sem_candidates {
        by_id.insert(c.id.clone(), c.clone());
    }

    // Text for the BM25 leg of the literal-hit reorder: item TEXT ONLY, not tags (joining tags in
    // measurably changed the ranking against the configuration that was tuned). A literal hit that
    // matched only via a TAG gets an empty BM25 document (contributes 0, not dropped - it still
    // ranks on cosine); only the
    // literal hits need this at all, extras stay cosine-only.
    let texts: HashMap<String, String> =
        literal_ids.iter().filter_map(|id| by_id.get(id).map(|h| (id.clone(), h.item.text.clone()))).collect();

    Some(MeaningSetup { query_vec, literal_ids, all_candidate_ids: want_ids, vectors, texts, by_id })
}

/// Same as `search_best_effort`, except the caller supplies `embedder_cache`
/// and keeps it alive across repeated calls instead of a fresh one going out
/// of scope every time. It takes the literal leg the caller already built from
/// one fold of the live items (`literal_leg`), so the caller reads the leg's own
/// counts and folds the memory once.
///
/// Why: (GAP 1, found auditing the MCP server):
/// `search_best_effort` reloads the ONNX model from disk on every single
/// call. That cost is unavoidable for a one-shot process (the CLI: one
/// call, then exit), but the MCP server (crate `mcp`, `ThorMcpServer`) is a
/// long-lived process that answers many `lookup` calls without ever
/// restarting - it was paying the full ONNX session init (roughly a second,
/// see `embed::Embedder`'s own doc comment) on every single one instead of
/// once for the life of the process.
///
/// `embedder_cache` starts `None`. The first call that reaches this point
/// loads the model and leaves it in the cache; a later call sharing the SAME
/// cache reuses it instead of loading again. A failed load leaves the cache
/// `None`, so a later call may retry it rather than being stuck failing
/// forever - the degrade-to-text-search fallback documented on
/// `search_best_effort` still applies exactly as before, call by call,
/// whichever way the embedder was obtained.
///
/// Assumes `model_dir` does not change across calls that share one cache -
/// true of the MCP server, whose model directory is resolved once and never
/// changes for the life of the process. A caller that might switch model
/// directories between calls must start a fresh cache for the new directory
/// rather than share the old one across the switch.
#[cfg(feature = "semantic")]
pub fn search_best_effort_cached(
    leg: LiteralLeg,
    vectors_path: &Path,
    model_dir: Option<&Path>,
    query: &str,
    embedder_cache: &mut Option<crate::embed::Embedder>,
) -> Vec<LookupHit> {
    let setup = resolve_meaning_setup(&leg.candidates, vectors_path, model_dir, query, leg.ranked(), embedder_cache);
    meaning_answer(query, leg, setup)
}

/// The answer of `search_best_effort_cached` once the meaning setup is resolved (`None`: the
/// literal hits alone).
#[cfg(feature = "semantic")]
pub(crate) fn meaning_answer(query: &str, leg: LiteralLeg, setup: Option<MeaningSetup>) -> Vec<LookupHit> {
    let Some(setup) = setup else {
        return leg.into_hits();
    };

    // THE recall@1 fix (cosine-only at first; BM25-fused
    // The first result must be the most relevant literal
    // match, not the one with the smallest database id. A literal match is
    // already a strong signal, so NONE are dropped here - they are only
    // reordered.
    let (lit_order, extra_order) = rank_literal_and_extras(query, &setup.query_vec, &setup.literal_ids, &setup.all_candidate_ids, &Embeddings { vectors: &setup.vectors, texts: &setup.texts }, &ExtraFloor { min_similarity: MIN_SIMILARITY, max_extra: MAX_SEMANTIC_EXTRA });

    let mut by_id = setup.by_id;
    let mut out = Vec::with_capacity(lit_order.len() + extra_order.len() + leg.id_hits.len());
    for id in lit_order.into_iter().chain(extra_order) {
        if let Some(hit) = by_id.remove(&id) {
            out.push(hit);
        }
    }
    // Hits found only by their id come after everything the ranking above
    // placed, so no hit that was found before ever moves down for them. An
    // id hit the meaning leg already placed stays where it was placed.
    let placed: HashSet<String> = out.iter().map(|h| h.id.clone()).collect();
    out.extend(leg.id_hits.into_iter().filter(|h| !placed.contains(&h.id)));
    move_to_front(&mut out, leg.first_id.as_deref(), |h| h.id.as_str());
    out
}

/// Without the `semantic` feature compiled in, this is exactly `search` -
/// same name and signature as the feature-on version above, so every caller
/// (the CLI, in particular) compiles unchanged regardless of which build it
/// is.
#[cfg(not(feature = "semantic"))]
pub fn search_best_effort(store: &EventStore, _vectors_path: &Path, _model_dir: Option<&Path>, query: &str) -> anyhow::Result<Vec<LookupHit>> {
    search(store, query)
}
