use super::*;

/// Where the last panic of this process happened, `crate/src/file.rs:line`.
pub(crate) static PANIC_AT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// A panic location as a bug write-up may carry it: from the crate folder on,
/// never an absolute path (a dependency panics inside the cargo registry, in a
/// folder named after the user's home).
pub(crate) fn panic_place(file: &str, line: u32) -> String {
    let flat = file.replace('\\', "/");
    let tail = match flat.rfind("/src/") {
        Some(at) => {
            let before = &flat[..at];
            let krate = before.rsplit('/').next().unwrap_or("");
            format!("{krate}{}", &flat[at..])
        }
        None => flat.rsplit('/').next().unwrap_or("").to_string(),
    };
    format!("{}:{line}", tail.trim_start_matches('/'))
}

/// How much of a prompt's context may already be there for the bug nudge to
/// still ride along (the nudge is about 4 KB; the context stays far below the
/// size Claude Code keeps whole).
pub(crate) const BUG_NUDGE_ROOM_BYTES: usize = 3_500;

/// `actor` is the actor stamped on every delivery (`ItemServed`) this call
/// makes - `usefulness::ASSISTANT_DELIVERY_ACTOR` ("hook") for an ordinary
/// run, or whatever `--actor` validated for a caller that is not an
/// assistant harness (see that constant's own doc comment, and `Command::
/// Hook`'s own doc comment on `actor`/`no_record`). `no_record` true skips
/// every one of the three `deliver::record_delivery*` calls below entirely -
/// for a measurement run - while leaving everything else, stdout included,
/// completely unaffected: `ids` is computed exactly as before either way,
/// only the write itself is skipped. It also holds the store's directory
/// read-only for the whole call (`serve::store_dir`), so no state file beside
/// the store is written either and the store is opened read-only.
///
/// One hook call: `hook_inner` decides what the surfaces say, and this hands a
/// Stop notice that does not hold the turn on to the session's next turn
/// Since 2.5 such a notice goes out at Stop as
/// `systemMessage` only - for the owner, never waking the model - so the agent
/// would otherwise never learn it: it is queued once, and the session's next
/// `UserPromptSubmit` opens with it as context. Never for a subagent, never on
/// a hook run that records nothing.
pub(crate) fn hook_once(db_path: &Path, payload_text: Option<String>, actor: &str, no_record: bool) -> Option<HookOutput> {
    let no_record = no_record || serve::store_dir::is_copy(db_path);
    let raw = match payload_text {
        Some(text) => text,
        None => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).ok()?;
            raw
        }
    };
    let payload: Option<Value> = serde_json::from_str(&raw).ok();
    let event_name: String =
        payload.as_ref().and_then(|p| p.get("hook_event_name")).and_then(|v| v.as_str()).unwrap_or("PreToolUse").to_string();
    let language = serve::plan::reply_language(db_path);
    serve::trace::point("before the hook itself");
    let out = with_line_for_the_person(&event_name, hook_inner(db_path, Some(raw), actor, no_record), language.as_deref());
    serve::trace::point("after the hook itself");
    // Every Stop and whether it held the turn, for doctor's volume line
    if let (true, "Stop", Some(p)) = (!no_record, event_name.as_str(), payload.as_ref()) {
        serve::volume::record_stop(db_path, &resolve_session_id(p), matches!(out, Some(HookOutput::Decision(_))));
    }
    let Some(payload) = payload.filter(|p| !no_record && !payload_is_from_a_subagent(p)) else { return out };
    // Every Stop looks at the setting files the owner edits by hand (a few small files): a change put
    // back before the next session start is still named there (`serve::mode_files`).
    if event_name == "Stop" {
        serve::mode_files::note_at_stop(db_path);
    }
    let session_id = resolve_session_id(&payload);
    match (event_name.as_str(), out) {
        ("Stop", Some(HookOutput::Warn { text })) => {
            serve::next_turn::queue(db_path, &session_id, &text);
            Some(HookOutput::Warn { text })
        }
        ("UserPromptSubmit", out @ (None | Some(HookOutput::Context { .. }) | Some(HookOutput::ContextWithNotice { .. }))) => {
            let waiting = serve::next_turn::take(db_path, &session_id);
            // After a compaction the owner's own last messages come back once, with the first
            // hook call that can carry them (`serve::compact_handback`).
            let handback = serve::compact_handback::take(db_path, &session_id, serve::time::now_unix());
            // THE BUG NUDGE (`serve::thor_bugs`): at most one THOR bug
            // candidate per session, on the first prompt the owner typed, and
            // never when this prompt already carries a long block (an
            // evaluation start note): it is deferred, not spent.
            let in_front: usize = match &out {
                Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block.len(),
                _ => 0,
            };
            let owner_typed = payload.get("prompt").and_then(|v| v.as_str()).is_some_and(serve::prompt::is_owners_own_text);
            let bug_nudge = (owner_typed && in_front < BUG_NUDGE_ROOM_BYTES)
                .then(|| serve::thor_bugs::nudge_for_session(db_path, &session_id, serve::time::now_unix()))
                .flatten();
            // THE LENGTH REMINDER (`serve::length_reminder`): one short line on
            // every prompt the owner types, so the limit is fresh when the answer
            // is written. Left out when the prompt already carries a long block.
            let length_line =
                (owner_typed && in_front < BUG_NUDGE_ROOM_BYTES).then(|| serve::length_reminder::for_prompt(db_path)).flatten();
            // A BREACH SAID NOW, NOT HELD THEN (`serve::reply_breach`): a rule with `on_break:
            // next_prompt` held nothing at the last Stop; its line is handed over once, on the
            // next prompt the owner typed.
            let breach_line = owner_typed.then(|| serve::reply_breach::take(db_path, &session_id)).flatten();
            if waiting.is_empty() && bug_nudge.is_none() && length_line.is_none() && handback.is_none() && breach_line.is_none() {
                return out;
            }
            let mut notes = handback.unwrap_or_default();
            if let Some(line) = breach_line {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&line);
            }
            if !waiting.is_empty() {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&serve::next_turn::render(&waiting));
            }
            if let Some(line) = length_line {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&line);
            }
            if let Some(nudge) = bug_nudge {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&nudge);
            }
            let with = |block: String| if block.is_empty() { notes.clone() } else { format!("{notes}\n\n{block}") };
            Some(match out {
                None => HookOutput::Context { event_name: event_name.to_string(), block: notes, verdicts: Vec::new() },
                Some(HookOutput::Context { event_name, block, verdicts }) => HookOutput::Context { event_name, block: with(block), verdicts },
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: with(block), notice, verdicts }
                }
                Some(other) => other,
            })
        }
        // A session start after a compaction: the session is owed the owner's last messages.
        ("SessionStart", out) => {
            if payload.get("source").and_then(|v| v.as_str()) == Some("compact") {
                serve::compact_handback::owe(db_path, &session_id, serve::time::now_unix());
            }
            out
        }
        // The first tool call after a compaction carries them, when the next prompt has not yet.
        // A refusal is never touched.
        ("PreToolUse", out @ (None | Some(HookOutput::Context { .. }) | Some(HookOutput::ContextWithNotice { .. }))) => {
            let Some(handback) = serve::compact_handback::take(db_path, &session_id, serve::time::now_unix()) else { return out };
            let with = |block: String| if block.is_empty() { handback.clone() } else { format!("{handback}\n\n{block}") };
            Some(match out {
                None => HookOutput::Context { event_name: event_name.to_string(), block: handback, verdicts: Vec::new() },
                Some(HookOutput::Context { event_name, block, verdicts }) => HookOutput::Context { event_name, block: with(block), verdicts },
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: with(block), notice, verdicts }
                }
                Some(other) => other,
            })
        }
        (_, out) => out,
    }
}

