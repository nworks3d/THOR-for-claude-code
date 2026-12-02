use super::*;

/// Whether a `fact_created` (item-declaring) or `fact_revised`
/// (item-revising) event is present among `kinds` - the whole satisfaction
/// mechanism (SPEC-ENFORCEMENT.md 2.1/2.2): the caller passes the kinds of
/// every event with `seq > seq_at_flag` (`EventStore::events_since`), and if
/// either kind is anywhere in there, the debt is paid, no matter what else
/// happened in between - including what the judge, asked anyway or not,
/// might say.
pub fn debt_paid(kinds: &[EventKind]) -> bool {
    kinds.iter().any(|k| matches!(k, EventKind::FactCreated | EventKind::FactRevised))
}

/// C2's verdict (SPEC-ENFORCEMENT.md 2.2).
#[derive(Debug, Clone, PartialEq)]
pub enum StopVerdict {
    Allow,
    Block(String),
}

/// C2's decision, pure: given this session's marker, whether the debt has
/// been paid (computed by the caller from the live store - see `debt_paid` -
/// never assumed here), and the classification the caller already obtained
/// for `marker.prompt` (the judge's verdict turned into a `FlagDecision` via
/// `from_judge_verdict`, or the fallback's own `fallback_decision` when the
/// judge had nothing to say), decide the verdict and the marker's next
/// state.
///
/// `debt_paid` wins unconditionally, even over a judge `Block` - THE DEFECT
/// THIS PREVENTS: an already-recorded decision must never block turn end
/// just because a judge call (paid for anyway, or run before the caller
/// bothered to check) said BLOCK. The store-sequence check governs; the
/// judge does not override it.
///
/// `classification: None` means nothing fired (an ALLOW verdict, or no
/// judge and nothing in the fallback rulebook either) - always `Allow`,
/// clearing the marker. A `Warn`-tier classification also always clears the
/// marker without blocking - the fallback can never reach `Block` by
/// construction (`fallback_decision`), and a `Warn` from the judge is a
/// genuine "possibly, but not confident enough" that this guard has never
/// blocked on either.
///
/// `None` for the next marker state means "clear it" (the caller removes
/// this session's key entirely); `Some` means "keep it", now carrying the
/// decided tier/quote/rule_id and `blocked_once` set. The caller is
/// responsible for persisting whichever state comes back - this function
/// does no I/O.
pub fn decide_stop(
    marker: &Marker,
    debt_paid: bool,
    classification: Option<&FlagDecision>,
) -> (StopVerdict, Option<Marker>) {
    if debt_paid {
        return (StopVerdict::Allow, None);
    }
    let Some(decision) = classification else {
        return (StopVerdict::Allow, None);
    };
    if decision.tier != Tier::Block {
        // Warn tier never blocks turn end (SPEC 1.1) - and the fallback can
        // never produce Block in the first place, so this is the ONLY way a
        // non-judge classification ever reaches here.
        return (StopVerdict::Allow, None);
    }
    if marker.blocked_once {
        // Already spent this flag's one block (SPEC 2.2 point 5, "one block
        // per flag, ever" - kept as a defensive check even though, under
        // this design, `decide_stop` runs at most once per turn; see this
        // module's own doc comment on why cross-turn survival changed).
        return (StopVerdict::Allow, None);
    }
    let next = Marker {
        tier: Some(Tier::Block),
        quote: decision.quote.clone(),
        rule_id: decision.rule_id.clone(),
        house_style: decision.house_style,
        blocked_once: true,
        ..marker.clone()
    };
    let reason = block_reason(&next);
    (StopVerdict::Block(reason), Some(next))
}

/// C2's block reason (SPEC-ENFORCEMENT.md 2.2 point 4, plus 2.4's house-style
/// addition, plus a rule/source-id addition - SPEC-ENFORCEMENT.md 1.1's
/// invariant that every block must be able to print WHICH rule fired). The
/// literal sentence from the spec is kept byte-for-byte; only appended to.
/// For a judge-decided block, `marker.quote` IS the judge's own citation and
/// `marker.rule_id` is `JUDGE_RULE_ID` - so this reason always carries the
/// judge's citation when the judge is the one who decided it.
pub fn block_reason(marker: &Marker) -> String {
    let mut reason = format!(
        "[THOR] You were told a durable decision (\"{}\") and did not record it in THOR. Record it now with remember or revise.",
        marker.quote
    );
    if marker.house_style {
        reason.push_str(
            " Store the pointer (which source file is authoritative) plus the rule, never a copied value.",
        );
    }
    if !marker.rule_id.is_empty() {
        reason.push_str(&format!(" (matched capture rule: {})", marker.rule_id));
    }
    reason
}

