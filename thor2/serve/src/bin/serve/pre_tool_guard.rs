use super::*;

/// Write down what the gate just DID.
///
/// Items, checks, dead anchors and crowding are all counted, and so is the one
/// capability the gate exists for, refusing a wrong write: how often the gate
/// fired, and how often it had something to say and said nothing (a stand-down
/// that nothing counts can hide a broken gate for as long as nobody reads the code).
///
/// Opens its OWN handle: the guard holds a read-only store and a refusal
/// must never wait on, or be lost to, a writable one. Fail-silent from top
/// to bottom, for the same reason every sidecar here is - a log that cannot
/// take a measurement must never cost a refusal.
/// `subject` is the id the outcome is filed under: a rule id for a real
/// prohibition (read back out of the wording with `absent_guard::rule_id_of`
/// - for the PreToolUse guards by `serve::guard_verdict`, into
///   `Verdict::rule_id`), or the NAME of a
///   guard when what stood aside was the guard itself rather than any one rule.
///   Head-neutral either way, so neither can ever create or move an item.
///   `actor` is the REAL actor this hook run is stamped with (`hook_once`'s own
///   `actor` argument - "hook" for a normal Claude Code run, whatever
///   `--actor` validated otherwise) - never a hardcoded `"hook"`.
///
/// Why: Piping a hand-built payload into
/// `serve hook --actor probe` produced a real refusal, and the log recorded
/// it with actor `"hook"` anyway - the flag never reached this write. Since a
/// refusal on record newer than a rule's last revision settles that rule
/// (`model::store::teeth_state`), a probe left no trace of being one: any
/// session could settle a heavy rule with a self-built, even one-sided,
/// payload. See `model::store::ASSISTANT_DELIVERY_ACTOR`'s own use in
/// `RefusalRecord` for the other half of the fix - only a refusal actually
/// stamped this way counts as field evidence at all.
///
/// `tool_use_id` is the payload's own id of the tool call the outcome is
/// about. A refusal carries it so the call can be found later in the
/// session's own transcript (`serve::attest::verify_refusal`): without it a
/// refusal can never be checked, and is never counted as field evidence.
pub(crate) fn record_gate(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    refused: bool,
    subject: &str,
    target: &str,
    tool_use_id: Option<&str>,
) {
    let rule_id = subject.to_string();
    if serve::store_dir::is_copy(db_path) {
        deliver::copy_telemetry_gate(db_path, session_id, actor, refused, &rule_id, target, tool_use_id);
        return;
    }
    let Ok(mut store) = serve::store_dir::open_existing(db_path) else { return };
    deliver::record_gate_outcome(&mut store, &deliver::GateOutcome { session_id, lineage_id: session_id, actor, at: &time::now_iso8601(), refused, entity_id: &rule_id, target, tool_use_id });
}

