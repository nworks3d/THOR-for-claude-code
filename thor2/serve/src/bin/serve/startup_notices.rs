use super::*;

/// Resolve "the current project" from the process' own working directory,
/// through the one place that does this (`project::resolve_project`). A
/// working directory that cannot even be read degrades to `None` (global
/// only) rather than erroring - this is a human-facing preview command, but
/// "what project am I in" is exactly the kind of read that should never
/// block on an unusual environment.
pub(crate) fn current_project_from_cwd() -> Option<String> {
    std::env::current_dir().ok().and_then(|dir| project::resolve_project(&dir))
}

// --------------------------------------------------------------------- hook

/// The binary named `name` sitting next to this one, with the platform's own
/// executable suffix: nothing in this deployment is on PATH, so a message that names a bare
/// command someone could type is not runnable without it.
pub(crate) fn sibling(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// The one line to say instead of an evaluation ask or hold when this
/// session's tool server is older than the installed one.
/// The installed tool server is the `mcp` program beside this checker.
pub(crate) fn stale_tool_server_line(session_id: &str, db_path: &Path) -> Option<String> {
    tool_server_gap(session_id, db_path).filter(|gap| !gap.counts).map(|gap| gap.line)
}

/// The informational line for a session whose tool server is an older BUILD than the
/// installed one but files and is checked the same way (its report counts): said once,
/// never a reason to skip or hold an evaluation.
pub(crate) fn tool_server_info_line(session_id: &str, db_path: &Path) -> Option<String> {
    tool_server_gap(session_id, db_path).filter(|gap| gap.counts).map(|gap| gap.line)
}

/// The installed tool server whose build date the session's own tool server is compared with: the
/// `mcp` program beside this checker.
fn installed_tool_server() -> Option<PathBuf> {
    #[cfg(feature = "test-support")]
    if let Some(stand_in) = std::env::var_os(serve::eval_filing::TEST_TOOL_SERVER_ENV) {
        return Some(PathBuf::from(stand_in));
    }
    sibling("mcp")
}

pub(crate) fn tool_server_gap(session_id: &str, db_path: &Path) -> Option<serve::eval_filing::ServerGap> {
    let mcp = installed_tool_server();
    serve::eval_filing::tool_server_stale(session_id, serve::claude_dirs::projects_dir().as_deref(), mcp.as_deref(), Some(db_path))
}

/// What the evaluation routine (the typed command, the skill call) answers in
/// a session whose tool server is older than the installed one: nothing is
/// started, because the report filed from here would be refused up front.
pub(crate) fn not_started_in_a_stale_session(stale_line: &str) -> String {
    format!("[THOR] No evaluation was started in this session. {stale_line}")
}

/// One line for the owner when this project's memory has quietly rotted,
/// or nothing at all.
///
/// Counts two things against the checkout this session started in: anchors
/// that resolve to no file (those facts fire NOWHERE) and checks that now
/// come out FALSE. Both accumulate while nobody is writing, which is
/// exactly when no gate is watching.
///
/// The scan runs once a day PER PROJECT, however it ends: `DECAY_NOTICE_FILE` beside the store
/// holds the day of each project's last scan, written after it, so a healthy project is not
/// scanned at every session start either and another project's scan never silences this one.
///
/// What comes back is the text for the ASSISTANT (the counts and the repair steps with the doctor
/// command): the person's own line is `decay_output`'s.
///
/// Silent on every failure: no checkout, no git root, an unreadable stamp, a check that cannot
/// run - all of it means no notice, never a guess and never an error on this channel.
pub(crate) fn decay_notice(store: &EventStore, db: &Path, cwd: Option<&Path>) -> Option<String> {
    let cwd = cwd?;
    let root = project::git_root(cwd).or_else(|| project::plain_root(cwd))?;
    let project = project::resolve_project(&root)?;

    let stamp = thor_core::sidecar::beside(db, DECAY_NOTICE_FILE);
    let today = time::now_iso8601().get(..10)?.to_string();
    let scanned_today = |days: &mut std::collections::BTreeMap<String, String>| days.get(&project) == Some(&today);
    if serve::store_dir::update_json(&stamp, scanned_today).unwrap_or(false) {
        return None;
    }

    let (mut dead, mut failing) = (0usize, 0usize);
    let mut found: Vec<absent_guard::StaleFinding> = Vec::new();
    // Every item whose check this pass actually RAN. That is the set whose
    // recovery this scan is entitled to record - see `record_stale` for
    // the day a healed proof went on being reported as broken.
    let mut scanned_ids: Vec<String> = Vec::new();
    // The start block already told the person the memory could not be read; this scan waits.
    let Ok(live) = serve::live::live_items(store) else { return None };
    for li in live.iter().filter(|li| li.item.kind.can_fire()) {
        if li.item.project.as_deref() != Some(project.as_str()) {
            continue;
        }
        // An anchor on something DELIBERATELY absent (a gitignored secrets
        // file) is not decay: it is there so the rule fires the moment that
        // file appears. Doctor's decay line skips these the same way; without
        // this the two lines disagreed on every such item.
        if li.item.tags.iter().any(|t| t == model::store::DELIBERATE_ANCHOR_TAG) {
            continue;
        }
        for binding in &li.item.bindings {
            // Path AND Dir, as doctor's decay line counts them: a fact anchored
            // to a directory that is gone fires nowhere, like one anchored to a
            // deleted file.
            if let model::item::Binding::Target {
                kind: model::item::TargetKind::Path | model::item::TargetKind::Dir,
                value,
            } = binding
            {
                if model::checkout::is_absolute_path(value) {
                    continue;
                }
                if !root.join(value.replace('\\', "/")).exists() {
                    dead += 1;
                }
            }
        }
        if let Some(check) = li.item.check.as_ref() {
            let outcome = model::check::run(check, &root);
            if outcome != model::check::Outcome::CannotRun {
                scanned_ids.push(li.id.clone());
            }
            if outcome == model::check::Outcome::Fails {
                failing += 1;
                // A proof that RAN and came out false is the strongest thing
                // this system can say about a stored fact: it is provably out
                // of date. Recording it here is what makes the difference
                // between telling somebody and asking them.
                found.push(absent_guard::StaleFinding {
                    id: li.id.clone(),
                    outcome: absent_guard::StaleOutcome::Failed,
                    check: absent_guard::plain_check(check),
                    file: root.display().to_string(),
                });
            }
        }
    }
    // Clear first, and BEFORE the early return below: a scan that finds
    // everything healthy is exactly the scan that has something to retract.
    pre_tool_guard::fold_into_stale_sidecar(store, db, &found, &scanned_ids);
    let stamped = serve::store_dir::update_json(&stamp, |days: &mut std::collections::BTreeMap<String, String>| {
        days.insert(project.clone(), today.clone());
    });
    if dead == 0 && failing == 0 {
        return None;
    }
    // A stamp that cannot be written would repeat this notice at every start.
    stamped.ok()?;
    let doctor = sibling("doctor").unwrap_or_else(|| PathBuf::from("doctor"));
    let checkouts = root.parent().unwrap_or(&root);
    Some(format!(
        "[THOR] Some of what THOR remembers may be out of date. {project}: {dead} note(s) point at a file that has moved or gone, and {failing} no longer match the files. Nothing is broken. The person was told in one plain sentence that you tidy it yourself and that nothing is needed from them, so never ask them: do it once their current request is done. Run `\"{}\" --db \"{}\" --checkouts \"{}\"` to see each one on the decay line, then repair per id with revise when the file moved or retract when the fact went with it. That report counts EVERY project under the checkouts directory, so its numbers are larger than this line's, which counts only {project}.",
        doctor.display(), db.display(), checkouts.display()
    ))
}

/// The state file of the once-a-day scan: the day of each project's last scan.
pub(crate) const DECAY_NOTICE_FILE: &str = "decay-notice.json";

/// The SessionStart output of `decay_notice`: the person gets ONE short sentence in the
/// recorded language, with no command and no path; the assistant gets the whole text.
pub(crate) fn decay_output(event_name: String, block: String, for_assistant: Option<String>, language: Option<&str>) -> HookOutput {
    match for_assistant {
        Some(text) => HookOutput::ContextWithNotice {
            event_name,
            block: format!("{block}

{text}"),
            notice: serve::person_line::line(serve::person_line::Hold::NotesDecayed, language).to_string(),
            verdicts: Vec::new(),
        },
        None => HookOutput::Context { event_name, block, verdicts: Vec::new() },
    }
}