/// The channel boundary itself: whatever `hook_once` returns or panics with,
/// this prints at most one JSON object and always exits 0. A silent panic
/// hook is installed first so a bug in the selection/render path cannot even
/// leak a Rust panic message - R5's "never speak on failure" applied at the
/// one place it has to hold regardless of what changes underneath it.
///
/// THE JUDGE REENTRANCY GUARD (see `serve::reentry`'s own doc comment and
/// `JUDGE-TRANSPORT.md`'s "Judge reentrancy" section for the whole hazard):
/// this is the FIRST thing `cmd_hook` does, before the panic hook, before
/// `hook_once`, before the store is ever opened, before ANY surface runs.
/// `serve::reentry::is_reentrant()` is true exactly when this process is a
/// descendant of a judge invocation (the child `claude` CLI process the
/// judge transport spawned, or anything THAT process in turn started - a
/// hook it fires, an MCP server it registers) - marked by
/// `judge::run_judge_command` via an inherited environment variable, never
/// by anything this process has to notice about its own call site. When
/// marked, this function does NOTHING AT ALL: no injection, no block, no
/// delivery event, no store write - it exits immediately, exactly as
/// successfully as a hook that simply had nothing to say. This is not an
/// error path and must never look like one; a marked invocation is the
/// EXPECTED shape for a hook firing inside the judge's own child session,
/// not a failure.
/// Everything a caller can check BEFORE the hook runs, as a pure answer
/// instead of silence: `Ok(())` means this run can look, `Err(line)` says why
/// it cannot in one sentence.
///
/// WHY THIS EXISTS (asked for by the first program that drives this
/// boundary itself). `hook` prints nothing and exits 0 on every failure,
/// deliberately: an assistant must never be broken by its own memory. But from
/// outside, that silence is identical to "no rule applies here", and a program
/// whose whole purpose is to stop a wrong action cannot tell those two apart.
/// Both cases this closes were found in real use: a payload that is not valid
/// JSON, and a store path that does not exist.
pub(crate) fn hook_preflight(raw: &str, db_path: &Path) -> Result<(), String> {
    if let Err(e) = serde_json::from_str::<Value>(raw) {
        return Err(format!(
            "could not look: the payload on stdin is not valid JSON ({e}). A Windows path written with single backslashes is the usual cause - use forward slashes in the payload."
 ));
 }
 if !db_path.exists() {
 return Err(format!("could not look: there is no memory at {}", db_path.display()));
 }
 if let Err(e) = serve::store_dir::open_existing(db_path) {
 return Err(format!("could not look: the memory at {} would not open ({e})", db_path.display()));
 }
 Ok(())
}

