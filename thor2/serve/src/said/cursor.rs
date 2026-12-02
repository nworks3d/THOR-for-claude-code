use super::*;

/// Where a started but unfinished read keeps its progress, beside the store.
pub fn progress_path(db: &Path, project: &str) -> PathBuf {
    let key: String = cursor_key(project).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    thor_core::sidecar::beside(db, format!("evaluation-said-progress-{key}.json"))
}

#[cfg(test)]
thread_local! {
    pub static TIME_BOX_OVERRIDE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn time_box() -> Duration {
    #[cfg(test)]
    if let Some(d) = TIME_BOX_OVERRIDE.with(|c| c.get()) {
        return d;
    }
    TIME_BOX
}

// ------------------------------------------------------------ printing

pub(crate) fn render_line(said: &Said) -> String {
    format!("[{}] {}", date_of_ms(said.at_ms), said.text)
}

/// How many of `list` the print shows (oldest first, at least one when there
/// is one) and the time of the last of them in milliseconds (0 for none).
pub fn plan(list: &[Said]) -> (usize, i64) {
    let mut used = 0;
    let mut shown = 0;
    for said in list {
        used += render_line(said).chars().count() + 1;
        if shown > 0 && used > PRINT_CAP_CHARS - PRINT_RESERVE_CHARS {
            break;
        }
        shown += 1;
    }
    (shown, list.get(shown.wrapping_sub(1)).map_or(0, |s| s.at_ms))
}

/// The text `serve said` prints for `list`: a heading, the messages shown,
/// oldest first, one line each with its date, and - when some do not fit - a
/// last line with how many newer messages wait for the next evaluation.
pub fn render(project: &str, list: &[Said]) -> String {
    let (shown, _) = plan(list);
    let mut out = format!(
        "What the owner typed in '{project}' since the previous evaluation, oldest first ({} message(s) on the list, {shown} printed). \
         Read them all. For every message that says how the owner wants something done in a way that should still hold in a \
         later conversation, look it up first and then store it or correct the note that holds it.\n",
        list.len()
    );
    for said in &list[..shown] {
        out.push_str(&render_line(said));
        out.push('\n');
    }
    if shown < list.len() {
        out.push_str(&format!("{} newer message(s) wait for the next evaluation.\n", list.len() - shown));
    }
    out
}

// -------------------------------------------------------------- cursor

/// The small state file beside the store that holds each project's cursor.
pub fn cursor_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "evaluation-said-cursors.json")
}

pub(crate) fn cursor_key(project: &str) -> String {
    crate::project::project_match_key(project)
}