/// The PreToolUse guards' own I/O wrapper. Every decision is made by
/// `serve::guard_verdict::pre_tool` (see that module's own doc comment for
/// the arms, their doctrine and their order); this keeps only what is not a
/// decision:
///
/// - the staleness sidecar (`record_absent_guard_staleness`,
///   `record_command_guard_staleness`), recorded from the SAME candidate pools
///   the decision was made on - never a second fetch - for each arm that got
///   as far as fetching them, whether or not anything is refused. Observation
///   only: it never influences the refusal;
/// - the once-per-session marker, which changes only the WORDING of a refusal
///   (`with_repeat_wording`), never whether it happens;
/// - the refusal's record in the log (`record_gate`), under the rule the
///   refusal names.
///
/// In that order, as when the hook decided these itself: the staleness
/// sidecar stamps its findings with the store's current last seq, and the
/// refusal record is an append to that same store.
///
/// Every failure is silence (`None`), never a block - the same "any error,
/// anywhere, is silence" doctrine every other guard in this file follows.
// Each argument is a different input of one operation, passed as they are by its one call site; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pre_tool_guard_block(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    actor: &str,
    tool_use_id: Option<&str>,
    owner: Option<serve::absent_guard::OwnerWords>,
    go_word: Option<serve::absent_guard::OwnerWords>,
    quoted_in: Option<&Value>,
    unreadable: &mut Option<String>,
) -> Option<String> {
    // `go_word` answers a rule that needs the owner's go (the longer window); `owner` is his
    // last two messages, for `owner asked:` below.
    let judgement = guard_verdict::pre_tool(store, tool_name, tool_input, project, root, cwd, go_word);
    *unreadable = judgement.unreadable.clone();
    if let Some(file) = &judgement.pools.file {
        record_absent_guard_staleness(store, db_path, &file.location, &file.ranked, &file.file_path, root);
    }
    if let Some(pool) = &judgement.pools.command {
        record_command_guard_staleness(store, db_path, &pool.items, &pool.segments, &pool.command, root);
    }
    let verdict = judgement.verdict?;
    // One record per rule the refusal names: a combined "answer ALL" message
    // names several, and opens with no rule id of its own.
    let rule_ids: Vec<String> = absent_guard::rule_ids_of(&verdict.reason).into_iter().map(str::to_string).collect();
    // A RULE YIELDS WHEN THE OWNER HIMSELF ASKED FOR THE STEP (`serve::owner_asked`): the call
    // carries a whole message of his, behind `owner asked:`, and it is one of the last two he
    // typed. The call goes through and is written down for his list; a rule that needs his
    // go-word never yields this way, and neither does a copy, which records nothing.
    // The same for a call with no room for the quote (a file edit): his words came in a call
    // of their own right before it (`owner_asked::grant`), and this is that call, unchanged.
    let can_yield = !serve::store_dir::is_copy(db_path) && serve::owner_asked::can_yield(store, &rule_ids);
    let call = serve::owner_asked::call_digest(tool_name, quoted_in);
    let now = time::now_unix();
    let words = match can_yield {
        true => owner_asked_words(quoted_in, owner).or_else(|| serve::owner_asked::take_grant(db_path, session_id, &call, now)),
        false => None,
    };
    if let Some(words) = words {
        if let Ok(mut log) = serve::store_dir::open_existing(db_path) {
            for id in &rule_ids {
                serve::owner_asked::record(&mut log, session_id, id, &verdict.target, &words, tool_use_id);
            }
        }
        return None;
    }
    let refusal_kept = !can_yield || serve::owner_asked::remember_refused(db_path, session_id, &call, now);
    let reason = match &verdict.repeat {
        Some(guard_verdict::RepeatKey::File(attempt)) => {
            with_repeat_wording(&absent_guard::default_marker_path(db_path), session_id, attempt, verdict.reason)
        }
        Some(guard_verdict::RepeatKey::Command(attempt)) => {
            with_repeat_wording(&absent_guard::default_command_marker_path(db_path), session_id, attempt, verdict.reason)
        }
        None => verdict.reason,
    };
    let reason = match refusal_kept {
        true => reason,
        false => format!("{reason} {}", serve::owner_asked::NOT_KEPT_NOTE),
    };
    for id in &rule_ids {
        record_gate(db_path, session_id, actor, true, id, &verdict.target, tool_use_id);
    }
    Some(reason)
}

/// The owner's message a call quotes behind `owner asked:`, when the quote is a whole message
/// among his last two. `None` in every other case.
pub(crate) fn owner_asked_words(quoted_in: Option<&Value>, owner: Option<serve::absent_guard::OwnerWords>) -> Option<String> {
    let quotes = serve::owner_asked::quotes_in(quoted_in);
    if quotes.is_empty() {
        return None;
    }
    let typed = owner?().ok()?;
    serve::owner_asked::confirmed(&quotes, &typed).map(str::to_string)
}

