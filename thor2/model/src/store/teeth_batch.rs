use super::*;

/// How many rules that need a fix from the agent one evaluation filing is
/// held to (the ones THOR's machine pass could not decide
/// itself, beside the A4 list of `EVALUATION_A4_LIST`).
///
/// WHY A BATCH. The filing gate must not demand every heavy rule
/// that fired since the previous report, all at once. Measured on a copy of a
/// real store: the next evaluation of one project would first have had to
/// settle about 80 of them - a wall that size is exactly what invites the
/// dodging this gate exists to stop (a label in bulk, a reason that fits any
/// rule). Eight is about what one evaluation can settle honestly, one real
/// check or one checkable reason per rule, and it still clears a backlog of 80
/// in ten evaluations; the rest stays owed, named by `doctor`, and comes first
/// next time.
pub const EVALUATION_TEETH_BATCH: usize = 8;

/// Prefixed onto a filler candidate's own reason (`teeth_batch_since`'s own
/// doc comment, "THE BATCH MUST ALSO REACH A RULE THAT NEVER FIRES") so a
/// reader - the Stop hook's own teeth question, or the filing gate's own
/// refusal - can tell a rule filling a place because the primary pool ran
/// short apart from one that is actually owed for firing recently. Both
/// surfaces read the identical `TeethBatch` this same function builds, so
/// they can never say something different about the same rule.
pub const TEETH_NOT_FIRED_RECENTLY_NOTE: &str = "it did not fire since the previous report, and this batch had room left, so: ";

/// The owed rules one evaluation filing is held to (see
/// `EVALUATION_TEETH_BATCH`), and the ones left for a later filing - each
/// with `settlement`'s own reason, and a filler candidate's prefixed with
/// `TEETH_NOT_FIRED_RECENTLY_NOTE`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeethBatch {
    /// In this filing's batch and not settled yet, each with what is missing.
    pub owed_now: Vec<(String, String)>,
    /// SETTLED SINCE THE PREVIOUS REPORT (no longer "in this
    /// filing's batch and settled" - a settled rule never took a batch place
    /// to begin with, see `teeth_batch_since`'s own doc comment, "A SETTLED
    /// RULE NEVER TAKES A PLACE"). Listed here regardless of how many there
    /// are; only `owed_now` is held to `EVALUATION_TEETH_BATCH`.
    pub settled: Vec<String>,
    /// Not settled, and beyond this filing's batch: still owed, asked first
    /// by a later filing.
    pub owed_later: Vec<(String, String)>,
}

/// The rules of `project` with no verdict, first eight first - doctor's
/// PREVIEW of what the next evaluation start will try (THOR's
/// machine pass decides what it can, and the frozen batch holds only what
/// needs the agent), and what the filing gate falls back to for a scope with
/// no start record.
pub fn evaluation_teeth_batch(store: &EventStore, project: Option<&str>) -> anyhow::Result<TeethBatch> {
    teeth_batch_since(store, project, newest_evaluation_report_seq(store, project)?)
}

/// The kinds of event that WRITE an item (create, correct, settle a
/// divergence, move it to another project), as opposed to the telemetry kinds
/// (served, marked, refused) that only record what happened to it. Unlike
/// `trial::moves_the_head` it leaves out supersede and retract (they end an
/// item, they do not write it) and includes a reprojection.
pub(super) fn writes_the_item(kind: EventKind) -> bool {
    matches!(kind, EventKind::FactCreated | EventKind::FactRevised | EventKind::FactResolved | EventKind::FactReprojected)
}

