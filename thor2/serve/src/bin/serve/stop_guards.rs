use super::*;
use std::collections::{HashMap, HashSet};

/// The stale-rule guard's own I/O wrapper (see `serve::stale_guard`'s module
/// doc comment for the full doctrine): the THIRD Stop-time check, reached
/// only when neither the Response Guard nor Lane C's capture guard (both
/// above, in `hook_once`'s own Stop arm) had anything to say.
///
/// `Off` (`stale_guard::resolve_mode`) is checked first, the cheapest
/// possible "never blocks anything" - the same shape `capture_stop_check`'s
/// own `Off` check already takes: no marker file, no sidecar, no store,
/// nothing read.
///
/// At most once per session (`stale_guard::already_blocked`/
/// `mark_blocked_text` - its OWN marker file, never `absent_guard`'s, which
/// keys on (session, file) for an unrelated prohibition): once this session
/// has already been told, it is not told again until the NEXT session.
///
/// Settlement is decided per item: for every entry in the stale sidecar,
/// this reads that ONE item's own history (`EventStore::get_events_by_entity`
/// - the same call `model::store::show`/`history` already use), filters it
///   to events after that entry's own `seq_at_record`, and asks
///   `stale_guard::item_settled` (built on the same kind-membership approach
///   `capture::debt_paid` already uses for its own, unrelated debt).
///
/// Every failure - no stale sidecar (nothing has ever gone stale), an
/// unreadable/malformed sidecar or marker, a store that will not open, a
/// per-item history lookup that fails - falls through to `None` (ALLOW),
/// fail-open exactly like every other guard in this file: an entry whose
/// settlement cannot be proven either way is never the reason a turn cannot
/// end silently. A single failed per-item lookup aborts the WHOLE check
/// (via `?`, propagating `None` immediately) rather than guessing for just
/// that one entry - the simplest rule that still never blocks on a doubt.
pub(crate) fn stale_guard_stop_check(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    broken_this_turn: &HashSet<String>,
) -> Option<HookOutput> {
    let mode_text = std::fs::read_to_string(stale_guard::default_mode_config_path(db_path)).ok();
    if stale_guard::resolve_mode(mode_text.as_deref()) == stale_guard::Mode::Off {
        return None;
    }

    let marker_path = stale_guard::default_marker_path(db_path);
    let marker_text = std::fs::read_to_string(&marker_path).ok();
    let blocked = marker_text.as_deref().map(stale_guard::read_blocked).unwrap_or_default();
    // The marker is READ here and acted on at the bottom, after the debt is
    // known. It must not return right here, recording a stand-aside before
    // anything had established there was something to withhold - so every
    // Stop after the first nudge logged one, including turns with an empty
    // sidecar and nothing to say, plus a store write per turn. Both reviews
    // caught it: a number that measures silence must not count silence about
    // nothing.
    let already_nudged = stale_guard::already_blocked(&blocked, session_id);

    let stale_text = std::fs::read_to_string(absent_guard::default_stale_path(db_path)).ok()?;
    let mut stale = absent_guard::read_stale(&stale_text);
    // A rule broken during this very turn (`serve::turn_violation`) is a
    // violation, not a rule gone stale: it is answered by undoing the change,
    // never by revising or retracting the rule.
    stale.retain(|id, _| !broken_this_turn.contains(id));
    if stale.is_empty() {
        return None;
    }

    let store = serve::store_dir::open_existing(db_path).ok()?;
    let mut settled_ids = HashSet::new();
    for (id, record) in &stale {
        let events = store.get_events_by_entity(id).ok()?;
        let kinds: Vec<_> =
            events.into_iter().filter(|e| e.seq > record.seq_at_record).map(|e| e.kind).collect();
        if stale_guard::item_settled(&kinds) {
            settled_ids.insert(id.clone());
        }
    }

    let remaining = stale_guard::outstanding(&stale, &settled_ids);
    if remaining.is_empty() {
        return None;
    }
    // A rule that already held the turn in two other conversations, unchanged since,
    // is left alone (listed in doctor and for the weekly check); it holds again only
    // once the rule changes.
    let held_path = stale_guard::default_held_path(db_path);
    let held = std::fs::read_to_string(&held_path).ok().map(|text| stale_guard::read_held(&text)).unwrap_or_default();
    let rule_seqs: HashMap<String, i64> = remaining
        .iter()
        .map(|e| {
            (e.id.clone(), stale_guard::rule_version(&store, &e.id))
        })
        .collect();
    let (remaining, _left_alone) = stale_guard::split_by_holds(remaining, &held, &rule_seqs, session_id);
    if remaining.is_empty() {
        return None;
    }

    // NOW it is true: there is outstanding rot, and this session has already
    // been told once. This is the one place left in the binary that has
    // something to say and chooses not to say it, which is correct for a
    // maintenance nudge - one that blocked every turn would be routed around
    // within a day - and a guard that stands aside silently can hide a broken
    // gate, so it is counted. Filed under the guard's own name rather
    // than a rule id, because what stands aside is the guard, not one rule.
    if already_nudged {
        record_gate(db_path, session_id, actor, false, "stale-guard", "stop", None);
        return None;
    }

    let reason = stale_guard::block_message(&remaining);
    if let Err(e) = serve::store_dir::update_json(&marker_path, |blocked: &mut HashSet<String>| stale_guard::mark_blocked(blocked, session_id)) {
        serve::trace::point(&format!("stale guard: the once-per-session marker was not written: {e}"));
    }
    let still_stale: HashSet<String> = stale.keys().cloned().collect();
    let record = |held: &mut HashMap<String, stale_guard::Held>| {
        stale_guard::record_holds(held, &remaining, &rule_seqs, &still_stale, session_id)
    };
    if let Err(e) = serve::store_dir::update_json(&held_path, record) {
        serve::trace::point(&format!("stale guard: the holds were not recorded: {e}"));
    }

    Some(HookOutput::block(reason))
}

