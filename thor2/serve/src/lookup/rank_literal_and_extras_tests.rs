#![cfg(test)]

use super::*;

fn v(vectors: &mut HashMap<String, Vec<f32>>, id: &str, vec: Vec<f32>) {
    vectors.insert(id.to_string(), vec);
}

#[test]
fn literal_hits_are_reordered_by_the_fused_score_never_dropped_or_added_to() {
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    v(&mut vectors, "weak", vec![0.6, 0.8]); // lower cosine to [1,0]
    v(&mut vectors, "strong", vec![0.99, 0.14]); // higher cosine to [1,0]
    let literal_ids = vec!["weak".to_string(), "strong".to_string()];
    let texts = HashMap::new();
    let (lit, extras) = rank_literal_and_extras("", &query_vec, &literal_ids, &[], &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.0, max_extra: 10 });
    assert_eq!(lit, vec!["strong".to_string(), "weak".to_string()], "the more similar literal hit must come first");
    assert!(extras.is_empty(), "an empty candidate pool yields no extras");
    let mut lit_sorted = lit.clone();
    lit_sorted.sort();
    assert_eq!(lit_sorted, vec!["strong".to_string(), "weak".to_string()], "reordering never drops or adds a literal hit");
}

#[test]
fn a_literal_hit_with_no_vector_and_no_bm25_signal_ranks_by_cosine_alone() {
    // Named after the defect the OLD cosine-only version guarded
    // differently (an unconditional "sink to last" rule): under the
    // fused score a missing vector contributes 0 to the cosine term
    // rather than forcing a fixed last place, so this case still ends
    // up in the same order here (no BM25 signal for either id, so the
    // one WITH a positive cosine wins) - but see the BM25-signal tests
    // below for a case where a missing-vector hit now WINS outright.
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    v(&mut vectors, "scored", vec![0.5, 0.5]);
    // "unscored" has no entry in `vectors` at all.
    let literal_ids = vec!["unscored".to_string(), "scored".to_string()];
    let texts = HashMap::new();
    let (lit, _) = rank_literal_and_extras("", &query_vec, &literal_ids, &[], &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.0, max_extra: 10 });
    assert_eq!(lit, vec!["scored".to_string(), "unscored".to_string()], "with no BM25 signal, a hit with no vector never jumps ahead of a scored one");
}

#[test]
fn semantic_extras_respect_the_floor_and_the_cap_and_exclude_literal_ids() {
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    v(&mut vectors, "lit1", vec![1.0, 0.0]); // a literal hit - must never appear as an extra too
    v(&mut vectors, "below_floor", vec![0.0, 1.0]); // cosine 0.0, below any positive floor
    for i in 0..15 {
        // 15 candidates all comfortably above the floor, to prove the cap trims to 10.
        v(&mut vectors, &format!("extra{i}"), vec![0.9, 0.1]);
    }
    let literal_ids = vec!["lit1".to_string()];
    let all_ids: Vec<String> = vectors.keys().cloned().collect();
    let texts = HashMap::new();
    let (lit, extras) = rank_literal_and_extras("", &query_vec, &literal_ids, &all_ids, &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.5, max_extra: 10 });
    assert_eq!(lit, vec!["lit1".to_string()]);
    assert_eq!(extras.len(), 10, "the cap must never be exceeded");
    assert!(!extras.contains(&"lit1".to_string()), "a literal hit must never also appear as an extra");
    assert!(!extras.contains(&"below_floor".to_string()), "an extra below the floor must never be included");
}

#[test]
fn no_literal_hits_and_no_extras_above_floor_yields_nothing() {
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    v(&mut vectors, "far", vec![-1.0, 0.0]); // cosine -1.0
    let texts = HashMap::new();
    let (lit, extras) = rank_literal_and_extras("", &query_vec, &[], &["far".to_string()], &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.45, max_extra: 10 });
    assert!(lit.is_empty());
    assert!(extras.is_empty(), "a candidate scoring below the floor must never be added as an extra");
}

#[test]
fn bm25_breaks_a_cosine_tie_via_term_frequency_and_length_normalization() {
    // Both hits get the SAME cosine, so the fused ranking can only be
    // decided by the BM25 term - proves the lexical leg actually
    // contributes signal, not just a cosine pass-through.
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    v(&mut vectors, "freq_hit", vec![0.5, 0.8660254]); // cos 0.5, tied with below
    v(&mut vectors, "single_hit", vec![0.5, 0.8660254]); // cos 0.5, tied with above
    let literal_ids = vec!["freq_hit".to_string(), "single_hit".to_string()];
    let mut texts = HashMap::new();
    texts.insert("freq_hit".to_string(), "uniquetoken uniquetoken uniquetoken".to_string());
    texts.insert("single_hit".to_string(), "uniquetoken other unrelated padding words more".to_string());
    let (lit, _) = rank_literal_and_extras("uniquetoken", &query_vec, &literal_ids, &[], &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.0, max_extra: 10 });
    assert_eq!(
        lit,
        vec!["freq_hit".to_string(), "single_hit".to_string()],
        "with tied cosine, higher term frequency (length-normalized) must win"
    );
}

#[test]
fn a_literal_hit_with_no_vector_can_still_outrank_a_vectored_one_via_bm25() {
    // The behavior change this documents: a missing vector no longer
    // forces a fixed last place (contrast with the cosine-only test
    // above) - a strong enough BM25 signal can outrank a hit that DOES
    // have a vector but a weak one and a weak keyword match.
    let mut vectors = HashMap::new();
    let query_vec = vec![1.0, 0.0];
    // "no_vector_strong_bm25" has NO entry in `vectors` at all.
    v(&mut vectors, "has_vector_weak_bm25", vec![0.3, 0.9539392]); // cos 0.3
    let literal_ids = vec!["no_vector_strong_bm25".to_string(), "has_vector_weak_bm25".to_string()];
    let mut texts = HashMap::new();
    texts.insert("no_vector_strong_bm25".to_string(), "rareterm rareterm rareterm rareterm rareterm".to_string());
    texts.insert("has_vector_weak_bm25".to_string(), "rareterm".to_string());
    let (lit, _) = rank_literal_and_extras("rareterm", &query_vec, &literal_ids, &[], &Embeddings { vectors: &vectors, texts: &texts }, &ExtraFloor { min_similarity: 0.0, max_extra: 10 });
    assert_eq!(
        lit,
        vec!["no_vector_strong_bm25".to_string(), "has_vector_weak_bm25".to_string()],
        "a missing vector must not force a hit to the bottom when its BM25 signal is strong enough"
    );
}
