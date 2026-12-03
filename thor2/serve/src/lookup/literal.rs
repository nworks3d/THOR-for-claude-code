use super::*;

/// What the literal leg found, kept in the three groups it is found in so a
/// ranking step can keep each group in its own place.
///
/// * `text_hits`: items whose text or tags hold the query (the whole phrase,
///   or else every word). Exactly what this search found before ids and word
///   stems existed, in the same order (by id).
/// * `id_hits`: items found ONLY because their id holds the query (see
///   `id_matches`). They come after every hit above, never among them.
/// * `stem_hits`: only filled when both groups above found nothing at all:
///   items holding every word, where each long word may match by its first
///   letters (see `stem_len`). They stand where the literal hits would.
pub struct LiteralLeg {
    pub text_hits: Vec<LookupHit>,
    pub id_hits: Vec<LookupHit>,
    pub stem_hits: Vec<LookupHit>,
    /// The id of the item whose whole id is the whole query (trimmed, any
    /// case). That item goes first in every answer; it is the only hit that
    /// may move ahead of the others.
    pub first_id: Option<String>,
    /// Matches held back because their own expiry date has passed.
    pub withheld: usize,
    /// Every live item the leg looked through (all but the lookup kind), in store order: the meaning
    /// leg takes its extra candidates from here instead of folding the store a second time.
    #[cfg(feature = "semantic")]
    pub(crate) candidates: Vec<LookupHit>,
}

/// Move the element with this id to the front, keeping the others in order.
pub(crate) fn move_to_front<T>(items: &mut Vec<T>, id: Option<&str>, id_of: impl Fn(&T) -> &str) {
    if let Some(at) = id.and_then(|id| items.iter().position(|x| id_of(x) == id)) {
        let x = items.remove(at);
        items.insert(0, x);
    }
}

impl LiteralLeg {
    /// Everything the literal leg found, in the order a plain search answers:
    /// text hits, then id-only hits, then stem hits.
    pub fn into_hits(self) -> Vec<LookupHit> {
        let mut all = self.text_hits;
        all.extend(self.id_hits);
        all.extend(self.stem_hits);
        move_to_front(&mut all, self.first_id.as_deref(), |h| h.id.as_str());
        all
    }

    /// Did the literal leg find anything that is not held back?
    pub fn found_any(&self) -> bool {
        !(self.text_hits.is_empty() && self.id_hits.is_empty() && self.stem_hits.is_empty())
    }

    /// True when the hits stand on word stems alone: nothing held the exact
    /// words and no id held them either.
    pub fn stem_only(&self) -> bool {
        self.text_hits.is_empty() && self.id_hits.is_empty() && !self.stem_hits.is_empty()
    }

    /// The group that the meaning ranking treats as "the literal hits": the
    /// text hits, or, when there are none, the stem hits.
    #[cfg(feature = "semantic")]
    pub(crate) fn ranked(&self) -> &[LookupHit] {
        if self.text_hits.is_empty() { &self.stem_hits } else { &self.text_hits }
    }
}

/// One line for a reply whose hits stand on word stems alone. Lives here for
/// the reason `meaning_only_note` does: one wording for every door.
pub fn stem_match_note() -> &'static str {
    "note: no item contained these exact words - the hit(s) above match on word stems (the first letters of \
     each long word, so other forms of a word are found too). Check that they really are what you meant."
}

/// The one line a reply owes its caller when the search found no literal
/// answer: no matches at all, meaning-search hits only, or word-stem hits only.
/// A memory search that ends there is not an answer: the project's own files
/// are the other source. `None` when literal hits were found. One wording for
/// every door (the agent's `lookup` tool and the CLI `search`).
pub fn look_in_files_hint(no_matches: bool, literal_found_any: bool, stems_only: bool) -> Option<&'static str> {
    if no_matches || !literal_found_any || stems_only {
        Some(LOOK_IN_FILES_HINT)
    } else {
        None
    }
}

/// The wording of `look_in_files_hint`. Under about 220 characters.
pub const LOOK_IN_FILES_HINT: &str = "next: retry with one or two distinctive words, one question per search. The memory is one source: \
     also check the project's own files; do not answer from a hit that only resembles the question; say so if not found.";

