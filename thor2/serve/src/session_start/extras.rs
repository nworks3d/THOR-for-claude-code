use super::*;

/// How many days back "fired in this project lately" looks, for the ranking of
/// the session start block.
pub const RECENT_FACTS_DAYS: i64 = 14;

/// The ids shown in this project's own sessions in the last `RECENT_FACTS_DAYS`
/// days (`render_within_ranked` puts them first). Empty without a project.
pub fn recent_in_project(db: &std::path::Path, project: Option<&str>, now_unix: i64) -> std::collections::BTreeSet<String> {
    let Some(project) = project else { return Default::default() };
    let from = now_unix - RECENT_FACTS_DAYS * 86_400;
    let sessions = crate::usefulness::sessions_of_project_since(db, project, from);
    crate::volume::shown_in_sessions_since(db, &sessions, from)
}

/// The standing-rules block an interactive session start in `project` would
/// build: the same selection, the same ranking and the same fitting as the
/// hook, so doctor and the session start can never disagree about which rules
/// do not fit. The rules take their room first (`STANDING_BLOCK_LIMIT_BYTES`),
/// so the other lines of a start never change which rules are shown. `None`
/// when no standing rule applies.
pub fn render_for_project(ctx: &DoctorStart, db: &std::path::Path, project: Option<&str>, now_unix: i64) -> Option<Rendered> {
    let (items, _) = split_for_session_start(crate::decay::retain_live(select(&ctx.candidates, project), &ctx.decay), false);
    let recent = recent_in_project(db, project, now_unix);
    render_within_ranked(&items, model::item::standing_limit_for(project), &recent)
}

/// The extra lines of a start that fit next to `rules_len` bytes of standing
/// rules, in their order. The rules took their room first
/// (`STANDING_BLOCK_LIMIT_BYTES`), so the compaction reminder, which must always be shown, always fits in the
/// reserve; in a folder of no project the rules get `NO_PROJECT_STANDING_LIMIT_BYTES`, which also keeps the no-project line's room. THE ORDER WHEN
/// ROOM IS SHORT: the reminder, the no-project line, then every short line that someone must act on (the copy line, the
/// registration notice, open points, a missing program, a copy that does not
/// answer, the folder notices, the no-project line), in the order they come,
/// and last the tools overview, which takes what is left and shrinks to fit
/// (`work_folders::shrink_overview`: fewer tool lines, at the smallest one line).
/// A line that does not fit is left out, and then ONE line says so
/// (`EXTRAS_DROPPED_NOTE`, also in the reserve): nothing is left out silently.
pub fn fit_extras(rules_len: usize, extras: Vec<String>) -> Vec<String> {
    let cost = |line: &String| line.len() + 2;
    let is_overview = |line: &String| line.starts_with(crate::work_folders::OVERVIEW_PREFIX);
    // The two lines that are never left out: the compaction reminder and the
    // no-project line (it has its own reserve, `NO_PROJECT_LINE_MAX_BYTES`).
    let must_show = |line: &String| line == COMPACT_REMINDER || line.starts_with(crate::other_project::NO_PROJECT_PREFIX);
    let room = HOOK_OUTPUT_LIMIT_BYTES.saturating_sub(rules_len);
    let note_cost = model::item::EXTRAS_DROPPED_NOTE.len() + 2;
    for with_note in [false, true] {
        let mut left = room.saturating_sub(if with_note { note_cost } else { 0 });
        left = left.saturating_sub(extras.iter().filter(|e| must_show(e)).map(cost).sum());
        let mut kept: Vec<Option<String>> = vec![None; extras.len()];
        let mut dropped = false;
        for (at, line) in extras.iter().enumerate() {
            if must_show(line) {
                kept[at] = Some(line.clone());
            } else if !is_overview(line) {
                if cost(line) <= left {
                    left -= cost(line);
                    kept[at] = Some(line.clone());
                } else {
                    dropped = true;
                }
            }
        }
        for (at, line) in extras.iter().enumerate().filter(|(_, line)| is_overview(line)) {
            match crate::work_folders::shrink_overview(line, left.saturating_sub(2)) {
                Some(text) => {
                    left -= cost(&text);
                    kept[at] = Some(text);
                }
                None => dropped = true,
            }
        }
        if dropped && !with_note {
            continue;
        }
        let mut out: Vec<String> = kept.into_iter().flatten().collect();
        if dropped {
            out.push(model::item::EXTRAS_DROPPED_NOTE.to_string());
        }
        return out;
    }
    extras
}

