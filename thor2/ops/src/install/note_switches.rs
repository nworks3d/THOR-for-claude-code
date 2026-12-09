use super::*;

/// What `set_changelog_flow` did to one flow note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowNoteChange {
    /// Stored for the first time.
    Stored,
    /// Rewritten from the old starter text to the flow text.
    Refreshed,
    /// Already as it should be: nothing written.
    AlreadyThere,
    /// Left as the owner has it (changed by hand, or retracted on purpose).
    LeftAlone(String),
    /// The gate or the store said no.
    Refused(String),
}

/// `install --set-changelog-flow on|off`, run from inside a project: record the
/// answer of `project` beside the store (`serve::changelog_flow`). On `on` the
/// flow notes are also made sure of in an existing memory: a missing one is
/// stored, and the commit note is rewritten only when it still carries the old
/// starter text. Every write goes through the same gate as any other note, and
/// a second run changes nothing. `off` writes the answer only: the notes stay in
/// the memory and are hidden in that project.
pub fn set_changelog_flow(db: &Path, project: &str, on: bool) -> anyhow::Result<(serve::changelog_flow::Change, Vec<(String, FlowNoteChange)>)> {
    use model::store::{declare, revise, show, ReadError};
    let change = serve::changelog_flow::set(db, project, on).map_err(|e| anyhow::anyhow!(e))?;
    let mut out = Vec::new();
    if !on {
        return Ok((change, out));
    }
    let mut store = EventStore::open_existing(db)?;
    for item in std::iter::once(changelog_commit_note()).chain(changelog_flow_notes()) {
        let id = item.id.clone();
        let outcome = match show(&store, &id) {
            Ok(live) if live.text == item.text => FlowNoteChange::AlreadyThere,
            Ok(live) if live.text == OLD_CHANGELOG_COMMIT_TEXT => {
                let mut updated = live.clone();
                updated.text = item.text.clone();
                updated.falsifier = item.falsifier.clone();
                for tag in &item.tags {
                    if !updated.tags.contains(tag) {
                        updated.tags.push(tag.clone());
                    }
                }
                match revise(&mut store, "install", "install", installer(), &live, &updated) {
                    Ok(_) => FlowNoteChange::Refreshed,
                    Err(e) => FlowNoteChange::Refused(e.to_string()),
                }
            }
            Ok(_) => FlowNoteChange::LeftAlone("its text differs from the one this build stores".to_string()),
            Err(ReadError::NotFound(_)) => match declare(&mut store, "install", "install", installer(), &item) {
                Ok(_) => FlowNoteChange::Stored,
                Err(e) => FlowNoteChange::Refused(e.to_string()),
            },
            Err(ReadError::Retracted(_)) => FlowNoteChange::LeftAlone("it was retracted on purpose".to_string()),
            Err(e) => FlowNoteChange::Refused(e.to_string()),
        };
        out.push((id, outcome));
    }
    Ok((change, out))
}

/// The two notes that make up helper-agent mode (first-session item 6). They
/// are NOT in `workflow_starter_pack`: the mode is on in a new memory and the
/// user switches it off with `install --set-helpers off`; `on` stores exactly
/// these (`set_helpers`). Bound to the Agent tool, so they arrive right before
/// a helper is spawned. A command place holds four notes at most, so these stay
/// two and leave room for the owner's own. The ids are listed in
/// `questionnaire::HELPER_MODE_NOTES` (a test holds the two together).
pub fn helper_mode_notes() -> Vec<model::item::Item> {
    use model::item::{Binding, TargetKind};
    let agent = || vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
    vec![
        starter_note(
            "orchestrator-mode-saves-quota",
            "Strongest model answers, judges, checks; cheaper helpers work, ONE per task, never a bundle. Chat stays free. Not for: questions, jobs of seconds, work needing this chat or quick back-and-forth, checking helper results. Targeted tests, one full run last. Release: one push, tested, nothing after.",
            "Doing all the work in the strongest model uses no more quota than letting cheaper helper agents do it.",
            agent(),
        ),
        starter_note(
            "an-agent-brief-stands-alone",
            "Helper starts blank: goal, ABSOLUTE folder, files it may touch, SUMMARY (not a read-first list), one narrow task, SHORT report. Same subject later: SAME helper, new full brief. Long job: it runs it, time limit, log, no stopping. Check every 20-30 min, 3 times, then judge dead by last activity.",
            "An agent given a brief with no working folder or limits is found to behave the same as one given a complete brief.",
            // Pinned as well: bound to Agent alone it would arrive at the
            // first Agent call, after the brief was already written.
            vec![agent().remove(0), Binding::Always],
        ),
    ]
}

