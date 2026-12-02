use super::*;

/// THE OWNER'S GO. A rule carrying this tag on a `requires` check
/// is satisfied only by the OWNER's own words: its required literal must stand
/// in his own message in this session - a real user turn of the transcript,
/// this turn or the one before - never in the call itself, a tool result, a
/// subagent's hand-back or quoted text (`serve::guard_verdict`). Field case
/// Two guards whose point is to stop an agent were satisfied by a
/// marker any agent could type, and the A4 naming rule had put the marker in
/// their served text. Such a marker is exempt from A4
/// (`gate::unnamed_literals`): the text says it needs the owner's explicit go.
pub const OWNER_APPROVAL_TAG: &str = "owner-approval";

/// The shape of an approval marker a `requires` check was satisfied by before
/// the owner's go existed: `go-` and a name, one plain token
/// (`migrate_owner_approval`).
pub const APPROVAL_MARKER_PREFIX: &str = "go-";

/// Whether `item` is a rule whose `requires` answer only the owner gives.
pub fn is_owner_approval(item: &Item) -> bool {
    matches!(item.check, Some(Check::Requires { .. })) && item.tags.iter().any(|t| t == OWNER_APPROVAL_TAG)
}

/// Whether `literal` has the shape of an approval marker: `go-` and at least
/// one more letter or digit, lowercase letters, digits and hyphens only.
pub fn is_approval_marker(literal: &str) -> bool {
    literal
        .strip_prefix(APPROVAL_MARKER_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
}

/// THE ONE-TIME MIGRATION TO THE OWNER'S GO: every live rule or
/// orientation whose `requires` check is answered only by approval markers
/// (`is_approval_marker`: "go-<name>") gets `OWNER_APPROVAL_TAG`, its trigger,
/// check and text untouched - from then on its marker counts only in the
/// owner's own message. Written by THOR (`installer`), one revise per rule.
/// Idempotent, and never twice: a rule that ever carried the tag (the owner
/// may have taken it off since, with a because) is left alone. Returns the ids
/// it marked; a rule its write is refused for is skipped.
pub fn migrate_owner_approval(store: &mut EventStore, session: &str) -> Vec<String> {
    let candidates = if store.heads_projection_current() { live_items_from_projection(store) } else { live_items_from_fold(store) };
    let Ok(candidates) = candidates else { return Vec::new() };
    let mut marked = Vec::new();
    for (id, item) in candidates {
        let Some(Check::Requires { required, .. }) = &item.check else { continue };
        if !item.kind.can_fire() || required.is_empty() || !required.iter().all(|r| is_approval_marker(r)) {
            continue;
        }
        if item.tags.iter().any(|t| t == OWNER_APPROVAL_TAG) {
            continue;
        }
        let ever = store.get_events_by_entity(&id).unwrap_or_default().iter().any(|e| {
            parse_body(&e.body).is_ok_and(|earlier| earlier.tags.iter().any(|t| t == OWNER_APPROVAL_TAG))
        });
        if ever {
            continue;
        }
        let mut updated = item.clone();
        updated.tags.push(OWNER_APPROVAL_TAG.to_string());
        if revise(store, session, session, SystemActor::new(INSTALLER_ACTOR), &item, &updated).is_ok() {
            marked.push(id);
        }
    }
    marked
}

/// The longest reason `archive` will carry. It becomes a tag, and a tag is
/// something search matches on: a paragraph in there would match everything.
pub const ARCHIVE_REASON_LIMIT: usize = 120;

/// Marks an anchor that points at something DELIBERATELY absent, so it must
/// never be read as decay.
///
/// Why: and it was found the hard way. A
/// sweep archived six rules anchored at `firmware/src/secrets.h` - a file
/// that is gitignored and is SUPPOSED not to exist in a checkout. The anchor
/// was never stale: it was there precisely so the rules fire the moment
/// anybody creates or touches that file. One of the six said so in its own
/// text, in capitals. Prose could not stop the sweep, because a sweep reads
/// paths and not sentences, and that rule was scoped to a project the sweep
/// was not even running in.
///
/// So the distinction has to be something a machine can see. An item carrying
/// this tag is skipped by the decay count and refused by `archive`.
pub const DELIBERATE_ANCHOR_TAG: &str = "deliberate-anchor";

/// A heavy rule that carries no check informs and never refuses. Sometimes
/// that is correct - "ask before pushing to main" has no text whose presence
/// means the mistake, because an authorised push looks exactly like an
/// unauthorised one. Sometimes it is an oversight nobody ever revisits.
///
/// Prose cannot tell those apart, and nothing else can either: a rule that
/// merely informs is indistinguishable, from the outside, from a rule someone
/// forgot to give teeth. on the real store: 2757 rules,
/// 331 carrying any check at all, and 17 able to refuse an introduction. Not
/// one thing in the system had ever asked the question.
///
/// So the distinction has to be something a machine can see. An item carrying
/// this tag has been through the question and the answer was no. Without it, a
/// heavy rule with no check is refused by `gate::declare` - not because it must
/// have teeth, but because it must have been ASKED.
pub const NO_LITERAL_TAG: &str = "no-literal";

/// The same answer, with the reason it was given: `no-literal:<why>`.
///
/// Why: found in a session review. The tag
/// above is an exit from the gate, and it was the only exit here that cost
/// nothing. `archive` demands a reason. `retract` demands a reason. Every Rule
/// demands a falsifier. But "there is nothing a guard could catch here" was a
/// bare word, taken on the writer's say-so, and after it nothing in the system
/// ever asked again. An exit that is cheaper to take than the work it excuses
/// is the exit that gets taken: the review found a rule about a command tagged
/// rather than checked, and the tag ended the conversation.
///
/// Nothing can verify the reason, and that is not the point. No machine can
/// tell an honest "nothing to catch" from a lazy one - if one could, this
/// would be a check and not a tag (see `NO_LITERAL_TAG` above). What a reason
/// buys is that the answer can be read back, counted, and disagreed with by
/// whoever comes next. A bare word cannot be argued with.
pub const NO_LITERAL_REASON_PREFIX: &str = "no-literal:";

/// Short enough to write, long enough that "no" is not a reason.
pub const NO_LITERAL_REASON_MIN: usize = 20;

/// What one tag says about the teeth question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeethAnswer<'a> {
    /// The bare `no-literal`, with no reason. Still honoured for an item that
    /// already carried it - see `gate::revise` - and never accepted as a new
    /// answer.
    Bare,
    /// `no-literal:<why>`, carrying its reason (already trimmed, possibly
    /// empty if the writer typed the prefix and stopped).
    Reasoned(&'a str),
}

/// Read one tag as an answer to the teeth question, or `None` if it is not
/// one. The single definition of what answering looks like, so the gate that
/// accepts an answer and the debt that stops asking after one can never
/// disagree about which tags count.
pub fn teeth_answer(tag: &str) -> Option<TeethAnswer<'_>> {
    if let Some(reason) = tag.strip_prefix(NO_LITERAL_REASON_PREFIX) {
        return Some(TeethAnswer::Reasoned(reason.trim()));
    }
    (tag == NO_LITERAL_TAG).then_some(TeethAnswer::Bare)
}

