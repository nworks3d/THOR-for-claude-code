use super::*;

/// The one line that asks a git project, at its first commit moment of a session, whether to keep a
/// changelog and version numbers: only while no answer is on record, and never at a folder that is
/// not a code project (`serve::changelog_flow`).
pub(crate) fn changelog_flow_line(db_path: &Path, session_id: &str, project: Option<&str>, cwd: Option<&Path>, no_record: bool) -> Option<String> {
    let project = project?;
    project::git_root(cwd?)?;
    if serve::changelog_flow::answer(db_path, project).is_some() {
        return None;
    }
    if !serve::changelog_flow::ask_once_this_session(db_path, session_id, project, !no_record) {
        return None;
    }
    Some(serve::changelog_flow::commit_line(project, &serve::changelog_flow::install_command(), db_path))
}

/// THE FOURTH DEBT: setup, held while `install`'s own seeded note
/// (`model::store::SETUP_NOTE_ID`, `ops::install::working_contract`'s
/// `walk-through-the-answer-guard-once`) is still live.
///
/// Why: That note asks, in its own words, for a first
/// session to raise AGENTS.md's setup questions before other work and then
/// retract it - and until now that request WAS the entire enforcement:
/// prose in a Rule's body, read or skipped exactly like any other sentence a
/// busy session is handed. This project has measured that shape fail
/// before: the crowding advisory just below sat unread for months as a note
/// beside a write, until it grew into the debt that holds the turn instead
/// of a sentence that hopes. This is the identical fix for the identical
/// failure - see `model::gate::retract`'s own doc comment for the
/// retract-time half of it, which refuses letting the note go without
/// answers on record.
///
/// Two conditions clear it, both named in the message below, and they
/// reduce to checking one thing: `model::gate::retract`'s own ground
/// refuses retracting the note without a live `model::store::
/// OWNER_SETUP_ANSWERS_ID` item first, so the note cannot go retracted
/// while unanswered - the note being LIVE is sufficient on its own to know
/// both halves are still owed, and the note being GONE is sufficient to
/// know both are settled.
///
/// FIRST among the debts, ahead of Lane C and the three below it: none of
/// them mean anything to an owner who has not even been told what this
/// memory is yet, and this is the one turn-holding message a brand new
/// install can be certain has nothing else competing with it that turn.
///
/// NEVER for a subagent - inherited for free from the
/// `payload_is_from_a_subagent` check in `hook_once` that already stands
/// between this function and its only call site, the same way the
/// stale-rule guard's own exemption is (see `stale_guard_stop_check`'s doc
/// comment): a subagent's Stop has no owner in the room to walk through
/// anything.
///
/// Fails open like every other guard here: no store, no note, any read
/// error at all reads as nothing to say, never a stuck session.
pub(crate) fn setup_debt(store: &EventStore) -> Option<String> {
    model::store::show(store, model::store::SETUP_NOTE_ID).ok()?;
    Some(format!(
        "[THOR] This memory was just installed and its owner has not been walked through setup \
         yet. Do this before anything else, in this same turn, so nothing waits for him: (1) read \
         the item 'first-session-questions' with the get tool (the whole text in one call; a lookup cuts it) (what to say first, and a full \
         numbered list that you show him ONLY if he asks what is switched on, with under it the \
         detail per item for you - what it is, why it exists, \
         what was chosen and how to say no - to use only when he asks about a number or refuses \
         it); (2) store what applies - the \
         defaults: short plain replies, in his own language, the work lane only (nothing personal \
         goes into it), all the starting notes kept, each project named after its folder - as \
         '{answers}' (a Report with no scope is enough - this id needs none, so do not ask him to \
         name a collection for it); (3) retract '{note}'; (4) say the short welcome from that item \
         in his own language (never the numbered list, and never mention the plan, git, hooks, \
         helper agents or the weekly check), speak the language he writes \
         in, and ask only the one question in it (a plain yes accepts its proposals: safety copy, language, folder, and in a git project a changelog). If he asks what is switched on, show the \
         list and say that every default on it is already on, except backup, which stays \
         off until he chooses, and that he can answer by number (for \
         example \"1 yes, 3 no, the rest as you like\"). Whatever he does not mention keeps its \
         default, and you apply the defaults without waiting for an answer. When he does answer, \
         apply each number, say ONCE and plainly why an item exists if his answer works against \
         him, then respect his word, and revise the answers Report (never store a second copy). \
         That lookup item is the whole First session with a new owner: it also holds the exact calls and the real paths, so you need nothing else. \"He does not \
         want any of this\" is itself a valid answer - write that down and this still clears. Two \
         things settle it: the answers on record, and the note retracted.",
        answers = model::store::OWNER_SETUP_ANSWERS_ID,
        note = model::store::SETUP_NOTE_ID
    ))
}

/// `text` with its first letter in capitals, for a clause that starts a sentence.
pub(crate) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What `order_debt` says: a hold for the owner of the step, or one plain line
/// (never a hold) for any other conversation, which names the owner only to
/// key the once-per-conversation memory of having said it.
pub(crate) enum OrderStop {
    Hold(String),
    Say { owner: String },
}