/// The three notes of the starting set that are also about helper assistants
/// (`questionnaire::HELPER_CONTRACT_NOTES`). They are seeded with the rest of
/// the set; `set_helpers` switches them together with the two above.
pub fn helper_contract_notes() -> Vec<model::item::Item> {
    working_contract().into_iter().filter(|n| crate::questionnaire::HELPER_CONTRACT_NOTES.contains(&n.id.as_str())).collect()
}

/// What `set_helpers` did to one of the five helper notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperChange {
    /// Stored for the first time.
    Stored,
    /// Stored again after an earlier `off` retracted it (see `set_helpers`).
    Restored,
    /// Retracted.
    Retracted,
    /// `on`, and the note was live already: nothing written.
    AlreadyOn,
    /// `off`, and the note was not live (never stored, or retracted): nothing written.
    AlreadyOff,
    /// The gate or the store said no; nothing was changed for this note.
    Refused(String),
}

/// The retraction reason `set_helpers(off)` records.
pub const HELPERS_OFF_REASON: &str = "The owner switched helper-agent mode off (install --set-helpers off); install --set-helpers on stores it again.";

/// `install --set-helpers on|off`: switch helper-agent mode (first-session
/// item 6) by storing or retracting its five notes (`helper_mode_notes` and
/// `helper_contract_notes`) and nothing else. Both directions are idempotent: a second `on` or `off` writes
/// nothing.
///
/// `on` goes through the same gate as any other write (`model::store::declare`),
/// so a refusal (for example a command place already full of the owner's own
/// notes) is reported per note, never worked around.
///
/// `on` after an `off` creates the note again in the installer's own name (the
/// gate judges it as new). That create is chained on the retraction, so the id
/// is live again with ONE head and the log keeps the whole story (created,
/// retracted, created); `history` walks it, and a later `off` retracts it as
/// before. Only an id that was already diverged also gets a resolve.
pub fn set_helpers(db: &Path, on: bool) -> anyhow::Result<Vec<(String, HelperChange)>> {
    let items: Vec<_> = helper_mode_notes().into_iter().chain(helper_contract_notes()).collect();
    switch_notes(db, &items, on, HELPERS_OFF_REASON, false)
}

/// The retraction reason `set_starter_rules(off)` records.
pub const STARTER_RULES_OFF_REASON: &str = "The owner switched the starter work rules off (install --set-starter-rules off); install --set-starter-rules on stores them again.";

/// The notes of the starting set that are plain work and honesty habits, not
/// something THOR needs to work: they are pinned at every session start, so
/// they are the weight a person who refuses all work rules would still carry.
/// `install --set-starter-rules off` retracts them with the moment-bound pack.
pub const STARTER_HABIT_CONTRACT_NOTES: &[&str] = &[
    "say-what-actually-happened",
    "never-fabricate-a-measured-value",
    "count-coverage-never-claim-it",
    "verify-against-the-real-source",
    "never-verify-with-the-changed-mechanism",
    "never-block-a-turn-on-a-notification",
    "reason-every-fix-for-a-new-user",
];