/// The command-anchored counterpart to `NO_LITERAL_TAG`. A heavy Rule or
/// Orientation with no check ordinarily answers the teeth question with
/// `NO_LITERAL_TAG`/`NO_LITERAL_REASON_PREFIX` above - but not once it is
/// also anchored to a Command: there, two concrete checks almost always
/// exist to try first (a forbidden fragment, or a requires check for
/// something forgotten), so the generic answer is no longer enough. See
/// `gate::shape_problems`, ground 11 (continued, command), for the full
/// reasoning and the refusal a writer actually sees.
pub const NO_CATCH_ON_COMMAND_TAG: &str = "no-catch-on-command";

/// The same answer, with its reason: `no-catch-on-command:<why>`. Held to
/// the exact same shape as `NO_LITERAL_REASON_PREFIX`'s own reason (see
/// `gate::no_literal_reason_problem`, reused rather than duplicated) - only
/// the prefix differs.
pub const NO_CATCH_ON_COMMAND_REASON_PREFIX: &str = "no-catch-on-command:";

/// Sometimes a fact belongs exactly where it is and the place is honestly full
/// of heavier things. The crowding debt has always SAID so - "leave it and say
/// why" is the third of the three ways out it offers - but saying why happened
/// in prose, and prose settles nothing. on this codebase:
/// the debt re-fired on the same item every turn, because folding and
/// re-anchoring were the only exits that actually closed it. The one honest
/// answer left was to delete a true fact to stop the nagging, which is the
/// wrong incentive to build into a memory.
///
/// So the third exit gets the same shape as the other two: something a machine
/// can see. An item carrying this tag has been through the question and the
/// answer was that the crowd is deserved. The debt skips it; nothing else
/// changes, and it stays as findable and as crowded as it was.
pub const CROWDED_ON_PURPOSE_TAG: &str = "crowded-on-purpose";