/// Whether `s` is an acceptable `--actor` label for `Command::Hook`: 1 to 32
/// characters, every one a lowercase ascii letter, digit, dash or underscore.
/// A pure function of a borrowed `&str` - no clap, no process exit - so the
/// exact rule can be unit tested directly (see `valid_actor_label_tests`
/// below) rather than only indirectly, by spawning the binary and reading
/// its exit code.
pub(crate) fn valid_actor_label(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The actor `serve hook` stamps its recorded events with: `--actor` when
/// given and acceptable, else `usefulness::ASSISTANT_DELIVERY_ACTOR`
/// ("hook"). `Err` is the one line printed before exiting 2.
///
/// A name reserved for THOR itself is refused with the store's own sentence
/// (`model::store::refuse_reserved_actor`): the events this hook records are
/// written raw, below the store's fence, so this is where that fence has to
/// stand for them. Its own default, `hook`, stays accepted - this IS the hook.
pub(crate) fn hook_actor(actor: Option<String>) -> Result<String, String> {
    match actor {
        None => Ok(usefulness::ASSISTANT_DELIVERY_ACTOR.to_string()),
        Some(a) if !valid_actor_label(&a) => Err(format!(
            "--actor must be 1 to 32 characters of lowercase ascii letters, digits, dash or underscore, got '{a}'"
        )),
        Some(a) if a == usefulness::ASSISTANT_DELIVERY_ACTOR => Ok(a),
        Some(a) => match model::store::refuse_reserved_actor(&a) {
            Ok(()) => Ok(a),
            Err(refusal) => Err(refusal.to_string()),
        },
    }
}

pub(crate) fn cmd_hook(db_path: &Path, diagnose: bool, actor: Option<String>, no_record: bool) {
 // Validated HERE, before the reentry check below: a malformed `--actor`
 // is the caller's own mistake (a typo in whatever is invoking this),
 // never the silent fail-open R5 protects for a real hook payload, so it
 // is named on stderr in exactly one line and exits 2 regardless of
 // reentry or `--diagnose`. `None` (the flag was left off) is the default,
 // `usefulness::ASSISTANT_DELIVERY_ACTOR` ("hook"), byte for byte what
 // every call site below already wrote before this flag existed.
 let actor = match hook_actor(actor) {
 Ok(actor) => actor,
 Err(line) => {
 eprintln!("{line}");
 std::process::exit(2);
 }
 };
 if serve::reentry::is_reentrant() {
 if diagnose {
 eprintln!("did not look: this process is a hook inside a hook, which never runs the surfaces again");
 }
 std::process::exit(0);
 }
 // `--no-record` holds the store's directory for the whole call, the
 // diagnosing open below included - see `serve::store_dir`.
 DIAGNOSE_RUN.store(diagnose, std::sync::atomic::Ordering::Relaxed);
 let no_record = no_record || serve::store_dir::is_copy(db_path);
 let _hold = serve::store_dir::hold_for(db_path, no_record);
 // Read stdin HERE only for the diagnosing path, which has to inspect the
 // payload before the surfaces run; a normal run lets `hook_once` read it,
 // exactly as before.
 let payload_text = if diagnose {
 let mut raw = String::new();
 if std::io::stdin().read_to_string(&mut raw).is_err() {
 eprintln!("could not look: the payload on stdin could not be read");
 std::process::exit(2);
 }
 if let Err(line) = hook_preflight(&raw, db_path) {
 eprintln!("{line}");
 std::process::exit(2);
 }
 Some(raw)
 } else {
 None
 };
 // Silent, but it keeps WHERE THOR's own source panicked, so a panic that
 // nothing else reports becomes a bug candidate (`serve::thor_bugs`).
 std::panic::set_hook(Box::new(|info| {
 if let (Some(location), Ok(mut at)) = (info.location(), PANIC_AT.lock()) {
 *at = panic_place(location.file(), location.line());
 }
 }));
 let db_path = db_path.to_path_buf();
 let for_panic = db_path.clone();
 let result = std::panic::catch_unwind(move || hook_once(&db_path, payload_text, &actor, no_record));
 if result.is_err() {
 let place = PANIC_AT.lock().map(|at| at.clone()).unwrap_or_default();
 serve::thor_bugs::record_panic(&for_panic, "hook", &place);
 }
 // Taken before the match below consumes `result`.
 let diagnosis: Option<(&str, i32)> = if diagnose {
 Some(match &result {
 Ok(Some(_)) => ("looked, and produced a block", 0),
 Ok(None) => ("looked, and nothing applies here", 0),
 Err(_) => ("could not look: the hook failed internally after starting, and wrote nothing", 2),
 })
 } else {
 None
 };
 // The per-variant shape (including the new `verdicts` sibling on
 // `Context`/`ContextWithNotice` - see that function's own doc comment)
 // now lives in `hook_output_json` alone, so a test can drive it
 // directly without going through this process-exiting function.
 if let Ok(Some(output)) = result {
 let out = hook_output_json(output);
 let _ = serde_json::to_writer(std::io::stdout(), &out);
 }
 if let Some((line, code)) = diagnosis {
 eprintln!("{line}");
 std::process::exit(code);
 }
 std::process::exit(0);
}