/// Every live Rule or Orientation that applies to `project` and is owed
/// (`settlement`), whatever its severity - split into one filing's batch
/// (at most `EVALUATION_TEETH_BATCH`) and the rest. A rule held by a machine
/// blocker is settled while the blocker holds and never takes a place.
///
/// THE ORDER, AND WHY IT ROTATES. The rules written longest ago come first:
/// each rule's key is its last write at or before `cutoff_seq`, so a rule
/// created after the previous report waits behind every older one. Nothing
/// that happens after the cutoff moves a key. At the next filing the cutoff
/// moves to that report, and the ones left owed lead the new batch, oldest
/// first - "least recently asked first", computed from the log alone.
///
/// A SETTLED RULE NEVER TAKES A PLACE: it is listed in `TeethBatch::settled`
/// when its current verdict was written after `cutoff_seq`, with no cap.
/// Settling a rule during an evaluation therefore pulls the next owed rule
/// into `owed_now` for that same filing; the cap bounds how many are asked of
/// one filing at once, never which ones are asked at all.
///
/// TWO POOLS, in order: every owed rule that fired since `cutoff_seq` fills
/// the batch first, oldest write first; only when fewer than
/// `EVALUATION_TEETH_BATCH` of those are owed does an owed rule that did NOT
/// fire since then fill the remaining places (named with
/// `TEETH_NOT_FIRED_RECENTLY_NOTE`), so a rule that never fires can still be
/// reached.
///
/// WHY NO SEVERITY FILTER. With "heavy only", a bin that lowers a rule's
/// severity took it out of the batch without any trial. The severity is part
/// of the fingerprint, so lowering it makes the rule owed again, and it stays
/// in this batch until THOR's trial decides it.
pub(super) fn teeth_batch_since(store: &EventStore, project: Option<&str>, cutoff_seq: i64) -> anyhow::Result<TeethBatch> {
    let events = store.get_all_events()?;
    let mut fired_after: HashSet<String> = HashSet::new();
    // Per item: the seq of its last write at or before the cutoff, and of its
    // first write ever (the key of an item born after the cutoff).
    let mut last_write_by_cutoff: HashMap<&str, i64> = HashMap::new();
    let mut first_write: HashMap<&str, i64> = HashMap::new();
    for e in &events {
        if e.kind == EventKind::ItemServed && e.seq > cutoff_seq {
            fired_after.insert(e.entity_id.clone());
        }
        if !writes_the_item(e.kind) {
            continue;
        }
        first_write.entry(e.entity_id.as_str()).and_modify(|s| *s = (*s).min(e.seq)).or_insert(e.seq);
        if e.seq <= cutoff_seq {
            last_write_by_cutoff.entry(e.entity_id.as_str()).and_modify(|s| *s = (*s).max(e.seq)).or_insert(e.seq);
        }
    }

    // Pool 1: fired since the cutoff and owed; pool 2: did not fire since the
    // cutoff and owed. Each (key, id, why).
    let mut fired_owed: Vec<(i64, String, String)> = Vec::new();
    let mut not_fired_owed: Vec<(i64, String, String)> = Vec::new();
    let mut settled: Vec<String> = Vec::new();
    for (id, _) in all_live_items(store)?
        .into_iter()
        .filter(|(_, item)| item.kind.can_fire())
        .filter(|(_, item)| project_applies_to(item.project.as_deref(), project))
    {
        let key = last_write_by_cutoff.get(id.as_str()).or_else(|| first_write.get(id.as_str())).copied().unwrap_or(i64::MAX);
        match settlement(store, &id, None) {
            Settlement::Owed { why } => {
                if fired_after.contains(&id) {
                    fired_owed.push((key, id, why));
                } else {
                    not_fired_owed.push((key, id, why));
                }
            }
            // Held by a machine blocker: not this filing's business, and
            // never listed as settled by work either.
            Settlement::Settled(Settled::Blocked(_)) => {}
            Settlement::Settled(_) => {
                if verdict_written_after(store, &id, cutoff_seq) {
                    settled.push(id);
                }
            }
        }
    }

    fired_owed.sort();
    not_fired_owed.sort();
    settled.sort();
    let mut batch = TeethBatch { settled, ..TeethBatch::default() };
    for (place, (_, id, why)) in fired_owed.into_iter().enumerate() {
        if place < EVALUATION_TEETH_BATCH {
            batch.owed_now.push((id, why));
        } else {
            batch.owed_later.push((id, why));
        }
    }
    let remaining = EVALUATION_TEETH_BATCH.saturating_sub(batch.owed_now.len());
    for (place, (_, id, why)) in not_fired_owed.into_iter().enumerate() {
        // See `TEETH_NOT_FIRED_RECENTLY_NOTE`'s own doc comment: named as a
        // filler, so the Stop hook and the filing gate can never say
        // anything different about the same rule for the same reason - both
        // read this one function.
        let why = format!("{TEETH_NOT_FIRED_RECENTLY_NOTE}{why}");
        if place < remaining {
            batch.owed_now.push((id, why));
        } else {
            batch.owed_later.push((id, why));
        }
    }
    Ok(batch)
}