/// A rule about what gets SAID rather than written can never carry a check:
/// a check reaches file writes and commands, and an answer is neither. Its
/// enforcement lives in the response guard's own rulebook, a file this store
/// knows nothing about - so a tag naming the entry is the link between the
/// two, and it is a BETTER answer to the teeth question than "nothing to
/// catch here", because it says where the catching actually happens.
///
/// the same evening ground 11 started asking: the first
/// rule to deserve this answer was refused for not having one, which is the
/// gate being right about the question and wrong about the vocabulary.
pub const ANSWER_GUARD_TAG_PREFIX: &str = "answer-guard:";

/// THE BOX A FACT FALLS INTO, ONCE THE TOOL HAS ACTUALLY TRIED ITS TEETH -
/// never a question a writer answers, unlike every tag above this one.
///
/// `ANSWER_GUARD_TAG_PREFIX`/`NO_LITERAL_TAG`/`NO_CATCH_ON_COMMAND_TAG` all
/// exist because the write gate could only ask whether a writer had been
/// ASKED the teeth question - it could never verify the answer, so a lazy
/// "nothing to catch here" and an honest one look identical on the page.
/// This prefix is the different, compulsory half: whenever a fact is heavy
/// (irreversible/costly) or carries a check of a refusing kind (Forbidden,
/// Absent, AbsentAll, Requires), the tool itself synthesises payloads from
/// the fact's OWN binding and literals and runs them through the SAME guard
/// functions the real door runs (see `serve::prove`) - never something the
/// writer supplies. The outcome, never the writer's wording, decides which
/// of the four values below gets appended, and a write is never refused for
/// which one it gets: the knowledge always gets in, only the label is
/// compulsory.
///
/// TWO SIDES, NOT ONE: a claim now has to survive
/// BOTH a FORBIDDEN payload (the anchor carrying one of its own literals,
/// which the guard must refuse) AND a CLEAN one (the identical anchor with
/// none of them, which the guard must let through) - see `serve::prove`'s
/// own top-of-file doc comment for why one side alone could never tell a
/// working guard apart from a rule that refuses everything. `TEETH_PROVEN_
/// TAG` is the only one of the four below that means both sides held;
/// `TEETH_REFUSES_LEGITIMATE_TAG` and `TEETH_ANCHOR_COLLAPSED_TAG` are the
/// two ways a check that DOES reach can still fail to earn it.
///
/// RESERVED FROM A WRITER: `mcp::remember`/`mcp::revise` refuse outright a
/// tag starting with this prefix among the tags a CALLER supplies, before
/// either tool ever constructs the `Item` it hands to the write gate - the
/// gate itself never re-decides this, because by the time an item reaches
/// `gate::declare`/`gate::revise` it may already carry the tool's OWN
/// legitimate tag, appended after testing, and a second check there could
/// not tell that apart from a forged one. This is why the label cannot be
/// set, cleared or faked by wording: the one door that ever writes it is not
/// the one a writer's arguments pass through.
pub const TEETH_TAG_PREFIX: &str = "teeth:";

/// The check has bitten REALITY: the log holds a real call the real hook
/// refused under it, or a real call its rule fired on that it would now
/// refuse while still letting that rule's ordinary calls through - and where
/// a synthesised two-sided test can be built at all, it held too. Since
/// The synthesised test alone earns `TEETH_WIRED_TAG` instead: an
/// attempt built from the writer's own literal can never tell a real tooth
/// from an invented one.
pub const TEETH_PROVEN_TAG: &str = "teeth:proven-guard";

/// THE THIRD OUTCOME: the guard refused BOTH the forbidden
/// payload AND the clean, legitimate one - it cannot tell this fact's own
/// genuine violation apart from ordinary, authorised use of the very same
/// anchor. Never filed under `TEETH_PROVEN_TAG` (it is not one) and never
/// filed quietly under `TEETH_INFORMING_TAG` either: a rule that refuses
/// legitimate work is the most expensive failure this system has - see
/// `serve::prove`'s own top-of-file doc comment - and it earns its own
/// plain label so the daily health review can never mistake it for either
/// of the other two. The write still goes through; only the label says what
/// was found, exactly like every other value here.
pub const TEETH_REFUSES_LEGITIMATE_TAG: &str = "teeth:refuses-legitimate-use";