/// THE OWNER'S LAST TWO MESSAGES (for `owner asked:`): this turn's and the one before, from the
/// session's MAIN transcript (a subagent's payload names its own file, whose
/// "user" lines are the orchestrator's brief, never the owner). `Err` says
/// why they cannot be read; the guard then refuses.
///
/// A message counts only when THOR's own record of what the owner typed
/// (`serve::prompt_record`) holds it too, in the same order as the saved
/// conversation: a line appended to the saved conversation is no go. The
/// messages that survive may be none; the guard then refuses.
pub(crate) fn owner_words_of(db: &Path, payload: &Value, session_id: &str) -> Result<Vec<String>, String> {
    let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from);
    let root = serve::claude_dirs::projects_dir();
    let path = serve::attest::main_transcript_of(named.as_deref(), root.as_deref(), session_id)
        .ok_or_else(|| format!("no main transcript of session {session_id} was found"))?;
    let saved = serve::attest::owner_messages(&path, 2)?;
    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
    let pairs = saved.into_iter().map(|m| (m, String::new())).collect();
    Ok(serve::prompt_record::confirmed_pairs(db, Some(own_session), pairs).into_iter().map(|(m, _)| m).collect())
}

/// How long a go-word the owner typed keeps counting for a rule that needs his go: twelve hours,
/// measured from the time THOR's record gives his message. He types the word once for a release,
/// and a follow-up fix in the same release must not ask him for it again; a day-old word is no
/// longer about the work in front of him.
pub(crate) const GO_WORD_WINDOW_SECS: i64 = 12 * 60 * 60;

/// THE OWNER'S GO-WORD MESSAGES for a rule marked owner-approval: the messages he typed in this
/// session in the last `GO_WORD_WINDOW_SECS`, not just his last two. Same proof as
/// `owner_words_of` (the saved conversation, confirmed by THOR's own record of his typing, same
/// session only), plus the record's time, and a message that refuses ("nee", "not", "first") is
/// left out. The record keeps the last `KEPT_PER_SESSION` messages of a session, so that is how
/// far back a go can be found.
pub(crate) fn go_words_of(db: &Path, payload: &Value, session_id: &str) -> Result<Vec<String>, String> {
    let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from);
    let root = serve::claude_dirs::projects_dir();
    let path = serve::attest::main_transcript_of(named.as_deref(), root.as_deref(), session_id)
        .ok_or_else(|| format!("no main transcript of session {session_id} was found"))?;
    let saved = serve::attest::owner_messages(&path, serve::prompt_record::KEPT_PER_SESSION)?;
    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
    let pairs = saved.into_iter().map(|m| (m, String::new())).collect();
    let since = time::now_unix() - GO_WORD_WINDOW_SECS;
    let confirmed = serve::prompt_record::confirmed_pairs_since(db, Some(own_session), pairs, since);
    Ok(confirmed.into_iter().map(|(m, _)| m).filter(|m| serve::unpin_gate::is_a_go(m)).collect())
}

/// A refusal's wording once its marker has been read: a repeat of an attempt
/// this session already had refused gets `absent_guard::escalated`'s wording,
/// and a first attempt is marked so that its repeat will. Keyed per ATTEMPT
/// (`absent_guard::attempt_key`), never per file or per rule alone.
///
/// THE MARKER NEVER DECIDES WHETHER, ONLY WHAT IT SAYS. the
/// marker was read before any rule was, and an attempt it recognised passed
/// unexamined - the file arm keyed on the file and the command arm on the
/// anchor, so ONE refusal disarmed that rule for the whole session. A repeat
/// is now refused like the first; its text differs only so a caller that
/// reads it learns to stop resending the same thing.
pub(crate) fn with_repeat_wording(marker_path: &Path, session_id: &str, attempt: &str, reason: String) -> String {
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(marker_path));
    let marker_text = std::fs::read_to_string(marker_path).ok();
    let markers = marker_text.as_deref().map(absent_guard::read_blocked).unwrap_or_default();
    let repeat = absent_guard::already_blocked(&markers, session_id, attempt);
    // A marker file that is there but cannot be parsed is kept, not replaced.
    let readable = marker_text.as_deref().is_none_or(|t| serde_json::from_str::<serde_json::Value>(t).is_ok());
    if !repeat && readable {
        if let Some(text) = absent_guard::mark_blocked_text(marker_text.as_deref(), session_id, attempt) {
            let _ = serve::store_dir::write(marker_path, text);
        }
    }
    if repeat {
        absent_guard::escalated(&reason)
    } else {
        reason
    }
}