/// What doctor reads ONCE per run for every project it measures: the standing
/// rules' candidates and the decay state. Nothing is recorded or started.
pub struct DoctorStart {
    candidates: Vec<LiveItem>,
    decay: crate::decay::DecayContext,
}

impl DoctorStart {
    pub fn load(store: &thor_core::event_store::EventStore, _db: &std::path::Path) -> Self {
        DoctorStart { candidates: crate::live::always_candidates(store), decay: crate::decay::DecayContext::load(store) }
    }
}

/// The one plain line a session start shows when the folder it runs in is a git
/// repository THOR has no memory for yet (no registered working copy for its
/// project), naming the one command that gives it one. `None` for a folder that
/// is not a git repository, a topic folder, and a project whose working copy is
/// registered.
pub fn unregistered_repo_line(
    store: &thor_core::event_store::EventStore,
    cwd: &std::path::Path,
    project: Option<&str>,
    install: &str,
    db: &std::path::Path,
) -> Option<String> {
    let project = project?;
    let top = crate::project::git_root(cwd)?;
    if crate::other_project::is_topic_folder(cwd) || model::store::project_root_for(store, Some(project)).is_some() {
        return None;
    }
    let db = db.display().to_string().replace('\\', "/");
    Some(format!(
        "[THOR] This folder ({}) is a git project that THOR has no memory for yet, so notes about it cannot come back here and its code cannot be searched. Tell the person in one plain sentence and offer to set it up; they only answer yes or no. On yes, run from inside this folder:  \"{install}\" --db \"{db}\"",
        top.display().to_string().replace('\\', "/")
    ))
}

/// What decides which extra lines a session start carries.
pub struct ExtrasFor<'a> {
    /// The payload's `source` ("startup", "resume", "compact", ...).
    pub source: Option<&'a str>,
    pub headless: bool,
    /// A person reads this session (`is_attended`): only then does the record of the setting files move.
    pub attended: bool,
    pub subagent: bool,
    /// Whether a notice shown now is recorded as shown (`serve::notices`).
    pub record: bool,
    /// The store is a read-only copy of another machine's memory.
    pub copy: bool,
    /// Whether a due refresh of a copy is started in the background (the
    /// hook does; doctor only measures).
    pub refresh_copy: bool,
}

/// The extra lines of a session start that are the same for every project on
/// this machine: the copy line, the compaction reminder, a missing program, the
/// work folders and a copy that does not answer. Reading them can touch a
/// network share and the other machine, so doctor builds them ONCE per run.
#[derive(Clone)]
pub struct SharedExtras {
    copy_line: Option<String>,
    reminder: Option<String>,
    missing_program: Option<String>,
    work_folders: Vec<String>,
    replica_down: Option<String>,
    /// The safety copy of the memory is failing (`backup_seen`).
    backup_problem: Option<String>,
    /// The ship to the other machine failed for a reason other than "it does not answer" (`ship_seen`).
    ship_problem: Option<String>,
    /// The setting files edited by hand that differ from the last session start (`serve::mode_files`).
    mode_changes: Vec<String>,
}

/// Build the lines that do not depend on the project.
pub fn shared_extras(db: &std::path::Path, f: &ExtrasFor) -> SharedExtras {
    let now = crate::time::now_unix();
    let copy_line = (f.copy && !f.subagent).then(|| {
        let marker = thor_core::copy_mode::read_marker(db);
        if f.refresh_copy && thor_core::copy_mode::pull_due(&marker, now) {
            thor_core::copy_mode::spawn_pull(db);
        }
        thor_core::copy_mode::session_line_with(&marker, crate::copy_eval::connector_configured(db))
    });
    let work_folders = match f.subagent {
        true => Vec::new(),
        false => crate::work_folders::session_start_lines(
            db,
            now,
            !f.headless,
            f.record,
            crate::work_folders::HOOK_READ_LIMIT,
            &crate::work_folders::READERS,
        )
        .into_lines(),
    };
    let replica_down = (!f.subagent).then(|| crate::replica_reach::down_line(db)).flatten();
    // A receiver that does not answer is named by its own line; a ship that failed for any other
    // reason is named here.
    let ship_problem = (!f.subagent && replica_down.is_none()).then(|| crate::ship_seen::session_line(db, now)).flatten();
    SharedExtras {
        copy_line,
        reminder: compact_reminder(f.source, f.subagent),
        missing_program: (!f.subagent).then(|| crate::missing_programs::session_line(db)).flatten(),
        work_folders,
        replica_down,
        backup_problem: (!f.subagent).then(|| crate::backup_seen::session_line(db, crate::time::now_unix())).flatten(),
        ship_problem,
        // Only a session the owner reads moves the record (`f.record`, never headless).
        mode_changes: match f.subagent {
            true => Vec::new(),
            false => crate::mode_files::session_start_lines(db, f.record && f.attended),
        },
    }
}