/// THE COLLAPSED CASE: the fact's own anchor already contains
/// one of the check's own literals (an anchor "git push --force" whose
/// own literal is "--force", for example, or an anchor that simply IS
/// the literal) - there is no
/// literal-free form of the anchor left to build a clean payload from at
/// all, so the two-sided test never even ran. Structurally as
/// indistinguishable from an over-blocking rule as `TEETH_REFUSES_
/// LEGITIMATE_TAG` is, it just gets there without running anything - never
/// dressed up as `TEETH_PROVEN_TAG`.
pub const TEETH_ANCHOR_COLLAPSED_TAG: &str = "teeth:anchor-collapsed";

/// Any of: the guard was tried and let the synthesised forbidden payload
/// straight through (a check that looks like a lock and is not one, never
/// even reaching the clean side - see `serve::prove::teeth_box`'s own doc
/// comment on why the clean side is only tried once the forbidden one
/// fires), or there is genuinely nothing that could ever refuse anything
/// here (no check at all, or `path_exists`, which blocks nothing on its own
/// - see `serve::absent_guard::location_anchor`'s own doc comment for what
///   actually turns IT into a block). NEVER used for a check that
///   simply could not be TRIED here - see `TEETH_NOT_TRIED_TAG` for that.
pub const TEETH_INFORMING_TAG: &str = "teeth:informing";

/// `TEETH_INFORMING_TAG` does not also
/// cover a check that reads a file - `contains`, or an anchored
/// `absent`/`absent_all` with no working-copy root to try it against - and
/// the write receipt read "informing only - nothing to try: this check
/// reads a file, so it can only be proven against a real working copy" for
/// it, with the Stop hook then demanding "its check cannot refuse anything
/// as it stands". Measured: four rules labelled exactly that way all refused
/// a real edit that removed their literal, and let one through that left it,
/// once actually tried through the real hook in a real working copy. The
/// label and the demand were both false, and both sent a session to repair a
/// guard that already worked.
///
/// So a check this module's own write-time proof genuinely could not TRY -
/// `contains`, `path_exists` is excluded (see `TEETH_INFORMING_TAG`, it
/// truly refuses nothing), or an `absent`/`absent_all`/`forbidden`/
/// `requires` check the proof could not reach here (no root resolved, a
/// missing anchor) - gets this tag instead: NOT TRIED, never `TEETH_
/// INFORMING_TAG`. The distinction `mcp::teeth_test` makes it on: a refusing
/// kind (`gate::is_refusing_check`) or `contains`, whose synthesised attempt
/// never ran at all (`serve::prove::TeethBox::Informing`'s own `tried: None`)
/// - a check that WAS tried and came back silent (`tried: Some(_)`) is a
///   real, working test that found nothing, and stays `TEETH_INFORMING_TAG`.
///
/// RESERVED FROM A WRITER exactly like every other `TEETH_TAG_PREFIX` tag -
/// see that constant's own doc comment; nothing new is needed to protect it,
/// the existing prefix check already covers it.
pub const TEETH_NOT_TRIED_TAG: &str = "teeth:not-tried";

/// WIRED, NOT PROVEN: both synthesised attempts held - the
/// forbidden one refused, the clean one let through - but the log holds no
/// real call the check ever met. That is reach, and reach is all a writer
/// can show at the moment of writing: the attempt is built from the writer's
/// own literal, so an invented literal nobody will ever type comes back
/// exactly as wired as a real one. Only `TEETH_PROVEN_TAG` means a real tooth
/// (see `serve::prove`'s "against reality" section for what counts).
pub const TEETH_WIRED_TAG: &str = "teeth:wired-not-proven";

/// THE NOTE TRACK: the rule's trial found no tooth that holds, so it stands
/// as a note - it still surfaces at its moment and in search, keeps its
/// severity, and claims no guard. A note carries no check; a check it dropped
/// or keeps pending lives only in its trial record (`TrialFields`). Written
/// only by THOR's own trial, never by a writer, like every
/// `TEETH_TAG_PREFIX` tag. Nothing writes it yet: the writes start carrying
/// trial records in one later step, all at once.
pub const TEETH_NOTE_TAG: &str = "teeth:note";

/// The id of the first-session note `ops::install::working_contract` seeds
/// (`walk-through-the-answer-guard-once`), and the id an agent files the
/// owner's own setup answers under once he has actually been asked - see
/// `OWNER_SETUP_ANSWERS_ID` below. Both constants live here rather than
/// beside the seed text in `ops`, because `retract` (below) and
/// `gate::retract` are the places that have to compare an entity id against
/// them, and `ops` depends on `model`, never the other way round.
pub const SETUP_NOTE_ID: &str = "walk-through-the-answer-guard-once";

