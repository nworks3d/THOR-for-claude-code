use super::*;

/// Minimum cosine similarity for a semantic-only hit (one `search` did not
/// already find) to be included at all. Raised from 0.45:
/// measured on the 2.0-native recall harness (`serve/examples/
/// recall_native.rs`), calling the SAME shared ranking function live uses
/// (`rank_literal_and_extras`), at a true uniform floor (every candidate
/// individually filtered, not just the top one - see that harness's own
/// note on why its exploratory "silence-gate grid" is NOT this number). At
/// 0.50: mean no-answer padding drops from 2.54 to 0.82 results per
/// no-answer query (~68%, not the ~29% an earlier, imprecisely-gated
/// measurement reported), for a SMALL but non-zero recall cost - 1 fewer
/// hit (out of 199) at both recall@3 (136->135) and recall@5 (151->150
/// expanded), all of it in the "report" category (recall@5 47%->44%,
/// 21/45->20/45); recall@1 is unaffected (52%). Kept anyway: a real recall
/// cost of ~0.5 percentage point against a much larger padding cut is still
/// a favorable trade for this floor - but "zero recall loss" (an earlier
/// claim, measured through a differently-shaped gate) does NOT hold up
/// under this direct measurement. See `LANE-A-RESULTS.md` for the full
/// numbers.
#[cfg(feature = "semantic")]
pub(crate) const MIN_SIMILARITY: f32 = 0.50;

/// How many semantic-only hits `search_best_effort` adds at most, beyond
/// whatever `search` already found - a rendering cap, not a claim that this
/// many are always relevant.
#[cfg(feature = "semantic")]
pub(crate) const MAX_SEMANTIC_EXTRA: usize = 10;

/// Lowercase alphanumeric tokens - the same simple split THOR 1.0's own
/// `tokens()` used (`thor/src/recall.rs`), minus the FTS5-escaping this
/// in-memory scorer never needs (it never builds a MATCH query).
#[cfg(feature = "semantic")]
pub(crate) fn bm25_tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(|t| t.to_lowercase()).collect()
}

/// Standard BM25 (Robertson/Sparck-Jones), `BM25_K1`/`BM25_B`, smoothed idf
/// (the "+1" form: always positive, never lets a term present in every pool
/// document swing the score negative). Computed over `pool_docs` - the
/// query's OWN literal-hit pool, the only lexical index cheaply available
/// here (see this function's caller's own doc comment on why `event_fts`
/// was rejected as a lexical source).
#[cfg(feature = "semantic")]
pub(crate) fn bm25_raw_scores(pool_docs: &[Vec<String>], query_tokens: &[String]) -> Vec<f64> {
    let n = pool_docs.len();
    if n == 0 {
        return Vec::new();
    }
    let doc_len: Vec<usize> = pool_docs.iter().map(|d| d.len()).collect();
    let avgdl: f64 = doc_len.iter().sum::<usize>() as f64 / n as f64;

    let distinct_terms: Vec<&str> = {
        let mut seen = HashSet::new();
        query_tokens.iter().map(String::as_str).filter(|t| seen.insert(*t)).collect()
    };
    let idf: HashMap<&str, f64> = distinct_terms
        .iter()
        .map(|&t| {
            let df = pool_docs.iter().filter(|d| d.iter().any(|w| w == t)).count() as f64;
            (t, (((n as f64 - df + 0.5) / (df + 0.5)) + 1.0).ln())
        })
        .collect();

    pool_docs
        .iter()
        .enumerate()
        .map(|(i, doc)| {
            let dl = doc_len[i] as f64;
            distinct_terms
                .iter()
                .map(|&t| {
                    let f = doc.iter().filter(|w| w.as_str() == t).count() as f64;
                    if f == 0.0 {
                        return 0.0;
                    }
                    idf[t] * (f * (BM25_K1 + 1.0)) / (f + BM25_K1 * (1.0 - BM25_B + BM25_B * dl / avgdl))
                })
                .sum()
        })
        .collect()
}