/// The extra lines that depend on the project: the registration notice
/// (for seven days after its working copy was registered or moved, at most once
/// a day per project; `project::registration_notice`), the open points, and,
/// for a project that maintains THOR, the THOR-CHANGE points other projects
/// asked for (`thor_changes::session_line`). None reaches a headless session.
pub(crate) fn project_extras(
    store: &thor_core::event_store::EventStore,
    db: &std::path::Path,
    project: Option<&str>,
    f: &ExtrasFor,
) -> ProjectExtras {
    let now = crate::time::now_unix();
    let registration = crate::project::registration_notice(store, project, now)
        .filter(|_| !f.headless && crate::notices::due(db, project.unwrap_or(""), "registration", now, f.record));
    let open_points = (!f.subagent && !f.headless)
        .then(|| open_points_session_start_note(store, project, &|p| crate::notices::due(db, p, "open-points", now, f.record)))
        .flatten();
    let thor_changes =
        (!f.subagent && !f.headless).then(|| project.and_then(|p| crate::thor_changes::session_line(store, db, p))).flatten();
    ProjectExtras { registration, open_points, thor_changes }
}

/// What `project_extras` builds.
pub(crate) struct ProjectExtras {
    registration: Option<String>,
    open_points: Option<String>,
    thor_changes: Option<String>,
}

/// Every line a session start carries besides the standing rules, in the order
/// they follow them: the copy line, the compaction reminder, the registration
/// notice, the open points, a missing program, the work folders and a copy that
/// does not answer. The hook subtracts their size from the rules' room, and
/// doctor does the same through the same two builders, so doctor reports what
/// a real start hides.
pub fn start_extras(
    store: &thor_core::event_store::EventStore,
    db: &std::path::Path,
    project: Option<&str>,
    f: &ExtrasFor,
) -> Vec<String> {
    assemble_extras(shared_extras(db, f), project_extras(store, db, project, f))
}

pub(crate) fn assemble_extras(shared: SharedExtras, project: ProjectExtras) -> Vec<String> {
    [shared.copy_line, shared.reminder, project.registration, project.open_points, project.thor_changes, shared.missing_program, shared.replica_down, shared.ship_problem, shared.backup_problem]
        .into_iter()
        .flatten()
        .chain(shared.work_folders)
        .chain(shared.mode_changes)
        .collect()
}

/// This project's own open points (`model::store::open_points`), as ONE line
/// at `SessionStart`: how many there are, and that they are the owner's
/// Field test 3: the list of them - THOR's own, legacy
/// ones that "settle nothing", and a stale text that still said "the owner
/// decides" - was put in front of every agent at every start, and an agent can
/// do nothing about any of them. Their texts are no longer injected; `doctor`
/// and `lookup` have them. `None` when the project has none open.
///
/// OVER THE OWNER'S BUDGET: when more of THOR's own points of
/// the project wait on the owner (`model::store::owner_queue`) than
/// `model::store::OPEN_POINTS_OWNER_BUDGET`, the line is preceded by the
/// banner that says so. Nothing is refused over it. The call site never
/// shows this to a subagent.
pub(crate) fn open_points_session_start_note(store: &thor_core::event_store::EventStore, project: Option<&str>, line_is_due: &dyn Fn(&str) -> bool) -> Option<String> {
    let points = match model::store::open_points(store, project) {
        Ok(points) => points,
        Err(error) => return Some(format!("[THOR] open points could not be read: {error}")),
    };
    if points.is_empty() {
        return None;
    }
    let queue = match project.map(|p| model::store::owner_queue(store, p)).transpose() {
        Ok(queue) => queue.unwrap_or_default(),
        Err(error) => return Some(format!("[THOR] the owner queue could not be read: {error}")),
    };
    let mut lines: Vec<String> = project.and_then(|p| model::store::owner_queue_banner(p, queue.len())).into_iter().collect();
    // The count line is shown once a day per project (`serve::notices`); the
    // banner above it, when the owner's budget is over, is shown every time.
    if line_is_due(project.unwrap_or("")) {
        lines.push(format!(
            "[THOR] {} open point(s) in this project are the owner's to read, not a task for this session (doctor lists them).",
            points.len()
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}