/// A query word shorter than this is never looked for inside an id, and a
/// word shorter than `MIN_STEM_WORD_LETTERS` is never cut down to a stem.
pub(crate) const MIN_ID_WORD_CHARS: usize = 4;

pub(crate) const MIN_STEM_WORD_LETTERS: usize = 6;

/// More stem hits than this and the whole stem step is dropped for the query.
pub(crate) const MAX_STEM_HITS: usize = 10;

/// How many leading letters of an `n`-letter word make its stem: all but the
/// last three, and never fewer than five.
///
/// CHOSEN BY MEASUREMENT (a copy of the store with 4,896 live
/// items; the 30 word-form probes of the retrieval review plus 42 queries made
/// by giving a word of a real item an "-ing" ending). Rules tried: cut 2, cut
/// 3 with a floor of 3, 4 or 5 letters, cut 4 with a floor of 4, 5 or 6, cut 5
/// with a floor of 5. Cutting only two missed every inflected form. All the
/// others passed the acceptance rule (no probe returns more than 10 stem hits
/// unless its target is among them), and cut 3 with a floor of 5 found the
/// target as often as any of them (3 of 3 probes, 38 of 38 inflected queries)
/// with the fewest extra hits (7 at most on a probe; cut 4 gave 21 on one).
/// A floor of 3 or 4 let wrong items into a probe's stem hits.
pub(crate) fn stem_len(n: usize) -> usize {
    n.saturating_sub(3).max(5)
}

