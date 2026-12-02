use super::*;

// ------------------------------------------------------- Lane C: the capture
// guard (SPEC-ENFORCEMENT.md section 2). The wiring here is deliberately
// thin: every real decision lives in `serve::capture`'s pure functions; these
// three do only the I/O (read the rulebook/marker file, read the store,
// write the marker file back) and translate the result into `hook_once`'s
// own `HookOutput` shape.

/// C1 (SPEC-ENFORCEMENT.md 2.1, redesigned - see
/// `JUDGE-TRANSPORT.md` and `capture`'s own doc comment): cheap about
/// BLOCKING, deliberately - no judge call happens here, ever (that would pay
/// its multi-second latency in front of every single prompt, before the
/// model has even started answering; see `judge`'s own doc comment). Records
/// the raw prompt text and the store's current max event seq for THIS
/// session, unconditionally, on every non-empty prompt. It DOES also read
/// the fallback rulebook and pass it through - `flag_marker_text` stores that
/// match as a PROVISIONAL signal only (so C3 has
/// something to warn on within the same turn); it can never reach the
/// AUTHORITATIVE `tier` field, which stays `None` here regardless and is
/// Stop's alone to fill in, via the judge (`capture_stop_check`). Every
/// failure here - store unreadable, rulebook unreadable, marker file
/// unreadable/unwritable - is silent: this must never slow down or fail a
/// prompt (SPEC-ENFORCEMENT.md 1.1). NEVER called for a subagent - see the
/// `UserPromptSubmit` arm above and `payload_is_from_a_subagent`'s own doc
/// comment.
pub(crate) fn capture_flag(store: &thor_core::event_store::EventStore, db_path: &Path, session_id: &str, prompt_text: &str) {
    // `Off` disables the whole capture guard: nothing reads the marker then, so nothing is
    // written either.
    if load_capture_mode(db_path) == capture::CaptureMode::Off {
        return;
    }
    // seq_at_flag = the store's current max event seq: `get_next_seq` is
    // "the next seq a write would take", i.e. max + 1, so max is that minus
    // one (0 on a genuinely empty store - `saturating_sub` so this can never
    // wrap negative).
    let Ok(next_seq) = store.get_next_seq() else { return };
    let seq_at_flag = next_seq.saturating_sub(1);
    let marker_path = capture::default_marker_path(db_path);
    // Read and written under the file's lock: two sessions flagging at the same moment each
    // wrote the file from its own reading, and one marker was lost.
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&marker_path));
    let existing = std::fs::read_to_string(&marker_path).ok();
    // The NARROW trigger set is the compiled-in default the moment no real
    // `guard-capture-rulebook.json` exists yet - see
    // `capture::resolve_rulebook_text`'s own doc comment for why this matters
    // most for self-adjudicate mode (its entire trigger signal IS this
    // rulebook firing at all).
    let rulebook_text =
        capture::resolve_rulebook_text(std::fs::read_to_string(capture::default_rulebook_path(db_path)).ok());
    let Some(new_text) =
        capture::flag_marker_text(existing.as_deref(), session_id, prompt_text, seq_at_flag, Some(&rulebook_text))
    else {
        return;
    };
    let _ = serve::store_dir::write(&marker_path, new_text);
}

/// C2 (SPEC-ENFORCEMENT.md 2.2): the one Stop path allowed to open the
/// store, and only read-only - `EventStore::open_existing` never creates a
/// store (unlike `EventStore::new`), which matches that claim literally: by
/// the time a marker exists at all, C1 has already run in this same session
/// and the store already exists. Every failure - no marker, marker file
/// unreadable/malformed, store missing/corrupt/unreadable - falls through to
/// `None` (ALLOW), the same fail-open as the Response Guard right above this
/// call in `hook_once`. This is also SPEC-ENFORCEMENT.md's own safety-model
/// test 9 in wiring form: a debt whose payment cannot be proven (the store
/// will not open) never blocks.
///
/// The classification itself (judge, or its fallback) is deliberately
/// skipped whenever the debt is ALREADY paid - `capture::decide_stop` would
/// discard it anyway (a paid debt always wins over any verdict), so checking
/// `paid` first saves a real judge round trip on every turn where the model
/// already did the right thing.
/// Returns the block's reason; the caller holds the Stop with it (and the
/// evaluation ask rides along).
pub(crate) fn capture_stop_check(db_path: &Path, session_id: &str) -> Option<String> {
    // `Off` is checked before anything else here is even read - the cheapest
    // possible "never blocks anything" (OPTION4-IMPLEMENTATION.md): no marker
    // file, no store, nothing.
    let mode = load_capture_mode(db_path);
    if mode == capture::CaptureMode::Off {
        return None;
    }

    let marker_path = capture::default_marker_path(db_path);
    let marker_text = std::fs::read_to_string(&marker_path).ok()?;
    let mut markers = capture::read_markers(&marker_text);
    let marker = markers.get(session_id)?.clone();

    let store = serve::store_dir::open_existing(db_path).ok()?;
    let kinds: Vec<_> = store.events_since(marker.seq_at_flag).ok()?.into_iter().map(|e| e.kind).collect();
    let paid = capture::debt_paid(&kinds);

    // Mode decides who judges: SelfAdjudicate never reads the judge config
    // and never spawns anything (`capture::decide_self_adjudicate` is pure);
    // Judge is the pre-existing path, unchanged. `Off` was already handled
    // above, so it can never reach this match.
    let (verdict, next) = match mode {
        capture::CaptureMode::Off => unreachable!("returned above"),
        capture::CaptureMode::SelfAdjudicate => capture::decide_self_adjudicate(&marker, paid),
        capture::CaptureMode::Judge => {
            let classification = if paid { None } else { classify_capture(db_path, &marker.prompt) };
            capture::decide_stop(&marker, paid, classification.as_ref())
        }
    };

    // Persist whatever the decision above decided: clear the marker (debt
    // paid, warn tier, no verdict, or already blocked once) or keep it with
    // blocked_once now true. Best-effort - a failed write here must never
    // stop the verdict already decided from being returned.
    match &next {
        Some(updated) => {
            markers.insert(session_id.to_string(), updated.clone());
        }
        None => {
            markers.remove(session_id);
        }
    }
    if let Ok(text) = serde_json::to_string(&markers) {
        let _ = serve::store_dir::write(&marker_path, text);
    }

    match verdict {
        // Nothing else had anything to say, so this is where the one debt
        // that never gets paid voluntarily is collected.
        capture::StopVerdict::Allow => None,
        capture::StopVerdict::Block(reason) => Some(reason),
    }
}

