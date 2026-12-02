use super::*;

/// Does this item's text or any of its tags contain `needle`, already
/// lowercased by the caller? The one place the haystack is defined, so the
/// phrase pass and the all-words fallback can never search different fields.
pub(crate) fn haystack_contains(hit: &LookupHit, needle: &str) -> bool {
    hit.item.text.to_lowercase().contains(needle)
        || hit.item.tags.iter().any(|t| t.to_lowercase().contains(needle))
}

/// The fewest letters a prompt word needs to count as a distinctive word of its own.
pub(crate) const MIN_DISTINCTIVE_WORD_CHARS: usize = 5;

/// The words of a prompt that can point at a note: lowercase, at least
/// `MIN_DISTINCTIVE_WORD_CHARS` characters, each once.
pub fn distinctive_words(prompt: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in prompt.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase) {
        if word.chars().count() >= MIN_DISTINCTIVE_WORD_CHARS && !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// Does the item's text or any tag hold one of `words` (lookup's own haystack and
/// word test: the whole word, or for a long all-letters word its first letters)?
pub fn shares_a_word(item: &Item, words: &[String]) -> bool {
    let hit = LookupHit { id: item.id.clone(), item: item.clone() };
    words.iter().any(|w| haystack_contains(&hit, w) || word_stem(w).is_some_and(|stem| haystack_contains(&hit, &stem)))
}

/// The other door: an explicit request for exactly one `Lookup`'s key, from
/// any project - never found by `search` above, only by naming the key
/// exactly (see `model::item::Kind`'s own doc comment and
/// `rank::a_lookup_answers_only_its_own_key_never_a_moment_or_target`, the
/// injection-side half of this same guarantee).
pub fn by_key(store: &EventStore, key: &str) -> Option<LookupHit> {
    let items = live_items(store);
    if let Some(li) =
        items.iter().find(|li| li.item.kind == Kind::Lookup && li.item.key.as_deref() == Some(key))
    {
        return Some(LookupHit { id: li.id.clone(), item: li.item.clone() });
    }
    // Why: the
    // write gate refuses a second register whose key differs "give or take
    // case and punctuation" - it says so in the refusal - while this door
    // compared the two spellings byte for byte. So a key the store itself
    // treats as taken could not be asked for under the spelling someone
    // remembered, and the answer was a flat "not found" about a register that
    // is right there. Both sides now read a key the same way; an exact
    // spelling still wins above, so nothing that resolved before resolves
    // differently.
    let wanted = model::store::normalize_for_comparison(key);
    items
        .into_iter()
        .find(|li| {
            li.item.kind == Kind::Lookup
                && li
                    .item
                    .key
                    .as_deref()
                    .is_some_and(|k| model::store::normalize_for_comparison(k) == wanted)
        })
        .map(|li| LookupHit { id: li.id, item: li.item })
}

// ---------------------------------------------------- surface 4: meaning
//
// `search_best_effort` returns `search`'s own literal hits PLUS the items a
// text match would have missed. When the semantic path is live it ALSO
// orders the literal hits by a fused lexical+meaning score (BM25 + cosine to
// the query), so the first result is the most relevant literal match, not
// the one with the smallest database id - the recall@1 fix (
// cosine-only at first). It never DROPS a literal hit, only reorders it.
// The plain `search()` fallback (no model, or no readable sidecar) still
// returns id order, unchanged.
//
// A BM25 lexical-fusion leg was tried TWICE. First attempt (A2/A3,
// `fused = bm_norm + lambda * max(cos, 0)`, mirroring 1.0's
// `recall_fused`) was REVERTED: the falsifiable prediction was that recall@1
// and the "report" category's recall@5 would move up together on the
// 2.0-native recall harness's 199 natural-language QUESTIONS
// (`serve/examples/recall_native.rs`), and the measured result was ZERO
// movement at every lambda tried - a root cause found on the same run: 0 of
// those 199 questions produce even one literal (substring) hit against the
// fact corpus at all, so the code path A2/A3 changed never once engaged.
// That was an INCONCLUSIVE test of the diagnosis, not a refutation: a
// question is essentially never a verbatim substring of a fact's own
// declarative text, so a natural-language battery cannot exercise
// literal-hit RANKING at all, only the short/identifier-style queries
// `lookup` is actually built for (a function name, a path, an error code)
// can.
//
// Second attempt, on the right instrument (see
// LANE-A-IDENTIFIER-BATTERY.md): a 112-query battery of SHORT
// identifier-style queries (one to four tokens - symbol/function names,
// file paths, command names, config keys, error strings, flag names), every
// one verified to produce >=1 literal hit, gold ids established by reading
// the corpus (never by the mechanism under test), split into a 57-query
// TUNE half and a 55-query HOLD-OUT half touched exactly once. BM25 fusion
// (lambda swept 1.0/1.5/2.5 on tune) beat the prior pure-cosine reorder on
// BOTH halves: hold-out recall@1 83.6% -> 92.7% (+9.1pp), recall@3 98.2% ->
// 100.0%. SHIPPED at lambda=2.5. See `rank_literal_and_extras`'s own doc
// comment and LANE-A-IDENTIFIER-BATTERY.md for the full numbers, all three
// arms measured (including a BM25-only arm that isolated whether cosine
// reordering was actively harmful - it tied fusion on recall@1 but lost on
// recall@3, so fusion, not lexical-only, is what shipped).
//
// MIN_SIMILARITY/MAX_SEMANTIC_EXTRA (the semantic-only EXTRAS door, never
// touched by the BM25 leg above - extras have no lexical signal to fuse
// with) are documented engineering defaults, not measured or tuned against
// any labeled evaluation set at the time they were chosen - see the
// 2.0-native recall harness for the eval pass that later confirmed/adjusted
// them.
