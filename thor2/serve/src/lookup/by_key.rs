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
pub fn by_key(store: &EventStore, key: &str) -> anyhow::Result<Option<LookupHit>> {
    let items = live_items(store)?;
    if let Some(li) =
        items.iter().find(|li| li.item.kind == Kind::Lookup && li.item.key.as_deref() == Some(key))
    {
        return Ok(Some(LookupHit { id: li.id.clone(), item: li.item.clone() }));
    }
    // The write gate refuses a second register whose key differs "give or take case and
    // punctuation", so this door reads both sides the same way: a key the store treats as taken
    // can be asked for under the spelling someone remembered. An exact spelling wins above.
    let wanted = model::store::normalize_for_comparison(key);
    Ok(items
        .into_iter()
        .find(|li| {
            li.item.kind == Kind::Lookup
                && li
                    .item
                    .key
                    .as_deref()
                    .is_some_and(|k| model::store::normalize_for_comparison(k) == wanted)
        })
        .map(|li| LookupHit { id: li.id, item: li.item }))
}