/// What `install --set-starter-rules` switches: the work-habit notes of the
/// workflow pack, and the seven pinned habit notes of the starting set
/// (`STARTER_HABIT_CONTRACT_NOTES`).
///
/// NEVER SWITCHED: the notes THOR itself needs (the rest of the starting set:
/// how to write a note that comes back, the two memories, the refusal and the
/// proof notes, how to treat a served fact; and the setup notes), the helper
/// notes (their own switch, `--set-helpers`), the changelog notes (their own
/// switch, `--set-changelog-flow`), and the two notes that carry the
/// subject-folder offer (`files-go-in-the-folder-of-their-subject` and
/// `off-topic-work-gets-its-own-session`), which are how a new person gets a
/// folder of their own.
pub fn starter_rule_notes() -> Vec<model::item::Item> {
    let pack = workflow_starter_pack().into_iter().filter(|n| {
        n.id != FILES_IN_SUBJECT_FOLDER_NOTE_ID
            && n.id != OFF_TOPIC_NOTE_ID
            && !n.tags.iter().any(|t| t == serve::changelog_flow::TAG)
    });
    let habits = working_contract().into_iter().filter(|n| STARTER_HABIT_CONTRACT_NOTES.contains(&n.id.as_str()));
    pack.chain(habits).collect()
}

/// `install --set-starter-rules on|off`: store or retract the starter work
/// rules (`starter_rule_notes`) and nothing else. Both directions are
/// idempotent. `off` is the owner's own switch, so a note whose refusing check
/// bites (the two Windows notes about hidden console windows) goes with it in
/// one call, as on the owner's own words.
pub fn set_starter_rules(db: &Path, on: bool) -> anyhow::Result<Vec<(String, HelperChange)>> {
    switch_notes(db, &starter_rule_notes(), on, STARTER_RULES_OFF_REASON, true)
}

/// Store (`on`) or retract (`off`) `items` by id, in the installer's own name,
/// and report what happened to each. Shared by the helper switch and the
/// starter-rules switch; see `set_helpers` for how a retracted id comes back.
pub(crate) fn switch_notes(
    db: &Path,
    items: &[model::item::Item],
    on: bool,
    off_reason: &str,
    owner_words: bool,
) -> anyhow::Result<Vec<(String, HelperChange)>> {
    use model::store::{declare, resolve, retract, retract_on_owner_words, show, ReadError};
    let mut store = EventStore::open_existing(db)?;
    let mut out = Vec::new();
    for item in items {
        let id = item.id.clone();
        let state = show(&store, &id);
        let change = match (on, state) {
            (true, Ok(_)) => HelperChange::AlreadyOn,
            (true, Err(ReadError::NotFound(_))) => match declare(&mut store, "install", "install", installer(), item) {
                Ok(_) => HelperChange::Stored,
                Err(e) => HelperChange::Refused(e.to_string()),
            },
            (true, Err(ReadError::Retracted(_))) => match declare(&mut store, "install", "install", installer(), item) {
                Ok(created) => {
                    let events = store.get_events_by_entity(&id)?;
                    let heads = thor_core::cas::compute_head_sets(&events);
                    let discard: Vec<String> = heads
                        .get(&id)
                        .map(|set| set.heads.iter().filter(|h| **h != created.this_hash).cloned().collect())
                        .unwrap_or_default();
                    // The new create is chained on the retraction, so normally
                    // nothing is left to discard; only an id that was already
                    // diverged before needs the resolve.
                    if discard.is_empty() {
                        HelperChange::Restored
                    } else {
                        match resolve(&mut store, "install", "install", installer(), &id, &created.this_hash, &discard, None) {
                            Ok(_) => HelperChange::Restored,
                            Err(e) => HelperChange::Refused(format!("stored the note again but could not settle its old retraction: {e}")),
                        }
                    }
                }
                Err(e) => HelperChange::Refused(e.to_string()),
            },
            (true, Err(e)) => HelperChange::Refused(e.to_string()),
            (false, Ok(_)) => {
                let done = if owner_words {
                    retract_on_owner_words(&mut store, "install", "install", installer(), &id, off_reason, None)
                } else {
                    retract(&mut store, "install", "install", installer(), &id, off_reason, None)
                };
                match done {
                    Ok(_) => HelperChange::Retracted,
                    Err(e) => HelperChange::Refused(e.to_string()),
                }
            }
            (false, Err(ReadError::NotFound(_) | ReadError::Retracted(_))) => HelperChange::AlreadyOff,
            (false, Err(e)) => HelperChange::Refused(e.to_string()),
        };
        out.push((id, change));
    }
    Ok(out)
}