/// The self-adjudicate block message (`CaptureMode::SelfAdjudicate`) - THE
/// INSTRUMENT this mode runs on, so its text lives in exactly ONE place, as
/// this constant, never duplicated or paraphrased at a call site. `{QUOTE}`
/// is substituted with the matched phrase by `self_adjudicate_block_reason`,
/// the only function that renders it.
///
/// Every clause is a deliberate, individually-justified choice, each one
/// tied to a measured failure it exists to prevent (OPTION4-SELF-JUDGING.md:
/// 95% correct self-judgment, 3.8% pollution on the narrow trigger;
/// WIDE-TRIGGER-POLLUTION.md: pollution rises to 16.1% at the wide trigger's
/// higher fire rate, more than 4x - which is WHY this guard keeps the narrow
/// rulebook as its default, see `NARROW_TRIGGER_DEFAULT`). A future editor
/// must not delete a line below without re-reading which number it carries:
///
/// 1. "The owner may have just stated a NEW durable decision this turn" -
///    states the possibility plainly, in the THIRD person (the OWNER, never
///    "you"): a claim about what was SAID, not an accusation about what the
///    assistant did or failed to do. "NEW" and "this turn" scope the
///    question to the current turn's own words, never the whole session.
/// 2. The exact matched phrase is quoted verbatim, so the assistant judges
///    the SAME text the trigger fired on, never a paraphrase.
/// 3. "That only counts if it is genuinely new - not the owner quoting,
///    citing, or restating a rule that already exists" - directly targets
///    the QUOTED-RULE failure class, the single sharpest, most consistent
///    pollution source measured at BOTH trigger widths (50% on n=2 in
///    OPTION4-SELF-JUDGING.md's arm-4b, 28.6% on n=7 in
///    WIDE-TRIGGER-POLLUTION.md): the assistant mistaking the owner citing an
///    EXTERNAL rule ("the style guide says...", "the linked ticket quotes the
///    team lead...") for the owner stating a NEW one. Without this line,
///    both measured pollution cases from that class (`B014`, `B018`,
///    WIDE-TRIGGER-POLLUTION.md) would very plausibly recur.
/// 4. "If it is new, record it now with remember or revise before
///    finishing" - the one instruction this whole guard exists to produce,
///    phrased as an ordinary next step, not a demand.
/// 5. "If not, one line saying so is enough, then finish as normal" - given
///    EQUAL weight to the recording instruction, never a grudging
///    afterthought: the trigger is deliberately wide (most firings are
///    false), so a one-line dismissal must read as the CORRECT, expected
///    outcome most of the time, not a burden to justify.
/// 6. "this is one narrow question about that phrase, not a cue to run any
///    other capture rule you know" - targets a SECOND, distinct failure
///    mechanism WIDE-TRIGGER-POLLUTION.md surfaced (its `B057`/`B058`, both
///    non-normative-trigger): the assistant correctly judged "not a durable
///    decision" and then recorded a fact ANYWAY, reasoning from its OWN
///    unrelated standing capture instructions rather than the narrow
///    question this note actually asked. This line exists specifically to
///    stop this hook from being read as a general invitation to run any
///    other capture habit - it is one question about one phrase, nothing
///    else is in scope here.
/// 7. Nothing here says "you forgot", "you were told and did not record", or
///    any other phrasing that implies a mistake already happened. The
///    measured risk of an accusatory tone is DEFENSIVE OVER-RECORDING, which
///    pollutes the store with facts the owner never actually stated - a
///    message that reads as blame would be worse than one that said nothing
///    at all.
pub const SELF_ADJUDICATE_MESSAGE: &str = "[THOR] The owner may have just stated a NEW durable decision this turn: \"{QUOTE}\". That only counts if it is genuinely new - not the owner quoting, citing, or restating a rule that already exists. If it is new, record it now with remember or revise before finishing. If not, one line saying so is enough, then finish as normal - this is one narrow question about that phrase, not a cue to run any other capture rule you know.";

/// Render `SELF_ADJUDICATE_MESSAGE` with the matched phrase substituted in -
/// the only place `{QUOTE}` is ever replaced. See the constant's own doc
/// comment for why every other word in this message is fixed.
pub fn self_adjudicate_block_reason(quote: &str) -> String {
    SELF_ADJUDICATE_MESSAGE.replacen("{QUOTE}", quote, 1)
}

/// C2's decision under `CaptureMode::SelfAdjudicate` (OPTION4-IMPLEMENTATION.md):
/// no judge, no fallback ladder - the ONLY signal is C1's own cheap rulebook
/// match (`marker.provisional_tier`/`provisional_quote`), counted at ANY tier
/// (Block or Warn alike: OPTION4-SELF-JUDGING.md's own "any-tier recall"
/// framing - the rulebook's job here is only to trigger a look, never to
/// grade confidence, since the assistant itself does the actual judging once
/// asked). `debt_paid` wins unconditionally, exactly like `decide_stop` - an
/// already-recorded decision is never re-litigated. `blocked_once` is the
/// same "one block per flag, ever" mechanism `decide_stop` already uses - a
/// self-adjudicate block that already fired must never fire again for the
/// same flag. Never touches `tier`/`quote`/`rule_id` on the returned marker:
/// those AUTHORITATIVE, judge-only fields stay exactly as they were (`None`
/// in practice, since no judge ever runs in this mode) - `sink_verdict` (C3)
/// is therefore unaffected by self mode, and continues to only ever WARN from
/// `provisional_tier`, never block, exactly as it does today.
pub fn decide_self_adjudicate(marker: &Marker, debt_paid: bool) -> (StopVerdict, Option<Marker>) {
    if debt_paid {
        return (StopVerdict::Allow, None);
    }
    if marker.provisional_tier.is_none() {
        return (StopVerdict::Allow, None);
    }
    if marker.blocked_once {
        return (StopVerdict::Allow, None);
    }
    let reason = self_adjudicate_block_reason(&marker.provisional_quote);
    let next = Marker { blocked_once: true, ..marker.clone() };
    (StopVerdict::Block(reason), Some(next))
}