/// Whether the trial record `id`'s current verdict rests on was written after
/// `cutoff_seq` - "settled since the previous report".
pub(super) fn verdict_written_after(store: &EventStore, id: &str, cutoff_seq: i64) -> bool {
    let Ok(events) = store.get_events_by_entity(id) else { return false };
    events.iter().rev().find(|e| matches!(trial_of(e), Ok(Some(_)))).is_some_and(|e| e.seq > cutoff_seq)
}

/// The `serve` program a printed command names: the one next to the running program (every
/// installed THOR binary has it there), else the bare program name.
fn serve_program() -> PathBuf {
    let name = format!("serve{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(&name))).filter(|p| p.is_file());
    beside.unwrap_or_else(|| PathBuf::from(name))
}

/// The command that shows THOR's trial of rule `id` without writing anything,
/// always with `--db`. Add `--apply` to write the rule or the note it
/// decides.
///
/// Names `serve` by its full path when it sits next to the running program
/// (every installed THOR binary does); else the bare program name. See
/// `retest_command_with` for the form, which is the one the evaluation
/// routine's `allowed-tools` entry allows.
pub fn retest_command_for(db: Option<&Path>, id: &str) -> String {
    retest_command_with(&serve_program(), db, id)
}

/// The retest command for `serve` at `program`: `<serve> --db <store> retest
/// --id '<id>'`, in the SHELL-NEUTRAL form the evaluation routine's own
/// `allowed-tools` entry allows (`retest_allow_entry`) - forward slashes, no
/// PowerShell `&`, a path quoted only when it holds a space. Claude Code
/// matches a `Bash(...)` entry against the command text from its start, so a
/// command in PowerShell form (`& "C:\...\serve.exe" ...`) was refused again
/// and again in a headless session and could not be run at all.
pub fn retest_command_with(program: &Path, db: Option<&Path>, id: &str) -> String {
    format!("{} retest --id '{id}'", retest_prefix(program, db))
}

/// The `allowed-tools` entry that pre-approves `retest_command_with` (and the
/// same command with `--apply`, or any other id): `Bash(<serve> --db <store>
/// retest:*)`. One function shapes the entry and the printed command, so they
/// cannot drift apart; a test pins that the printed command starts with it.
pub fn retest_allow_entry(program: &Path, db: Option<&Path>) -> String {
    format!("Bash({} retest:*)", retest_prefix(program, db))
}

pub(super) fn retest_prefix(program: &Path, db: Option<&Path>) -> String {
    let word = |text: String| {
        let text = text.replace('\\', "/");
        if text.chars().any(char::is_whitespace) {
            format!("\"{text}\"")
        } else {
            text
        }
    };
    format!("{} --db {}", word(program.display().to_string()), word(db_argument(db)))
}

/// What follows `marker` on `line` when the line starts with it, allowing leading white space,
/// list markers, headings and backticks: the one reader of the marker lines an evaluation
/// report carries (`MISTAKES:`, `THOR-CHANGE:`).
fn after_marker<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.trim_start().trim_start_matches(['*', '-', '#', ' ', '`']).strip_prefix(marker)
}

/// Whether `text` has a line that starts with `MISTAKES:` (leading white space
/// and a list marker or backtick are allowed, as for `THOR-CHANGE:`): the line an evaluation report with a
/// non-empty list of what the owner said must carry.
pub fn has_mistakes_line(text: &str) -> bool {
    text.lines().any(|l| after_marker(l, "MISTAKES:").is_some())
}

/// The first line of `text` that holds `MISTAKES:` but does not start with it (a number or
/// other words stand in front, as in `5. MISTAKES:`). Only meaningful when
/// `has_mistakes_line` is false: it names the line the refusal should point at.
pub fn misplaced_mistakes_line(text: &str) -> Option<&str> {
    text.lines().find(|l| l.contains("MISTAKES:") && after_marker(l, "MISTAKES:").is_none())
}

/// What one `THOR-CHANGE:` line of an evaluation report says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThorChangeLine {
    /// `THOR-CHANGE: none`: the writer saw nothing to change in THOR.
    None,
    /// A line that does not have exactly three non-empty fields; holds the
    /// line as written (trimmed).
    Malformed(String),
    /// A change: what to change, what happened (with evidence), what it fixes.
    Ok { change: String, happened: String, fixes: String },
}

