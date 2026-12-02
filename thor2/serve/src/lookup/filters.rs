use super::*;

/// What a search is asked, as both doors (the agent's `lookup` tool and the CLI's `search`) hand
/// it to `finish`.
pub struct Ask<'a> {
    pub query: &'a str,
    pub scope: Option<&'a str>,
    pub kinds: &'a [Kind],
    pub include_evaluations: bool,
}

/// A finished answer: the hits in the order they are shown, how many the scope left standing
/// before the kind filter (for `other_kind_hint`), and how many evaluation reports were left out.
pub struct Finished {
    pub hits: Vec<LookupHit>,
    pub unfiltered_count: usize,
    pub evaluations_left_out: usize,
}

/// Take the evaluation reports out of `hits`, and say how many there were. They are THOR's own
/// weekly filings: long, and they restate the notes they judged, so a plain search drowns in them.
pub fn without_evaluation_reports(hits: Vec<LookupHit>) -> (Vec<LookupHit>, usize) {
    let total = hits.len();
    let kept: Vec<LookupHit> = hits.into_iter().filter(|h| !model::gate::is_evaluation_report(&h.item)).collect();
    let left_out = total - kept.len();
    (kept, left_out)
}

/// Move the Reports that are no evaluation report behind the rules, orientations and chunks,
/// keeping the order inside each group. A hit whose id is the whole query stays first.
pub fn reports_after_the_rest(hits: Vec<LookupHit>, query: &str) -> Vec<LookupHit> {
    let wanted = query.trim();
    let is_late_report = |h: &LookupHit| h.item.kind == Kind::Report && !model::gate::is_evaluation_report(&h.item);
    let (mut late, mut first): (Vec<LookupHit>, Vec<LookupHit>) = hits.into_iter().partition(is_late_report);
    first.append(&mut late);
    move_to_front(&mut first, Some(wanted), |h| h.id.as_str());
    first
}

/// Was an evaluation report asked for? Yes when the kinds name Report, when the caller said so,
/// when the query names the evaluation tag, or when it is an `eval-` id or the whole id of a hit.
pub fn evaluations_asked(kinds: &[Kind], include_evaluations: bool, query: &str, hits: &[LookupHit]) -> bool {
    let wanted = query.trim();
    kinds.contains(&Kind::Report)
        || include_evaluations
        || wanted.to_lowercase().contains(model::store::EVALUATION_REPORT_TAG)
        || wanted.to_lowercase().starts_with("eval-")
        || hits.iter().any(|h| h.id == wanted)
}

/// The one line that names how many evaluation reports an answer left out. `how_to_ask` is the
/// door's own way to ask for them.
pub fn left_out_note(count: usize, how_to_ask: &str) -> Option<String> {
    (count > 0).then(|| format!("({count} evaluation report(s) left out; pass {how_to_ask})"))
}

/// The last steps of every search answer, shared by both doors so they cannot drift apart: the
/// scope narrows, the kinds narrow, the evaluation reports go unless asked for, and the Reports
/// that remain rank behind the rules.
pub fn finish(hits: Vec<LookupHit>, ask: &Ask) -> Finished {
    let hits = match ask.scope {
        Some(scope) => only_scope(hits, scope),
        None => hits,
    };
    let unfiltered_count = hits.len();
    let hits = only_kinds(hits, ask.kinds);
    let (hits, evaluations_left_out) = if evaluations_asked(ask.kinds, ask.include_evaluations, ask.query, &hits) {
        (hits, 0)
    } else {
        without_evaluation_reports(hits)
    };
    Finished { hits: reports_after_the_rest(hits, ask.query), unfiltered_count, evaluations_left_out }
}

/// The four kinds a search may be narrowed to. `Kind::Lookup` is deliberately
/// not among them - see `parse_searchable_kind` for why asking for it is
/// refused outright rather than quietly answered empty.
pub const SEARCHABLE_KIND_NAMES: &[&str] = &["rule", "orientation", "report", "chunk"];

/// Parses a caller's own `kind` argument: case-insensitive, and tolerant of an
/// obvious plural (the bare name plus a trailing 's', e.g. "rules") - nothing
/// fancier, so a spelling nobody actually typed is never guessed at.
///
/// `model::item::Kind::from_str` already owns the canonical name-to-`Kind`
/// mapping (case-sensitive, no plural) - reused here rather than
/// reimplemented, so the two can never silently disagree on what a name means.
///
/// `Kind::Lookup` itself parses fine (it is a real `Kind`), but is refused here
/// with its own message rather than ever returned as a usable filter: `search`
/// filters `Kind::Lookup` out of every ranking on purpose, because a register
/// answers only an exact request for its own key - filtering BY it would
/// therefore never match anything, and a caller would read that silence as a
/// plain "no matches" rather than learn why.
///
/// LIVES HERE, NOT AT EITHER DOOR. The agent's `lookup` tool and
/// the CLI's own `search` both take this argument, and this crate is the only
/// thing both of them already depend on. A copy at each door is exactly how
/// the two drifted apart once before - the CLI ran letter-and-meaning while
/// the tool ran letter only - so the parse, the accepted names and the two
/// refusal texts are defined once, here.
pub fn parse_searchable_kind(raw: &str) -> Result<Kind, String> {
    let kinds = parse_searchable_kinds(raw)?;
    match kinds.as_slice() {
        [one] => Ok(*one),
        many => Err(format!(
            "'{raw}' names {} kinds and this caller can only use one - ask for them one at a time",
            many.len()
        )),
    }
}