/// The first shell command of a turn: remember which forbidden-text checks
/// already fail (`serve::turn_violation`), once per turn. Best effort, silent
/// on any failure.
pub(crate) fn turn_violation_snapshot(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    cwd: Option<&Path>,
    folder_project: Option<&str>,
    session_project: Option<&str>,
) {
    if serve::turn_violation::has_snapshot(db_path, session_id) {
        return;
    }
    let Some(root) = project::guard_root(store, cwd, folder_project, session_project) else { return };
    // No snapshot is taken while the rules cannot be read; the guard refuses the call itself then.
    let Ok(items) = serve::turn_violation::rules(db_path, store) else { return };
    serve::turn_violation::snapshot(db_path, session_id, &items, session_project, &root, time::now_unix());
}

/// The turn end's half of `serve::turn_violation`, with the log record for a
/// violation THOR stops holding after the cap (so doctor can count it). Fail
/// open: no store, no root or no snapshot is an empty answer.
pub(crate) fn turn_violation_stop_check(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    cwd: Option<&Path>,
    session_project: Option<&str>,
) -> serve::turn_violation::Found {
    // A turn that ran no shell command has no snapshot: nothing is read or checked.
    // A violation held at an earlier Stop is asked about again at the next one, snapshot or not.
    if !serve::turn_violation::has_snapshot(db_path, session_id) && !serve::turn_violation::has_open_violation(db_path, session_id) {
        return Default::default();
    }
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return Default::default() };
    let folder_project = cwd.and_then(project::resolve_project);
    let Some(root) = project::guard_root(&store, cwd, folder_project.as_deref(), session_project) else { return Default::default() };
    let items = serve::turn_violation::rules(db_path, &store);
    drop(store);
    let items = match items {
        Ok(items) => items,
        // A turn that already ran cannot be taken back, and holding every turn end for a memory
        // that stays unreadable would trap the session: the person is told, once per turn end.
        Err(error) => {
            let say = format!("[THOR] The memory could not be read ({error:#}), so this turn was not checked for text a rule forbids.");
            return serve::turn_violation::Found { say: Some(say), ..Default::default() };
        }
    };
    let found = serve::turn_violation::stop_check(db_path, session_id, &items, session_project, &root);
    for id in &found.stood_aside {
        record_gate(db_path, session_id, actor, false, &format!("turn-violation:{id}"), "stop", None);
    }
    found
}

/// What the Stop says about ignored rules: one short sentence for the person, in the recorded
/// language, and the detail (rule id, file, reason) for the assistant only.
pub(crate) struct IgnoredNotice {
    pub(crate) for_the_person: String,
    pub(crate) for_the_assistant: String,
}

/// The Stop's notice about rules of the reply and capture rulebooks that are ignored (an
/// entry with no reminder, a capture entry with no valid tier): the guard drops such an entry and
/// carries on, so without this line nobody would learn that the rule does nothing. Told once per
/// session; `None` when every rule loads, when this session was told already, or when nothing can
/// be recorded (`no_record`). It never holds the turn: the caller shows the person's sentence
/// beside any other warning and queues the detail for the assistant's next turn
/// (`serve::next_turn`). The list itself is `capture::ignored_rules`.
pub(crate) fn ignored_rules_notice(db_path: &Path, session_id: &str, no_record: bool) -> Option<IgnoredNotice> {
    if no_record {
        return None;
    }
    let ignored = capture::ignored_rules(db_path);
    if ignored.is_empty() {
        return None;
    }
    let marker = thor_core::sidecar::beside(db_path, "ignored-rules-told.json");
    let first_time = serve::store_dir::update_json(&marker, |told: &mut HashSet<String>| told.insert(session_id.to_string()));
    match first_time {
        Ok(true) => Some(IgnoredNotice {
            for_the_person: serve::person_line::line(serve::person_line::Hold::RulesIgnored, serve::plan::reply_language(db_path).as_deref()).to_string(),
            for_the_assistant: ignored.iter().map(capture::IgnoredRule::line).collect::<Vec<_>>().join(" "),
        }),
        Ok(false) => None,
        Err(e) => {
            serve::trace::point(&format!("ignored rules: the once-per-session marker was not written: {e}"));
            None
        }
    }
}