/// THE LAST SETUP STEP: while the pinned note `order-earlier-work-once` is live
/// and the first-session setup note is already retracted, the end of a turn is
/// held until the person was offered to put their earlier work in order and it
/// was carried out or they refused it themselves.
///
/// What settles it is judged here from evidence THOR checks itself, never from
/// the assistant's word: the log's own evidence (`serve inventory` found nothing
/// to order; `install --tidy` ran) and this session's transcript (a proposal
/// carrying the marker, a real message of the person after it, their quoted
/// words) - see `serve::order_earlier`. A settled step is written down and the
/// note retracted by THOR itself. A proposal shown with no answer yet is the
/// turn ending on the question, which is what it should do: no hold then.
///
/// Fails open like every other debt: no note, no store, no readable transcript
/// all read as nothing to say. A store that never got the note (an existing
/// install, a copy) never holds.
pub(crate) fn order_debt(db_path: &Path, payload: &Value, session_id: &str, no_record: bool) -> Option<OrderStop> {
    let mut store = serve::store_dir::open_existing(db_path).ok()?;
    model::store::show(&store, model::store::ORDER_NOTE_ID).ok()?;
    if model::store::show(&store, model::store::SETUP_NOTE_ID).is_ok() {
        return None;
    }
    let settle = |store: &mut EventStore, how: &str| {
        if !no_record {
            let _ = model::store::settle_order_note(store, how);
        }
    };
    let evidence = model::store::order_evidence(&store);
    if evidence.iter().any(|e| e.kind == "settled" || model::store::nothing_evidence_counts(e)) {
        settle(&mut store, "nothing to order, or settled earlier");
        return None;
    }
    let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from);
    let root = serve::claude_dirs::projects_dir();
    let transcript = serve::attest::main_transcript_of(named.as_deref(), root.as_deref(), session_id)?;
    let mut cursors = serve::transcript_cursor::Cursors::load(&store);
    let timeline = serve::order_earlier::timeline(&mut cursors, &transcript)?;
    if !no_record {
        cursors.save();
    }
    // Only what THOR's own record of the owner's prompts confirms is his word (`serve::prompt_record`).
    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
    let timeline = serve::order_earlier::confirm_with_record(db_path, own_session, timeline);
    // The welcome comes first: the turn that says it ends on its question, and
    // only when the person has typed a second message (their answer to it) is
    // there anything to order. A proposal already shown counts at once.
    let people = timeline.iter().filter(|e| matches!(e, serve::order_earlier::Entry::Person { .. })).count();
    let proposed = timeline.iter().any(|e| matches!(e, serve::order_earlier::Entry::Proposal { .. }));
    if people < 2 && !proposed {
        return None;
    }
    // THE JUDGEMENT RUNS IN EVERY CONVERSATION: a step settled in any of them is
    // settled for all (the record is written and the note retracted by THOR).
    // ONE OWNER: only the conversation that owns the step is held while it is
    // owed; any other gets one plain line and is never held. The step follows
    // the proposal: the conversation whose own record shows it takes the step
    // from one that has not shown it; before any proposal the owner is the first
    // conversation held; an owner quiet for 30 minutes is taken over.
    let answer = model::store::show(&store, model::store::ORDER_ANSWER_ID).ok().map(|i| i.text);
    let rank = serve::order_earlier::rank_of(&timeline);
    let now = time::now_unix();
    match serve::order_earlier::judge(&timeline, &evidence, answer.as_deref()) {
        serve::order_earlier::Verdict::Settled(how) => {
            settle(&mut store, &how);
            None
        }
        serve::order_earlier::Verdict::Waiting => {
            // The turn ends on the question, which is right; the step is now this conversation's.
            let _ = serve::order_earlier::claim_or_defer(&store, db_path, session_id, now, !no_record, rank);
            None
        }
        serve::order_earlier::Verdict::Owed(what) => {
            let what = capitalised(&what);
            match serve::order_earlier::claim_or_defer(&store, db_path, session_id, now, !no_record, rank) {
                serve::order_earlier::Owns::Other { session, .. } => Some(OrderStop::Say { owner: session }),
                serve::order_earlier::Owns::Me => Some(OrderStop::Hold(format!(
                    "[THOR] order-earlier-work: one last setup step is still owed. The first-session text (get tool, \
                     'first-session-questions', under THE TIDY STEP) says that right after the welcome the person is offered to \
                     put their earlier work with Claude in order. {what}. Only what THOR checks itself settles this: \
                     `serve inventory` finding nothing to order; `install --tidy` run after the person answered the proposal; or, \
                     for what they refused, the Report '{answers}' that quotes their own words (any message they typed after the \
                     proposal) exactly between double quotes. Your own claim that it is done, a tag, or a report without \
                     their words settles nothing, and '{note}' cannot be retracted by you before: THOR retracts it itself once it \
                     is settled.",
                    answers = model::store::ORDER_ANSWER_ID,
                    note = model::store::ORDER_NOTE_ID
                ))),
            }
        }
    }
}