/// See `SETUP_NOTE_ID` above. A Report is the natural kind for it - a
/// record of what was decided, never served at a gate - but nothing here
/// requires that: `gate::retract`'s own ground only asks whether ONE LIVE
/// ITEM answers to this id, any kind, so a store that filed it differently
/// is still read correctly.
///
/// This exact id also carries its own exemption from `gate::declare`'s
/// ground 21 (archive material needs a scope) and from the MCP collection
/// gate (`mcp::refuse_a_new_collection`): it may be declared with no
/// project at all. Neither guard's own doc comment repeats this constant's
/// purpose, only why the exemption exists - a brand-new store, the one this
/// id is first written to, has declared no project yet and so holds no
/// scope this could possibly be filed under.
pub const OWNER_SETUP_ANSWERS_ID: &str = "owner-setup-answers";

/// The id prefix and the tag prefix of the Report that records what became of
/// a THOR bug candidate (`serve::thor_bugs`): id `thor-bug-<fingerprint>`, tag
/// `thor-bug:<fingerprint>`.
pub const THOR_BUG_ID_PREFIX: &str = "thor-bug-";
pub const THOR_BUG_TAG_PREFIX: &str = "thor-bug:";

/// Whether `item` is the outcome Report of a THOR bug candidate: a Report whose
/// id is `thor-bug-<fingerprint>` and which carries the tag
/// `thor-bug:<fingerprint>` for that same fingerprint. Such a Report is about
/// THOR itself and belongs to no project, so ground 21 (archive material needs
/// a scope) does not ask for one - the same concession `OWNER_SETUP_ANSWERS_ID`
/// has, and as narrow: the id and the tag must name one fingerprint.
pub fn is_thor_bug_outcome(item: &Item) -> bool {
    item.kind == Kind::Report
        && item
            .id
            .strip_prefix(THOR_BUG_ID_PREFIX)
            .is_some_and(|fp| !fp.is_empty() && item.tags.iter().any(|t| t.strip_prefix(THOR_BUG_TAG_PREFIX) == Some(fp)))
}

// ------------------------------------------------------- evaluation obligation
//
// What this section settles: filing an evaluation report does not
// discharge the Stop hook's evaluation debt (`serve::usefulness::
// eval_debt_owed`, then `newest_evaluation_report`) by merely EXISTING: a live
// `Report` scoped to the project and carrying `EVALUATION_REPORT_TAG`.
// Nobody read it, and nothing checked the log for the work the evaluation
// routine actually demands, so a session could discharge the
// whole obligation with prose. `check_evaluation_report_filing` below is the
// machine-checked replacement, called from `declare` - every condition is
// computed from the EVENT LOG, never from what the report's own text claims,
// and the report's prose stays completely unchecked; it no longer discharges
// anything by existing.
//
// Two conditions, both per-project: the evaluation's frozen judgement list
// is settled, and every rule THOR's machine pass handed to the agent at the
// start - the frozen batch (at most `EVALUATION_TEETH_BATCH`) and the frozen
// A4 list (at most `EVALUATION_A4_LIST`) - is settled (`settlement`, read for
// that evaluation). The rules beyond those lists, and the ones the pass did
// not reach, are not this filing's: doctor names them, and the next
// evaluation starts with them. OPEN POINTS HOLD NO FILING: THOR
// writes and closes its own, and a legacy one an agent filed settles nothing
// and holds nothing - doctor lists it for the owner.
//
// WHAT "PER-PROJECT" MEANS FOR THE FIRST TWO. An item applies to a project
// when it names that project or names none at all (global) - the same
// `applies_to` rule judgement debt has always used. A firing is counted
// wherever it happened: an `ItemServed` event records when an item fired and
// on what trigger, never in which project, so "fired in this project" is not
// a question the log can answer, and a gate that claims to compute everything
// from the log must not pretend it can. A global heavy rule that fired in
// another checkout therefore also holds this project's report until it
// carries a box - one revise, or one backfill run, settles it everywhere.

