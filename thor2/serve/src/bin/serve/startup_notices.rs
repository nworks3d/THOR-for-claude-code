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

/// Everything the hook channel does that could possibly fail, collapsed to
/// "nothing to say" on any of it: a bad payload, a missing/corrupt store, or
/// nothing matching. Never panics by design, but see `cmd_hook` for the
/// belt-and-braces around a panic anyway.
///
/// This is the ONE real production delivery boundary for surfaces 1, 2 and
/// 3 (CONTRACT.md: "elke levering aan oppervlak 1, 2 of 3 legt vast dat het
/// item gevuurd heeft") - every branch below that returns a block also
/// records delivery for exactly the ids shown, via the same
/// `deliver::record_delivery` call. `check`/`why`/`Prompt`/`SessionStart`
/// (the human-facing preview commands) call the identical selection
/// functions but never this one, so a dry run never inflates "how often did
/// this actually fire".
/// What a hook run produces. THREE shapes, because the Response Guard's own
/// two verdicts each speak a different language from the injection surfaces,
/// and from each other: the surfaces hand the model `additionalContext`, a
/// BLOCK hands it a `decision`, and a WARN hands the
/// OWNER a top-level `systemMessage` and the model an `additionalContext`,
/// both carrying the same text, never a `decision` - see `Warn`'s own doc
/// comment below for what Claude Code's own hooks documentation confirms
/// about this shape, and the one question it still leaves open.
/// One line for the owner when this project's memory has quietly rotted,
/// or nothing at all.
///
/// Counts two things against the checkout this session started in: anchors
/// that resolve to no file (those facts fire NOWHERE) and checks that now
/// come out FALSE. Both accumulate while nobody is writing, which is
/// exactly when no gate is watching.
///
/// Debounced to once a day through a stamp file beside the store, for the
/// same reason the backup hook debounces: a line that appears every single
/// session stops being read by the third one.
///
/// SILENT ON EVERY FAILURE, per R5's read-and-inject policy: no checkout, no
/// git root, an unreadable stamp, a check that cannot run - all of it means
/// no notice, never a guess and never an error on this channel.
/// The binary named `name` sitting next to this one, with the platform's own
/// executable suffix. Mirrors `ops::install`'s own `sibling` helper: nothing
/// in this deployment is ever on PATH, so a message that names a bare
/// command someone could type is not actually runnable without this.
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

pub(crate) fn tool_server_gap(session_id: &str, db_path: &Path) -> Option<serve::eval_filing::ServerGap> {
    let mcp = sibling("mcp");
    serve::eval_filing::tool_server_stale(session_id, serve::claude_dirs::projects_dir().as_deref(), mcp.as_deref(), Some(db_path))
}

/// What the evaluation routine (the typed command, the skill call) answers in
/// a session whose tool server is older than the installed one: nothing is
/// started, because the report filed from here would be refused up front.
pub(crate) fn not_started_in_a_stale_session(stale_line: &str) -> String {
    format!("[THOR] No evaluation was started in this session. {stale_line}")
}

pub(crate) fn decay_notice(store: &EventStore, db: &Path, cwd: Option<&Path>) -> Option<String> {
    let cwd = cwd?;
    let root = project::git_root(cwd).or_else(|| project::plain_root(cwd))?;
    let project = project::resolve_project(&root)?;

    let stamp = db.with_file_name("decay-notice.stamp");
    let today = time::now_iso8601().get(..10)?.to_string();
    if std::fs::read_to_string(&stamp).ok().map(|s| s.trim().to_string()) == Some(today.clone()) {
        return None;
    }

    let (mut dead, mut failing) = (0usize, 0usize);
    let mut found: Vec<absent_guard::StaleFinding> = Vec::new();
    // Every item whose check this pass actually RAN. That is the set whose
    // recovery this scan is entitled to record - see `record_stale_text` for
    // the day a healed proof went on being reported as broken.
    let mut scanned_ids: Vec<String> = Vec::new();
    for li in serve::live::live_items(store).iter().filter(|li| li.item.kind.can_fire()) {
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
                if value.contains(':') || value.starts_with('/') || value.starts_with("\\\\") {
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
                    check: format!("{check:?}"),
                    file: root.display().to_string(),
                });
            }
        }
    }
    // Clear first, and BEFORE the early return below: a scan that finds
    // everything healthy is exactly the scan that has something to retract.
    if let Ok(next_seq) = store.get_next_seq() {
        let stale_path = absent_guard::default_stale_path(db);
        let existing = std::fs::read_to_string(&stale_path).ok();
        if let Some(text) = absent_guard::record_stale_text(
            existing.as_deref(),
            &found,
            &scanned_ids,
            next_seq.saturating_sub(1),
        ) {
            let _ = serve::store_dir::write(&stale_path, text);
        }
    }
    if dead == 0 && failing == 0 {
        return None;
    }

    // WHY THIS WRITES INTO THE SAME SIDECAR THE FILE GUARD USES. Until now
    // this scan was a dead end: it is the only thing that looks at EVERY
    // fact of a project, including the ones whose file nobody touched, and
    // all it did was print a count. The two Stop-time guards that actually
    // make somebody act only ever saw what was written during the turn. So
    // the mechanism that finds the rot could not ask, and the mechanisms
    // that ask could not see it - which is exactly why a session only ever
    // worked on staleness when the owner brought it up himself.
    //
    // Handing the findings to `absent_guard`'s staleness sidecar closes that
    // without inventing a second loop: `serve::stale_guard` already reads it
    // at Stop, already asks about one at a time, and already treats an item
    // as settled once it has been revised or retracted. Only FAILING proofs
    // go in - a dead anchor means a fact fires nowhere, which is bad but is
    // not evidence that it is wrong, and some of them are dead on purpose.

    let _ = serve::store_dir::write(&stamp, &today);
    let doctor = sibling("doctor").unwrap_or_else(|| PathBuf::from("doctor"));
    let checkouts = root.parent().unwrap_or(&root);
    Some(format!(
        "[THOR] Some of what THOR remembers may be out of date. {project}: {dead} note(s) point at a file that has moved or gone, and {failing} no longer match the files. Nothing is broken; just ask your assistant to tidy the memory. (For your assistant: run `\"{}\" --db \"{}\" --checkouts \"{}\"` to see each one on the decay line, then repair per id with revise when the file moved or retract when the fact went with it. That report counts EVERY project under the checkouts directory, so its numbers are larger than this line's, which counts only {project}.)",
        doctor.display(), db.display(), checkouts.display()
    ))
}