/// The shorthand for every kind that can actually fire at a moment, so a
/// caller steering an action does not need to know which of the two a
/// particular fact happens to be - see `only_kinds` for the day that
/// distinction cost a real consumer two broken checks.
pub const FIREABLE_KIND_ALIAS: &str = "fires";

/// Parses a caller's own `kind` argument into one or more kinds: a
/// comma-separated list, case-insensitive, each entry tolerant of an obvious
/// plural (the bare name plus a trailing 's'), plus the alias `fires` for
/// every kind that can fire (Rule and Orientation). Duplicates collapse.
/// Nothing fancier, so a spelling nobody typed is never guessed at.
///
/// `model::item::Kind::from_str` already owns the canonical name-to-`Kind`
/// mapping (case-sensitive, no plural) - reused rather than reimplemented, so
/// the two can never silently disagree about what a name means.
///
/// `Kind::Lookup` parses fine as a `Kind` but is refused here with its own
/// message: `search` filters it out of every ranking on purpose, because a
/// register answers only an exact request for its own key, so filtering BY it
/// could never match anything and a caller would read that silence as a plain
/// "no matches" rather than learn why.
///
/// LIVES HERE, NOT AT EITHER DOOR. The agent's `lookup` tool and
/// the CLI's own `search` both take this argument, and this crate is the only
/// thing both already depend on. A copy at each door is how the two drifted
/// apart once before - the CLI ran letter-and-meaning while the tool ran
/// letter only - so the parse, the accepted names and the refusals live here.
pub fn parse_searchable_kinds(raw: &str) -> Result<Vec<Kind>, String> {
    let mut out: Vec<Kind> = Vec::new();
    let mut named_anything = false;
    for part in raw.split(',') {
        let lower = part.trim().to_lowercase();
        if lower.is_empty() {
            continue;
        }
        named_anything = true;
        if lower == FIREABLE_KIND_ALIAS || lower == "fireable" {
            for k in [Kind::Rule, Kind::Orientation] {
                if !out.contains(&k) {
                    out.push(k);
                }
            }
            continue;
        }
        let singular = lower.strip_suffix('s').unwrap_or(&lower);
        let parsed = Kind::from_str(&lower).or_else(|_| Kind::from_str(singular)).map_err(|_| {
            format!(
                "unknown 'kind' value '{}' - a search can filter by any of: {}, or '{}' for everything that can fire; separate several with a comma",
                part.trim(),
                SEARCHABLE_KIND_NAMES.join(", "),
                FIREABLE_KIND_ALIAS
            )
        })?;
        if parsed == Kind::Lookup {
            return Err("kind 'lookup' is never searchable: a Lookup register answers only an exact request for its own key, never a text search - ask for it with the 'key' argument instead of 'kind'.".to_string());
        }
        if !out.contains(&parsed) {
            out.push(parsed);
        }
    }
    if !named_anything {
        return Err(format!(
            "'kind' was given but names nothing - use any of: {}, or '{}' for everything that can fire",
            SEARCHABLE_KIND_NAMES.join(", "),
            FIREABLE_KIND_ALIAS
        ));
    }
    Ok(out)
}

/// The kinds, named the way a refusal or an empty answer should name them.
pub fn kind_names(kinds: &[Kind]) -> String {
    kinds.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ")
}

/// The one honest addition a normal search reply owes its caller when every
/// hit it is about to show came from the meaning leg and the literal leg (a
/// plain, case-insensitive substring match - see `search`'s own doc comment)
/// found nothing at all for this query: meaning search scores whole
/// documents by cosine similarity and tends to favour long ones, so a short
/// rule that actually answers the question may be missing from the store
/// entirely, or may simply not have been the closest match by that measure.
///
/// LIVES HERE, NOT AT EITHER DOOR, for the same reason `parse_searchable_kind`
/// does (see its own doc comment): the CLI's `search` and the agent's
/// `lookup` tool both need the identical wording, and a copy at each door is
/// exactly how the two drifted apart once before.
///
/// `None` when the literal leg found anything at all. A caller only calls
/// this once it already knows its own hits are non-empty (see `cmd_search`/
/// `lookup`'s own call sites) - "nothing was found at all" already has its
/// own, separate message and never needs this one.
pub fn meaning_only_note(literal_found_any: bool) -> Option<&'static str> {
    if literal_found_any {
        return None;
    }
    Some(
        "note: no wording in the store literally matched this query - the result(s) below came from \
         meaning search, which scores whole documents and tends to favour long ones, so a short rule \
         that actually answers this may be missing entirely. Two or three distinctive words usually \
         work better than a full sentence.",
    )
}

/// The clause a kind-filtered "no matches" answer owes its caller: how many
/// hits of OTHER kinds the very same ranking found, so an empty answer here
/// never reads as "the memory holds nothing" when it actually means
/// "nothing of the kind you asked for, but something else did clear the
/// ranking". Empty string when the unfiltered ranking itself found nothing -
/// the plain "no matches" already says that honestly and needs no addition.
///
/// LIVES HERE for the same reason `meaning_only_note` does just above: one
/// wording, shared by both doors.
pub fn other_kind_hint(unfiltered_count: usize) -> String {
    if unfiltered_count == 0 {
        String::new()
    } else {
        format!(" ({unfiltered_count} hit(s) of other kind(s) cleared the ranking)")
    }
}