/// C3's block reason (SPEC-ENFORCEMENT.md 2.3, plus the trigger-quote and
/// rule-id additions).
pub fn sink_block_reason(marker: &Marker) -> String {
    let mut reason = format!(
        "[THOR] this is a durable decision (\"{}\"); record it in THOR first - the .md is a mirror, never the source.",
        marker.quote
    );
    if !marker.rule_id.is_empty() {
        reason.push_str(&format!(" (matched capture rule: {})", marker.rule_id));
    }
    reason
}

/// Is `file_path` a known mirror sink (SPEC-ENFORCEMENT.md 2.3): the
/// basename is `CLAUDE.md`, `BRAND.md`, or `AGENTS.md` (case-insensitive -
/// Windows paths carry no case distinction in practice, and a stricter exact-
/// case match would just as easily miss the very file this guard exists to
/// catch), or any path component is exactly `decisions`.
pub fn is_mirror_sink(file_path: &str) -> bool {
    let path = Path::new(file_path);
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if ["CLAUDE.md", "BRAND.md", "AGENTS.md"].iter().any(|known| name.eq_ignore_ascii_case(known)) {
            return true;
        }
    }
    path.components().any(|c| c.as_os_str().to_str().is_some_and(|s| s.eq_ignore_ascii_case("decisions")))
}

/// C3's verdict (SPEC-ENFORCEMENT.md 2.3, to fire within
/// the same turn - see `capture`'s own doc comment and `JUDGE-TRANSPORT.md`'s
/// "C3 restored" section).
#[derive(Debug, Clone, PartialEq)]
pub enum SinkVerdict {
    Allow,
    Warn(String),
    Block(String),
}

/// C3's warning text for a merely PROVISIONAL (C1's own rulebook match, not
/// yet judge-confirmed) owed capture - never a real block, see
/// `sink_verdict`.
pub(crate) fn provisional_sink_warning(marker: &Marker) -> String {
    let mut reason = format!(
        "[THOR] possible durable decision (\"{}\") flagged by the fast rulebook, not yet confirmed by the judge; consider recording it in THOR before this edit.",
        marker.provisional_quote
    );
    if !marker.provisional_rule_id.is_empty() {
        reason.push_str(&format!(" (matched capture rule: {})", marker.provisional_rule_id));
    }
    reason
}

/// C3's decision (SPEC-ENFORCEMENT.md 2.3), pure: outside the intersection of
/// "the debt is unpaid" (`debt_paid` is false, computed by the caller exactly
/// like C2's) and "`file_path` names a known mirror sink", always `Allow` -
/// deliberately narrow, so an ordinary edit to CLAUDE.md is never touched
/// just because it IS CLAUDE.md. Inside that intersection, TWO independent
/// signals decide the rest:
///
/// - `marker.tier == Some(Tier::Block)` AND `marker.rule_id == JUDGE_RULE_ID`
///   (an ACTUAL judge verdict, decided at this session's most recent Stop) ->
///   `Block`. By construction this is the only way `tier` can ever be
///   `Some(Block)` at all (the Stop-time fallback can only ever produce
///   `Warn` - `fallback_decision`), so checking `rule_id` here is a second
///   line of defense, not the only one.
/// - Otherwise, `marker.provisional_tier == Some(Tier::Block)` (C1's own
///   cheap, immediate rulebook match - possibly all that exists yet, if
///   Stop has not run this turn) -> `Warn`, never `Block`: the rulebook's
///   measured 11.4% false-block rate (`FRESH-HOLDOUT-RESULTS.md`) must never
///   reach a real block through this path.
/// - Neither signal present -> `Allow`.
pub fn sink_verdict(marker: Option<&Marker>, debt_paid: bool, file_path: Option<&str>) -> SinkVerdict {
    let Some(marker) = marker else { return SinkVerdict::Allow };
    if debt_paid {
        return SinkVerdict::Allow;
    }
    let Some(file_path) = file_path else { return SinkVerdict::Allow };
    if !is_mirror_sink(file_path) {
        return SinkVerdict::Allow;
    }
    if marker.tier == Some(Tier::Block) && marker.rule_id == JUDGE_RULE_ID {
        return SinkVerdict::Block(sink_block_reason(marker));
    }
    if marker.provisional_tier == Some(Tier::Block) {
        return SinkVerdict::Warn(provisional_sink_warning(marker));
    }
    SinkVerdict::Allow
}