/// A hex group of exactly these lengths, in this order, joined by hyphens.
pub(crate) fn hex_groups(text: &str, lens: &[usize]) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == lens.len()
        && parts.iter().zip(lens).all(|(p, n)| p.len() == *n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Is this id one the system made up (`a-`, `b-`, `c-`, `mem-` or `mcp-` and
/// then 8 or 16 hex digits, or a uuid) rather than a slug a person can read?
/// A machine id says nothing, so a query word never matches inside it.
pub(crate) fn is_machine_id(id: &str) -> bool {
    let lower = id.to_lowercase();
    let tail = lower.rsplit(':').next().unwrap_or(&lower);
    let Some((prefix, rest)) = tail.split_once('-') else { return false };
    matches!(prefix, "a" | "b" | "c" | "mem" | "mcp")
        && (hex_groups(rest, &[8]) || hex_groups(rest, &[16]) || hex_groups(rest, &[8, 4, 4, 4, 12]))
}

/// Does this item's id answer `needle` (already lowercased)? Two ways: the
/// needle IS the whole id (any id), or the id is a readable slug and holds a
/// needle of at least `MIN_ID_WORD_CHARS` characters.
pub(crate) fn id_matches(hit: &LookupHit, needle: &str) -> bool {
    let id = hit.id.to_lowercase();
    if id == needle {
        return true;
    }
    needle.chars().count() >= MIN_ID_WORD_CHARS && !is_machine_id(&id) && id.contains(needle)
}

/// The first letters of a long all-letters word, or `None` for a word that is
/// matched whole.
pub(crate) fn word_stem(word: &str) -> Option<String> {
    let n = word.chars().count();
    if n < MIN_STEM_WORD_LETTERS || !word.chars().all(char::is_alphabetic) {
        return None;
    }
    Some(word.chars().take(stem_len(n)).collect())
}

/// The literal leg: see `LiteralLeg`.
///
/// The phrase and all-words steps are unchanged for text and tags. Added on
/// top, never in front: the id as a third place to look (a hit found only by
/// its id goes to `id_hits`), and, only when nothing at all was found, the
/// all-words step again with word stems.
///
/// Reads the live items it is handed (`live_items`, folded ONCE per call by the caller), never
/// the store, so one lookup that needs the leg more than once folds the memory once.
pub fn literal_leg(items: &[LiveItem], query: &str) -> LiteralLeg {
    let q = query.to_lowercase();
    let today = today();
    let words: Vec<String> = q.split_whitespace().map(str::to_string).collect();

    let candidates: Vec<LookupHit> = items
        .iter()
        .filter(|li| li.item.kind != Kind::Lookup)
        .map(|li| LookupHit { id: li.id.clone(), item: li.item.clone() })
        .collect();

    let phrase_hit: Vec<bool> = candidates.iter().map(|h| haystack_contains(h, &q)).collect();
    let any_phrase = phrase_hit.iter().any(|hit| *hit);

    // Why: reported from a real session and reproduced
    // here: the whole query was matched as ONE substring, so a natural
    // multi-word search found nothing at all. "release checklist launch"
    // returned zero while every word appeared in the store, and the only
    // queries that worked were single distinctive words - which then returned
    // hundreds. Search was all or nothing.
    //
    // The fallback requires EVERY word the caller typed, in any order. That is
    // an AND, not an OR: it can never return an item missing one of their
    // words, and it only runs when the phrase match already found nothing, so
    // it can never change or reorder a result that already worked.
    let use_all_words = !any_phrase && words.len() > 1;
    let in_text: Vec<bool> = candidates
        .iter()
        .zip(&phrase_hit)
        .map(|(h, on_phrase)| if use_all_words { words.iter().all(|w| haystack_contains(h, w)) } else { *on_phrase })
        .collect();

    // THE ID AS A THIRD PLACE TO LOOK. Same two steps as above, gated the same
    // way, but only for items the text step did not already take: a day-named
    // report whose date lives in its id, a slug word the text spells another
    // way. These never displace a hit above.
    let in_id: Vec<bool> = candidates
        .iter()
        .zip(&in_text)
        .map(|(h, text)| {
            !*text
                && (id_matches(h, q.trim())
                    || (use_all_words && words.iter().all(|w| haystack_contains(h, w) || id_matches(h, w))))
        })
        .collect();

    // WORD FORMS, LAST RESORT: only when nothing above found a thing (not even
    // an expired thing - an expired match is still a match). Every word must
    // still be there; a long word may be there by its first letters.
    let nothing_yet = !in_text.iter().any(|b| *b) && !in_id.iter().any(|b| *b);
    let stems: Vec<Option<String>> = words.iter().map(|w| word_stem(w)).collect();
    let in_stem: Vec<bool> = if nothing_yet && words.len() > 1 && stems.iter().any(Option::is_some) {
        candidates
            .iter()
            .map(|h| {
                words.iter().zip(&stems).all(|(w, stem)| {
                    haystack_contains(h, w)
                        || id_matches(h, w)
                        || stem.as_deref().is_some_and(|s| haystack_contains(h, s) || id_matches(h, s))
                })
            })
            .collect()
    } else {
        vec![false; candidates.len()]
    };

    let mut text_hits = Vec::new();
    let mut id_hits = Vec::new();
    let mut stem_hits = Vec::new();
    let mut withheld = 0;
    let mut stem_expired = 0;
    for (i, hit) in candidates.iter().enumerate() {
        let (group, expired_count) = if in_text[i] {
            (&mut text_hits, &mut withheld)
        } else if in_id[i] {
            (&mut id_hits, &mut withheld)
        } else if in_stem[i] {
            (&mut stem_hits, &mut stem_expired)
        } else {
            continue;
        };
        if is_expired(&hit.item, &today) {
            *expired_count += 1;
        } else {
            group.push(hit.clone());
        }
    }
    // A stem step that came back wide is dropped whole, as if it had not run:
    // its hits would stand before the meaning hits and push out hits that
    // were shown before. Expired stem matches are dropped with it.
    if stem_hits.len() + stem_expired > MAX_STEM_HITS {
        stem_hits.clear();
        stem_expired = 0;
    }
    withheld += stem_expired;
    for group in [&mut text_hits, &mut id_hits, &mut stem_hits] {
        group.sort_by(|a, b| a.id.cmp(&b.id));
    }
    let whole = q.trim();
    let first_id = text_hits
        .iter()
        .chain(&id_hits)
        .map(|h| h.id.as_str())
        .find(|id| id.to_lowercase() == whole)
        .map(str::to_string);
    LiteralLeg {
        text_hits,
        id_hits,
        stem_hits,
        first_id,
        withheld,
        #[cfg(feature = "semantic")]
        candidates,
    }
}