/// Fold one pass into the staleness sidecar beside the store, stamped with the log's tip.
/// Best effort: a store that cannot report its tip or a sidecar that cannot be locked records
/// nothing and is traced, and never changes what the caller does.
pub(crate) fn fold_into_stale_sidecar(
    store: &EventStore,
    db_path: &Path,
    findings: &[absent_guard::StaleFinding],
    scanned: &[String],
) {
    let now_seq = match store.log_tip() {
        Ok(tip) => tip,
        Err(e) => return serve::trace::point(&format!("stale sidecar: the log tip could not be read: {e}")),
    };
    if let Err(e) = absent_guard::record_stale(&absent_guard::default_stale_path(db_path), findings, scanned, now_seq) {
        serve::trace::point(&format!("stale sidecar: not recorded: {e}"));
    }
}

/// The staleness sidecar's own I/O wrapper (see `absent_guard::StaleRecord`'s
/// own doc comment for the file's shape): read whatever it already held,
/// fold in every finding from THIS call's own content and location scans,
/// write it back - best effort throughout, exactly like every other marker
/// file in this binary (an unreadable or unwritable sidecar is silence,
/// never a panic and never a reason to change what the caller does). Called
/// for its side effect alone, from `pre_tool_guard_block`, on every call
/// whose file arm fetched its pools - whether or not a block is about to
/// fire - and its result is never inspected by anything that decides one.
///
/// Also stamps every finding it folds in with `now_seq` - the store's own
/// current max seq, the exact computation `capture_flag` already uses for
/// its unrelated `seq_at_flag` - onto `StaleRecord::seq_at_record` (via
/// `record_stale_text`'s own parameter of the same name). This is what lets
/// `stale_guard_stop_check` later answer "has this item been revised or
/// retracted SINCE it was recorded here". A store that will not even report
/// its own next seq is the one failure this best-effort function does not
/// fold into a wrong seq - it skips recording entirely instead, same as any
/// other failure here.
pub(crate) fn record_absent_guard_staleness(
    store: &EventStore,
    db_path: &Path,
    location_candidates: &[serve::live::LiveItem],
    ranked: &[serve::rank::RankedItem],
    file_path: &str,
    root: Option<&Path>,
) {
    let mut findings = absent_guard::stale_in_location(location_candidates, file_path, root);
    findings.extend(absent_guard::stale_in_content(ranked, file_path, root));
    findings.extend(absent_guard::stale_in_dir_content(location_candidates, file_path, root));
    // Every id this pass looked at, so one that has recovered is dropped
    // instead of being reported for the rest of its life.
    let scanned: Vec<String> =
        location_candidates.iter().map(|li| li.id.clone()).chain(ranked.iter().map(|r| r.id.clone())).collect();
    fold_into_stale_sidecar(store, db_path, &findings, &scanned);
}

/// The command arm's own staleness I/O wrapper - mirrors
/// `record_absent_guard_staleness` exactly (best effort throughout: an
/// unreadable or unwritable sidecar is silence, never a panic and never a
/// reason to change what the caller does), folding into the SAME
/// `absent-guard-stale.json` sidecar that function already writes
/// (`StaleRecord`/`StaleFinding` are keyed by item id, not by "file" vs
/// "command" - see `absent_guard::stale_in_command`'s own doc comment).
pub(crate) fn record_command_guard_staleness(
    store: &EventStore,
    db_path: &Path,
    command_candidates: &[serve::live::LiveItem],
    segments: &[serve::shell::Segment],
    command: &str,
    root: Option<&Path>,
) {
    let findings = absent_guard::stale_in_command_in(command_candidates, segments, command, root);
    let scanned: Vec<String> = command_candidates.iter().map(|li| li.id.clone()).collect();
    fold_into_stale_sidecar(store, db_path, &findings, &scanned);
}