/// The tag `EVALUATION_REPORT_TAG`-carrying `Report`s already used
/// (`serve::usefulness::evaluation_report_ids` matches the identical string
/// literal) - given a name here too so this file's own gate check and that
/// one can never drift apart in spelling. Not re-exported from there: `model`
/// cannot depend on `serve` (the dependency runs the other way), so this is
/// the same "reimplemented, not imported" concession `live_items_from_
/// projection`'s own doc comment already makes.
pub const EVALUATION_REPORT_TAG: &str = "evaluation-report";

/// How many SESSIONS a live item must have fired in since its own last verdict
/// before it counts as judgement debt - mirrors
/// `serve::usefulness::JUDGEMENT_DEBT_AFTER` exactly (kept equal by hand:
/// `model` cannot import it, for the same reason every other constant in this
/// section is reimplemented rather than shared).
pub const JUDGEMENT_DEBT_AFTER: usize = 10;

/// The fewest notes one evaluation's judgement list holds when anything is owed
/// at all, and the size it had (`judgement_list_cap`).
/// with a threshold of 40 sessions all 36 evaluation
/// reports showed "0 item(s) on the frozen list" while
/// `status` showed 628 notes served again and again and never marked useful -
/// nobody ever said whether a note helped. A lower threshold alone would swing
/// to the opposite wall (hundreds of verdicts in one evaluation, the bulk
/// dodging the batch cap exists to stop), so the list is capped; the rest stay
/// owed store-wide and the next evaluation asks for the next ones. Mirrors
/// `serve::usefulness::EVALUATION_JUDGEMENT_LIST_MIN` (kept equal by a test).
pub const EVALUATION_JUDGEMENT_LIST_MIN: usize = 5;

/// The most notes one evaluation's judgement list ever holds, whatever the
/// backlog (`judgement_list_cap`): above this a list turns into rubber-stamping.
pub const EVALUATION_JUDGEMENT_LIST_MAX: usize = 15;

/// A backlog is spread over about this many evaluations: the list holds a
/// quarter of what is owed (`judgement_list_cap`).
pub const EVALUATION_JUDGEMENT_BACKLOG_EVALUATIONS: usize = 4;

/// How many notes the list of an evaluation holds when `owed` notes could be on
/// it (`evaluation_judgement_list`, `evaluation_judgement_candidates`): a
/// quarter of them, so that a backlog clears in about four evaluations - but
/// never fewer than `EVALUATION_JUDGEMENT_LIST_MIN` (a small backlog is still
/// asked at once) and never more than `EVALUATION_JUDGEMENT_LIST_MAX`.
///
/// MEASURED on a copy of the owner's memory: 173 evaluations had
/// started; the 58 that really listed notes (since the threshold fell to 10
/// sessions) listed 583 in all and the evaluating session gave an attested
/// verdict on 519 of them (89 percent), so a list of that size is judged, not
/// skipped. The notes an evaluation could list, by today's definition applied at
/// each start, had a median of 22 (largest 65), so the list of 5 left most of the
/// backlog for later evaluations; a quarter of it would have been 6 at the
/// median and 15 at the most.
pub fn judgement_list_cap(owed: usize) -> usize {
    owed.div_ceil(EVALUATION_JUDGEMENT_BACKLOG_EVALUATIONS).clamp(EVALUATION_JUDGEMENT_LIST_MIN, EVALUATION_JUDGEMENT_LIST_MAX)
}

/// The most crowded places one evaluation's start note lists
/// (`outranked_places`), most occupants first.
pub const EVALUATION_OUTRANKED_LIST: usize = 3;

/// The actor a real delivery is stamped with - mirrors `serve::usefulness::
/// ASSISTANT_DELIVERY_ACTOR` exactly, same reason.
pub const ASSISTANT_DELIVERY_ACTOR: &str = "hook";

// ------------------------------------------- field evidence, recorded once (X3)
//
// Whether a refusal of the real hook was a REAL refusal of a real tool call -
// its session's own transcript holds that call and the error the block left -
// is decided once, by `serve::attest`, and recorded here as one
// `gate_stood_aside` event by actor `attester` per refusal (entity = the rule,
// body `{refusal_seq, field, why}`). Transcripts are deleted after about 30
// days (N8), so readers use only the recorded verdict: a refusal with no
// recorded verdict is never proof, however real it was.

/// The actor a refusal's verification is recorded under.
pub const ATTESTER_ACTOR: &str = "attester";

/// The actor THOR's own trial stamps a refused write with (`GateRefused`,
/// body `{id, code, forcing, text_sha}`) - telemetry, never field evidence.
pub const TEETH_WRITE_ACTOR: &str = "teeth-write";