/// Min-max normalize to `[0,1]` over the pool; an all-equal pool (max==min,
/// including the empty/all-zero case) carries no discriminating BM25
/// signal, so every score is set to 0.0 (fused ranking then falls back to
/// cosine alone) rather than an arbitrary constant.
#[cfg(feature = "semantic")]
pub(crate) fn bm25_min_max_normalize(scores: &[f64]) -> Vec<f64> {
    let max = scores.iter().cloned().fold(f64::MIN, f64::max);
    let min = scores.iter().cloned().fold(f64::MAX, f64::min);
    // Written with partial_cmp so a NaN still counts as "no spread", exactly as the negated comparison did.
    if max.partial_cmp(&min) != Some(std::cmp::Ordering::Greater) {
        return vec![0.0; scores.len()];
    }
    scores.iter().map(|s| (s - min) / (max - min)).collect()
}

/// Standard BM25 defaults. `LAMBDA` is the fusion weight on cosine: `fused =
/// bm_norm + LAMBDA * max(cos, 0)`, mirroring THOR 1.0's `recall_fused`
/// (`bm_norm + lambda*max(cos,0)`, see `thor/src/recall.rs`).
#[cfg(feature = "semantic")]
pub(crate) const BM25_K1: f64 = 1.2;

#[cfg(feature = "semantic")]
pub(crate) const BM25_B: f64 = 0.75;

/// Swept 1.0/1.5/2.5 on a 57-query TUNE half of a 112-query identifier
/// battery (see LANE-A-IDENTIFIER-BATTERY.md): 2.5 was never
/// worse and sometimes strictly better than 1.0/1.5 on recall@3 in both
/// halves. Verified ONCE on the 55-query HOLD-OUT half, untouched until
/// then: recall@1 83.6% -> 92.7% (+9.1pp), recall@3 98.2% -> 100.0%,
/// recall@5 98.2% -> 100.0%, all vs the prior pure-cosine reorder (Arm A).
/// A pure-BM25 arm (lambda=0, isolating whether cosine reordering was
/// ACTIVELY harmful) tied fusion on hold-out recall@1 and lost on recall@3
/// - fusion (not lexical-only) is what ships, since it never underperforms
///   lexical-only and keeps a semantic fallback for query shapes outside this
///   battery.
#[cfg(feature = "semantic")]
pub(crate) const BM25_LAMBDA: f64 = 2.5;

/// THE shared ranking core (A1; BM25-fused literal ranking
/// see LANE-A-IDENTIFIER-BATTERY.md): both
/// `search_best_effort_cached` (live, below) and
/// `serve/examples/recall_native.rs` (the 2.0-native eval harness) call this
/// ONE function for literal-hit reordering plus the semantic-only extras, so
/// the two can never silently diverge on what "best" means - the exact trap
/// flagged when the harness carried its own hand-mirrored copy of this
/// logic.
///
/// Reorders `literal_ids` (already `search`'s own hits - never dropped,
/// never added to, order otherwise arbitrary) by a FUSED score:
/// `bm_norm + BM25_LAMBDA * max(cos, 0)`, where `bm_norm` is an in-memory
/// BM25 score (over `texts`, min-max normalized across `literal_ids`'
/// own pool) and `cos` is cosine similarity to the query. This replaced a
/// pure-cosine reorder (the recall@1 fix) after the BM25 leg was
/// first tried and reverted against a natural-language battery that turned
/// out to produce zero literal hits (A2/A3, see this file's own "surface 4:
/// meaning" section comment), then re-tried and CONFIRMED on a battery of
/// short identifier-style queries - the shape this door is actually built
/// for.
///
/// A literal hit whose vector or text is missing is never dropped and never
/// forced to a fixed last place any more: missing text means an empty BM25
/// document (contributes 0 to `bm_norm`), missing cosine contributes 0 to
/// the fused score - the hit still competes on whatever signal IS
/// available, rather than always sinking below every scored hit regardless
/// of how relevant it actually is.
///
/// Then picks the semantic-only extras (every `all_candidate_ids` id NOT
/// already in `literal_ids`) by cosine alone, above `min_similarity`, best
/// first, capped at `max_extra` - UNCHANGED by the BM25 leg: extras are a
/// semantic-only door, cosine is the only signal that applies to them.
/// The fused score (`bm_norm + BM25_LAMBDA * max(cos,0)`) and the raw cosine
/// each literal hit drew on, in the SAME order as `literal_ids` - the exact
/// per-candidate numbers `rank_literal_and_extras` sorts by, factored out so
/// a caller that needs to EXPLAIN a literal hit's own score (see
/// `explain_best_effort`) reads it from the one place it is computed rather
/// than a second, possibly-drifting copy (this file's own "surface 4:
/// meaning" note above tells the story of the divergence trap a
/// hand-mirrored copy of this ranking caused once already).
#[cfg(feature = "semantic")]
pub(crate) fn literal_fused_scores(
    query: &str,
    query_vec: &[f32],
    literal_ids: &[String],
    vectors: &HashMap<String, Vec<f32>>,
    texts: &HashMap<String, String>,
) -> Vec<(f64, Option<f32>)> {
    let cosine = |id: &str| vectors.get(id).map(|v| fastembed::similarity::cosine_similarity(query_vec, v));
    let query_tokens = bm25_tokenize(query);
    let pool_docs: Vec<Vec<String>> =
        literal_ids.iter().map(|id| bm25_tokenize(texts.get(id).map(String::as_str).unwrap_or(""))).collect();
    let raw = bm25_raw_scores(&pool_docs, &query_tokens);
    let bm_norm = bm25_min_max_normalize(&raw);

    literal_ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let cos = cosine(id);
            let fused = bm_norm[i] + BM25_LAMBDA * cos.map(|c| c as f64).unwrap_or(0.0).max(0.0);
            (fused, cos)
        })
        .collect()
}