/// The marker a THOR change line starts with.
pub const THOR_CHANGE_MARKER: &str = "THOR-CHANGE:";

/// The format of a THOR change line, as every instruction and refusal quotes it.
pub const THOR_CHANGE_FORMAT: &str = "THOR-CHANGE: <change> | <what happened, with evidence> | <what it fixes>";

/// An example line in that format, quoted by the refusal and by the routine.
pub const THOR_CHANGE_EXAMPLE: &str = "THOR-CHANGE: name the open evaluation id in the Stop hold | three held turns in a row named no id and the agent guessed one | the report is filed under the right id the first time";

/// Every line of `text` that starts with `THOR-CHANGE:` (leading white space
/// and a list marker are allowed, as for `MISTAKES:`), read: `none`, a change
/// with its three fields, or a malformed line.
pub fn thor_change_lines(text: &str) -> Vec<ThorChangeLine> {
    text.lines()
        .filter_map(|l| after_marker(l, THOR_CHANGE_MARKER).map(|rest| (l, rest)))
        .map(|(line, rest)| {
            let rest = rest.trim().trim_matches(['`', '*']).trim();
            if rest.eq_ignore_ascii_case("none") {
                return ThorChangeLine::None;
            }
            let fields: Vec<&str> = rest.split('|').map(str::trim).collect();
            match fields.as_slice() {
                [change, happened, fixes] if !change.is_empty() && !happened.is_empty() && !fixes.is_empty() => {
                    ThorChangeLine::Ok { change: change.to_string(), happened: happened.to_string(), fixes: fixes.to_string() }
                }
                _ => ThorChangeLine::Malformed(line.trim().to_string()),
            }
        })
        .collect()
}

/// The command that prints what the owner said in `project`
/// (`serve said --project '<project>'`), in the same shell-neutral form as
/// `retest_command_with`.
pub fn said_command_with(program: &Path, db: Option<&Path>, project: &str) -> String {
    format!("{} said --project '{project}'", retest_prefix(program, db))
}

/// `said_command_with` for the `serve` next to the running program.
pub fn said_command_for(db: Option<&Path>, project: &str) -> String {
    serve_command_for(db, &format!("said --project '{project}'"))
}

/// A `serve` command line for the store `db`, in the same shell-neutral form as
/// `retest_command_with`: the `serve` next to the running program (or plain
/// `serve`), `--db <store>`, then `tail`.
pub fn serve_command_for(db: Option<&Path>, tail: &str) -> String {
format!("{} {tail}", retest_prefix(&serve_program(), db))
}

/// The `allowed-tools` entry that pre-approves `said_command_with` for any
/// project: `Bash(<serve> --db <store> said:*)`.
pub fn said_allow_entry(program: &Path, db: Option<&Path>) -> String {
    format!("Bash({} said:*)", retest_prefix(program, db))
}

/// The kind of order evidence that records: this session printed the list of
/// what the owner said (`serve said`) after its evaluation started. Written by
/// THOR itself, from the session's own transcript, when the filing is made.
pub const SAID_PRINTED_KIND: &str = "said-printed";

/// Record that the session of `start` printed what the owner said.
pub fn record_said_printed(store: &mut EventStore, start: &EvaluationStart) -> Result<(), WriteError> {
    record_order_evidence(
        store,
        SAID_PRINTED_KIND,
        serde_json::json!({ "start": start.id, "session": start.frozen.session }),
    )
}

/// Whether `events` (the evidence id's events, oldest first) hold the
/// `said-printed` record of the evaluation `start_id`.
pub(super) fn said_printed_in(events: &[Event], start_id: &str) -> bool {
    events.iter().filter(|e| e.actor == ORDER_ACTOR && e.kind == EventKind::GateStoodAside).any(|e| {
        serde_json::from_str::<serde_json::Value>(&e.body)
            .ok()
            .is_some_and(|b| b.get("kind").and_then(|v| v.as_str()) == Some(SAID_PRINTED_KIND) && b.get("start").and_then(|v| v.as_str()) == Some(start_id))
    })
}

/// Whether the evaluation `start` has the `said-printed` record on the log.
pub fn said_printed(store: &EventStore, start: &EvaluationStart) -> bool {
    store.get_events_by_entity(ORDER_EVIDENCE_ID).map(|events| said_printed_in(&events, &start.id)).unwrap_or(false)
}