/// Which capture-guard mode is live right now, for THIS store
/// (OPTION4-IMPLEMENTATION.md): the one place that does the I/O
/// `capture::resolve_capture_mode` itself deliberately stays free of, so that
/// pure decision rule can be unit-tested without touching a filesystem at
/// all. Reads `guard-capture-mode.json` (explicit override, if present and
/// parseable) and whether a real, usable judge config exists
/// (`judge::default_judge_config_path`/`judge::parse_judge_config`) - the
/// signal `resolve_capture_mode` falls back to inferring from when no
/// explicit mode is set.
pub(crate) fn load_capture_mode(db_path: &Path) -> capture::CaptureMode {
    let mode_text = std::fs::read_to_string(capture::default_mode_config_path(db_path)).ok();
    let judge_configured = std::fs::read_to_string(judge::default_judge_config_path(db_path))
        .ok()
        .and_then(|text| judge::parse_judge_config(&text))
        .is_some();
    capture::resolve_capture_mode(mode_text.as_deref(), judge_configured)
}

/// The judge decides; its fallback (the deterministic rulebook, capped to
/// warn-only - `capture::fallback_decision`) never blocks. Every error - no
/// judge config beside the store, an unreadable/malformed config, a command
/// that cannot be spawned, a run that exceeds its configured timeout, or an
/// answer that does not parse into BLOCK/WARN/ALLOW - falls through to the
/// fallback. See `judge`'s own doc comment and `JUDGE-TRANSPORT.md` for the
/// whole fallback ladder. Only ever called from `capture_stop_check` (Stop)
/// - never from `capture_flag` (UserPromptSubmit), which is the whole point
///   of moving classification here (SPEC: "the judge runs at Stop, never at
///   UserPromptSubmit").
pub(crate) fn classify_capture(db_path: &Path, prompt_text: &str) -> Option<capture::FlagDecision> {
    let judge_config_text = std::fs::read_to_string(judge::default_judge_config_path(db_path)).ok();
    if let Some(config) = judge_config_text.as_deref().and_then(judge::parse_judge_config) {
        if let Some(verdict) = judge::run_judge(&config, prompt_text) {
            return capture::from_judge_verdict(verdict);
        }
    }
    let rulebook_text = std::fs::read_to_string(capture::default_rulebook_path(db_path)).ok();
    capture::fallback_decision(rulebook_text.as_deref(), prompt_text)
}

/// C3 (SPEC-ENFORCEMENT.md 2.3, - see `capture::sink_verdict`'s
/// own doc comment): decide what happens to a write at a mirror sink. Reuses
/// the store `hook_once` already has open for this PreToolUse call (unlike
/// C2, this arm never returns before the store is opened, so there is no
/// separate "read-only, may open its own" concern here). Every failure - no
/// marker, store read failure - falls through to `SinkVerdict::Allow`. NEVER
/// called for a subagent - see the `PreToolUse` arm above and
/// `payload_is_from_a_subagent`'s own doc comment.
pub(crate) fn capture_sink_check(
    store: &thor_core::event_store::EventStore,
    db_path: &Path,
    session_id: &str,
    file_path: Option<&str>,
) -> capture::SinkVerdict {
    // `Off` disables the whole capture guard, C3 included - checked first, no
    // marker file even read (OPTION4-IMPLEMENTATION.md).
    if load_capture_mode(db_path) == capture::CaptureMode::Off {
        return capture::SinkVerdict::Allow;
    }
    let marker_path = capture::default_marker_path(db_path);
    let Ok(marker_text) = std::fs::read_to_string(&marker_path) else { return capture::SinkVerdict::Allow };
    let markers = capture::read_markers(&marker_text);
    let Some(marker) = markers.get(session_id) else { return capture::SinkVerdict::Allow };
    let Ok(events) = store.events_since(marker.seq_at_flag) else { return capture::SinkVerdict::Allow };
    let kinds: Vec<_> = events.into_iter().map(|e| e.kind).collect();
    let paid = capture::debt_paid(&kinds);
    capture::sink_verdict(Some(marker), paid, file_path)
}