/// Every semantic-only candidate (any `all_candidate_ids` entry not already
/// in `literal_ids`) whose cosine to the query is `>= min_similarity`,
/// sorted best first (cosine desc, id asc as a tie-break) - the FULL list,
/// before `rank_literal_and_extras`'s own cap trims it to `max_extra`.
/// Factored out so the live cap and `explain_best_effort`'s "how many
/// outscored it" count read the identical order, never two.
#[cfg(feature = "semantic")]
pub(crate) fn extras_above_floor(
    query_vec: &[f32],
    literal_ids: &[String],
    all_candidate_ids: &[String],
    vectors: &HashMap<String, Vec<f32>>,
    min_similarity: f32,
) -> Vec<(f32, String)> {
    let cosine = |id: &str| vectors.get(id).map(|v| fastembed::similarity::cosine_similarity(query_vec, v));
    let literal_set: HashSet<&str> = literal_ids.iter().map(String::as_str).collect();
    let mut extras: Vec<(f32, String)> = all_candidate_ids
        .iter()
        .filter(|id| !literal_set.contains(id.as_str()))
        .filter_map(|id| cosine(id).map(|s| (s, id.clone())))
        .filter(|(s, _)| *s >= min_similarity)
        .collect();
    extras.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    extras
}

/// The embeddings and the texts of the candidates being ranked (`rank_literal_and_extras`).
#[cfg(feature = "semantic")]
#[derive(Clone, Copy)]
pub struct Embeddings<'a> {
    pub vectors: &'a HashMap<String, Vec<f32>>,
    pub texts: &'a HashMap<String, String>,
}

/// Which candidates that are not literal hits are added, and how many (`rank_literal_and_extras`).
#[cfg(feature = "semantic")]
#[derive(Clone, Copy)]
pub struct ExtraFloor {
    /// The lowest cosine to the query that earns a place.
    pub min_similarity: f32,
    /// The most that are added.
    pub max_extra: usize,
}

#[cfg(feature = "semantic")]
pub fn rank_literal_and_extras(
    query: &str,
    query_vec: &[f32],
    literal_ids: &[String],
    all_candidate_ids: &[String],
    embeddings: &Embeddings,
    floor: &ExtraFloor,
) -> (Vec<String>, Vec<String>) {
    let Embeddings { vectors, texts } = *embeddings;
    let ExtraFloor { min_similarity, max_extra } = *floor;
    let mut lit: Vec<(f64, String)> = literal_ids
        .iter()
        .cloned()
        .zip(literal_fused_scores(query, query_vec, literal_ids, vectors, texts))
        .map(|(id, (fused, _))| (fused, id))
        .collect();
    lit.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let lit: Vec<String> = lit.into_iter().map(|(_, id)| id).collect();

    let mut extras = extras_above_floor(query_vec, literal_ids, all_candidate_ids, vectors, min_similarity);
    extras.truncate(max_extra);

    (lit, extras.into_iter().map(|(_, id)| id).collect())
}