pub(crate) fn read_cursors(db: &Path) -> BTreeMap<String, i64> {
    std::fs::read_to_string(cursor_path(db)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The project's cursor in milliseconds, when it has one.
pub fn cursor_of(db: &Path, project: &str) -> Option<i64> {
    read_cursors(db).get(&cursor_key(project)).copied()
}

/// Move the project's cursor forward to `through_ms` (never back).
pub fn advance_cursor(db: &Path, project: &str, through_ms: i64) {
    if through_ms <= 0 {
        return;
    }
    let mut cursors = read_cursors(db);
    let entry = cursors.entry(cursor_key(project)).or_insert(0);
    if *entry >= through_ms {
        return;
    }
    *entry = through_ms;
    let path = cursor_path(db);
    if let Ok(text) = serde_json::to_string_pretty(&cursors) {
        let _ = crate::store_dir::write(&path, text);
    }
}

/// Move the cursor of the evaluation that `record` (a validation that counts)
/// is about, to the last message its list printed.
pub fn advance_for_valid(store: &EventStore, record: &model::store::EvaluationValidation) {
    let (Some(project), Some(started)) = (record.project.as_deref(), record.started_seq) else { return };
    let Some(db) = store.path() else { return };
    let start = model::store::evaluation_starts_of_session(store, &record.session)
        .into_iter()
        .filter(|s| s.frozen.project == project && s.frozen.started_seq == started)
        .max_by_key(|s| s.seq);
    if let Some(said) = start.and_then(|s| s.frozen.said) {
        advance_cursor(&db, project, said.through_ms);
    }
}

// -------------------------------------------------------------- freezing

/// What the evaluation of `project` starting at `now` (unix seconds) freezes:
/// the window and the counts. `None` when the list is empty and every
/// transcript could be read: such an evaluation asks nothing about it.
/// `Err(Pending)` when reading took longer than the time box: the progress is
/// saved, nothing is frozen and the next call goes on from there.
pub fn freeze(db: &Path, root: Option<&Path>, project: &str, now: i64) -> Result<Option<SaidFrozen>, Pending> {
    freeze_within(db, root, project, now, time_box())
}

/// `freeze`, reading for at most `box_` (never more than the usual time box).
pub fn freeze_within(db: &Path, root: Option<&Path>, project: &str, now: i64, box_: Duration) -> Result<Option<SaidFrozen>, Pending> {
    let until_ms = now * 1000;
    let since_ms = cursor_of(db, project).unwrap_or(until_ms - FIRST_WINDOW_DAYS * 86_400_000);
    let collected = match root {
        Some(root) => collect_boxed(db, root, project, since_ms, until_ms, Some(box_.min(time_box())))?,
        None => Collected::default(),
    };
    if collected.list.is_empty() && collected.unreadable == 0 {
        return Ok(None);
    }
    let (shown, through_ms) = plan(&collected.list);
    Ok(Some(SaidFrozen {
        since_ms,
        until_ms,
        total: collected.list.len(),
        shown,
        through_ms,
        unreadable: collected.unreadable,
        command: model::store::said_command_for(Some(db), project),
    }))
}

/// Reading the owner's messages is not finished; the next Stop goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending;

/// `collect_resumable` under `box_` (none: no limit), with the progress kept in
/// the sidecar beside the store between calls. A sidecar that cannot be read or
/// written never stops the list: the read then runs to the end.
pub(crate) fn collect_boxed(db: &Path, root: &Path, project: &str, since_ms: i64, until_ms: i64, box_: Option<Duration>) -> Result<Collected, Pending> {
    let path = progress_path(db, project);
    let mut progress = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Progress>(&text).ok())
        .unwrap_or_default();
    let deadline = box_.map(|b| Instant::now() + b);
    if let Some(collected) = collect_resumable(root, project, since_ms, until_ms, deadline, &mut progress) {
        let _ = std::fs::remove_file(&path);
        return Ok(collected);
    }
    let saved = serde_json::to_string(&progress).ok().is_some_and(|text| {
        !crate::store_dir::is_held(&path) && crate::store_dir::write(&path, text).is_ok()
    });
    if saved {
        return Err(Pending);
    }
    let collected = collect_resumable(root, project, since_ms, until_ms, None, &mut progress).expect("no deadline, so it finishes");
    Ok(collected)
}

/// What `serve said --project <project>` prints: the list of the newest open
/// evaluation of `project` that froze one, read again inside the frozen window.
pub fn print_for(store: &EventStore, root: Option<&Path>, project: &str) -> Result<String, String> {
    let now = crate::time::now_unix();
    let start = model::store::open_evaluation_starts_of_project(store, project, now)
        .into_iter()
        .filter(|s| s.frozen.said.is_some())
        .max_by_key(|s| s.seq);
    let Some(start) = start else {
        return Err(format!(
            "no open evaluation of '{project}' holds a list of what the owner said: either none is open, or nothing was typed \
             since the previous one"
        ));
    };
    let said = start.frozen.said.as_ref().expect("filtered above");
    let Some(root) = root else { return Err("could not find the folder with the session transcripts".to_string()) };
    let collected = collect_in(root, project, said.since_ms, said.until_ms);
    Ok(render(project, &collected.list))
}

// ------------------------------------------------------------- evidence
