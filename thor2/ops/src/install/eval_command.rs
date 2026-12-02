use super::*;

/// What happened to the end-of-session evaluation command on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalCommandOutcome {
    /// There was no routine: this run wrote it.
    Written,
    /// The routine is exactly the one this build ships for this machine.
    AlreadyThere,
    /// An older routine THOR itself wrote, never changed since: replaced.
    Refreshed,
    /// A routine the owner changed (or one written before THOR kept a record):
    /// copied to `EvalCommandReport::backup`, then replaced.
    RefreshedKeepingCopy,
}

#[derive(Debug, Clone)]
pub struct EvalCommandReport {
    pub outcome: EvalCommandOutcome,
    pub path: PathBuf,
    /// Where the old routine was copied; only set for `RefreshedKeepingCopy`.
    pub backup: Option<PathBuf>,
}

/// The generic end-of-session evaluation routine this installer ships, its
/// one placeholder still in it: baked in at compile time so a copied-out
/// binary carries it too, the same way `RESPONSE_RULEBOOK_TEMPLATE` does.
pub(crate) const EVAL_COMMAND_TEMPLATE: &str = include_str!("../../../eval-command.example.md");

/// The command line the eval routine's own report tells a reader to run for
/// THOR's own health check: `doctor` is a separate program, not on the PATH,
/// so it is always invoked by its full path next to the other binaries.
///
/// Windows gets PowerShell's own call-operator form, because a quoted path
/// alone is a call EXPRESSION there, not a command. Every other platform gets a plain quoted path, which a
/// POSIX shell already runs as a command with no operator needed, and no
/// `.exe` suffix, which is a Windows-only convention.
///
/// `windows` is a parameter rather than this function reading `cfg!(windows)`
/// itself: `cfg!` bakes into whichever platform compiled the test binary, so a suite
/// built on one platform could otherwise never prove the other form was even
/// reachable. `render_eval_command` passes the real `cfg!(windows)` at its
/// own call site, so production behaviour is unchanged; only the test's
/// ability to ask for either branch on demand is new.
pub fn doctor_invocation(bin_dir: &Path, db: &Path, windows: bool) -> String {
    if windows {
        format!("& \"{}\\doctor.exe\" --db \"{}\"", bin_dir.display(), db.display())
    } else {
        format!("\"{}/doctor\" --db \"{}\"", bin_dir.display(), db.display())
    }
}

/// The `allowed-tools` entry that pre-approves running `doctor` from the eval
/// command's own frontmatter (`{{THOR_DOCTOR_ALLOW}}` in `eval-command.
/// example.md`) - the owner's an evaluation command
/// pre-approves Bash only per command, never a bare `Bash` that would let any
/// shell command through unasked during an evaluation, including a wrong or
/// whispered one (see this file's own `EVAL_COMMAND_TEMPLATE` doc comment).
///
/// FORWARD SLASHES EVEN ON WINDOWS, unlike `doctor_invocation` above:
/// Claude Code reads a `Bash(...)` entry as a glob pattern matched against
/// the command text, not as a path handed to a shell, so a Windows backslash
/// there is an escape character, not a separator - `bin_dir.display()` on
/// Windows would otherwise put one directly into the pattern.
///
/// `windows` is a parameter for the identical reason `doctor_invocation`
/// takes one rather than reading `cfg!(windows)` itself - see that
/// function's own doc comment.
pub fn doctor_allow_invocation(bin_dir: &Path, windows: bool) -> String {
    let dir = bin_dir.display().to_string().replace('\\', "/");
    if windows {
        format!("Bash({dir}/doctor.exe:*)")
    } else {
        format!("Bash({dir}/doctor:*)")
    }
}

/// The same doctor call for a Bash tool (`{{THOR_DOCTOR_BASH}}` in
/// `eval-command.example.md`): the form `doctor_allow_invocation`'s
/// `Bash(...)` entry pre-approves, so it runs with no permission prompt.
/// The form of `doctor_invocation` is not pre-approved there (PowerShell's
/// call operator on Windows, a quoted path elsewhere), so this one has
/// forward slashes, no call operator and no quotes - the entry is a glob over
/// the command text and a leading quote would never match it. A path with
/// whitespace in it is quoted anyway: unquoted it would not run at all.
/// `windows` is a parameter for the same reason as in `doctor_invocation`.
pub fn doctor_bash_invocation(bin_dir: &Path, db: &Path, windows: bool) -> String {
    let suffix = if windows { ".exe" } else { "" };
    let program = format!("{}/doctor{suffix}", bin_dir.display().to_string().replace('\\', "/"));
    let store = db.display().to_string().replace('\\', "/");
    if program.contains(char::is_whitespace) || store.contains(char::is_whitespace) {
        format!("\"{program}\" --db \"{store}\"")
    } else {
        format!("{program} --db {store}")
    }
}

/// The fast form of `doctor_invocation` (`{{THOR_DOCTOR_EVAL}}` in
/// `eval-command.example.md`): `doctor --eval` prints only the lines the
/// evaluation routine asks for, in seconds instead of the full check's much
/// longer run, so the routine can have its reader wait for it.
pub fn doctor_eval_invocation(bin_dir: &Path, db: &Path, windows: bool) -> String {
    format!("{} --eval", doctor_invocation(bin_dir, db, windows))
}

/// The fast form of `doctor_bash_invocation` (`{{THOR_DOCTOR_EVAL_BASH}}`).
/// `doctor_allow_invocation`'s `Bash(<program>:*)` entry is a prefix match on
/// the command text, so it pre-approves this form with no entry of its own
/// (a test holds that).
pub fn doctor_eval_bash_invocation(bin_dir: &Path, db: &Path, windows: bool) -> String {
    format!("{} --eval", doctor_bash_invocation(bin_dir, db, windows))
}

/// The `serve` program the Stop hook's retest command names, next to the
/// other binaries.
pub(crate) fn serve_program(bin_dir: &Path) -> PathBuf {
    bin_dir.join(format!("serve{}", std::env::consts::EXE_SUFFIX))
}

/// Fill in the template's placeholders - `{{THOR_DOCTOR}}` (the doctor
/// invocation the report tells a reader to run), `{{THOR_DOCTOR_BASH}}` (the
/// same call as a Bash tool runs it), `{{THOR_DOCTOR_EVAL}}` and
/// `{{THOR_DOCTOR_EVAL_BASH}}` (the same two with `--eval`, the fast form the
/// routine tells a reader to wait for), `{{THOR_DOCTOR_ALLOW}}` (the
/// matching `allowed-tools` entry that pre-approves it) and
/// `{{THOR_RETEST_ALLOW}}` (the entry that pre-approves THOR's own retest
/// command, in the exact form `model::store::retest_command_with` prints),
/// `{{THOR_SAID_ALLOW}}` (the entry that pre-approves `serve said`, the print of
/// what the owner typed) -
/// with this install run's own resolution for the current platform (see
/// `doctor_invocation`/`doctor_allow_invocation`).
pub fn render_eval_command(bin_dir: &Path, db: &Path) -> String {
    EVAL_COMMAND_TEMPLATE
        .replace("{{THOR_DOCTOR}}", &doctor_invocation(bin_dir, db, cfg!(windows)))
        .replace("{{THOR_DOCTOR_BASH}}", &doctor_bash_invocation(bin_dir, db, cfg!(windows)))
        .replace("{{THOR_DOCTOR_EVAL}}", &doctor_eval_invocation(bin_dir, db, cfg!(windows)))
        .replace("{{THOR_DOCTOR_EVAL_BASH}}", &doctor_eval_bash_invocation(bin_dir, db, cfg!(windows)))
        .replace("{{THOR_DOCTOR_ALLOW}}", &doctor_allow_invocation(bin_dir, cfg!(windows)))
        .replace("{{THOR_RETEST_ALLOW}}", &model::store::retest_allow_entry(&serve_program(bin_dir), Some(db)))
        .replace("{{THOR_SAID_ALLOW}}", &model::store::said_allow_entry(&serve_program(bin_dir), Some(db)))
}

/// How `settle_mode` came to its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeHow {
    /// The owner said so (`install --set-mode`).
    Told,
    /// A mode was written by an earlier run; this run leaves it alone.
    Kept,
    /// Nobody said anything: the default, `release`, on every build.
    Default,
    /// The user switched bug reporting off. The mode returned beside this is a
    /// placeholder and means nothing; nothing is offered and nothing is sent.
    Off,
}

/// Settle which mode the bug nudge runs in (`serve::thor_bugs`), and write it
/// beside the store at `db`. `told`: the owner's own choice, always written.
/// Otherwise a mode already on disk is kept (a second run never flips what
/// the owner set), else the default is `release` on EVERY build, a source
/// build included: only an explicit `install --set-mode test` makes the test
/// mode, so a friend who builds from source is a co-tester like anyone else.
pub fn settle_mode(db: &Path, told: Option<serve::bug_report::Mode>) -> anyhow::Result<(serve::bug_report::Mode, ModeHow)> {
    use serve::bug_report::Mode;
    if told.is_none() && serve::thor_bugs::bug_reports_off(db) {
        return Ok((Mode::Release, ModeHow::Off));
    }
    let (mode, how) = match (told, serve::thor_bugs::read_mode(db)) {
        (Some(mode), _) => (mode, ModeHow::Told),
        (None, Some(mode)) => return Ok((mode, ModeHow::Kept)),
        (None, None) => (Mode::Release, ModeHow::Default),
    };
    serve::thor_bugs::write_mode(db, mode)?;
    Ok((mode, how))
}

/// Write THOR's end-of-session evaluation routine to `path`, with its two
/// placeholders filled in from `bin_dir` and `db`.
///
/// Why: THOR holds a turn open for a verdict on one served
/// note at a time (see the working-contract notes on judgement, and the
/// `Stop` hook this whole install wires up), but that debt still needs a way
/// to be settled in bulk, deliberately, at the end of a session - not one
/// item at a time forever. That routine must not exist only as the
/// maintainer's own private slash command: written for one person, in one
/// language, naming one machine's paths. A fresh install had no copy of it
/// and no way to write one, so every debt THOR ever accrues for a new user
/// had nowhere generic to be settled. This ships the same method, generic,
/// with this run's own paths filled in.
///
/// Written even with `--no-mcp`. A read-only memory cannot itself act on
/// anything the routine would ask it to judge, so there is nothing yet for
/// it to settle - but the file still belongs on disk from the first run, so
/// it is already there the day writes are turned on, instead of a second
/// install being needed just to fetch it.
///
/// A routine that is already there is brought up to date by CONTENT, never by
/// the date of the file, and nothing the owner wrote is lost:
/// - exactly what this build renders: left alone;
/// - different, and its hash is the one THOR recorded when it last wrote it
///   (`eval_routine_record_path`): nobody changed it, so it is replaced;
/// - different, and there is no record or the hash differs from it (the owner
///   edited it, or it was written before the record existed): first copied
///   to `eval_routine_backup_dir` (never the commands folder, where any `.md`
///   file would become a slash command), then replaced.
pub fn seed_eval_command(path: &Path, bin_dir: &Path, db: &Path) -> anyhow::Result<EvalCommandReport> {
    let wanted = render_eval_command(bin_dir, db);
    let wanted_hash = eval_routine_hash(&wanted);
    let report = |outcome, backup| EvalCommandReport { outcome, path: path.to_path_buf(), backup };
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        write_in_one_piece(path, &wanted)?;
        write_eval_routine_record(db, &wanted_hash);
        return Ok(report(EvalCommandOutcome::Written, None));
    }
    let existing = fs::read(path)?;
    let existing_hash = eval_routine_hash(&String::from_utf8_lossy(&existing));
    let recorded = read_eval_routine_record(db);
    if existing_hash == wanted_hash {
        // Always: an older record may lack the template identity.
        write_eval_routine_record(db, &wanted_hash);
        return Ok(report(EvalCommandOutcome::AlreadyThere, None));
    }
    let backup = if recorded.as_deref() == Some(existing_hash.as_str()) {
        None
    } else {
        Some(copy_eval_routine_aside(db, &existing)?)
    };
    write_in_one_piece(path, &wanted)?;
    write_eval_routine_record(db, &wanted_hash);
    let outcome = if backup.is_some() { EvalCommandOutcome::RefreshedKeepingCopy } else { EvalCommandOutcome::Refreshed };
    Ok(report(outcome, backup))
}

/// Whether the routine installed at `path` was written from the template this
/// build ships. Judged by the template identity the installer recorded beside
/// the memory, never by rendered text: the rendered text carries paths, and the
/// same path has several spellings, so a comparison of text could call an
/// up-to-date routine stale. `None` when no routine is installed; `Some(false)`
/// also when there is no record or it has no template identity (the installer
/// has not run since these programs arrived).
pub fn eval_command_matches_these_programs(path: &Path, db: &Path) -> Option<bool> {
    if !path.exists() {
        return None;
    }
    Some(read_eval_routine_template(db).as_deref() == Some(eval_template_identity().as_str()))
}

/// The identity of the template this build ships: the hash of its text before
/// any placeholder is filled in.
pub(crate) fn eval_template_identity() -> String {
    eval_routine_hash(EVAL_COMMAND_TEMPLATE)
}

/// The hash of a routine text: sha256, through the one hash function the
/// workspace already has (`thor_core::event_store::hash_event`, with a fixed
/// prefix so a routine's hash is never mistaken for an event's).
pub(crate) fn eval_routine_hash(text: &str) -> String {
    thor_core::event_store::hash_event("thor-eval-routine", text)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct EvalRoutineRecord {
    /// Hash of the routine text THOR last wrote.
    pub(crate) hash: String,
    /// Hash of the template that text was made from; absent in a record written
    /// by an earlier build.
    #[serde(default)]
    pub(crate) template: Option<String>,
}

/// The small record beside the memory of the hash of the routine THOR itself
/// last wrote.
pub fn eval_routine_record_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "eval-routine-written.json")
}

/// Where the old routine goes when the owner had changed it, beside the memory.
pub fn eval_routine_backup_dir(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "eval-routine-backups")
}

pub(crate) fn read_whole_eval_routine_record(db: &Path) -> Option<EvalRoutineRecord> {
    let text = fs::read_to_string(eval_routine_record_path(db)).ok()?;
    serde_json::from_str::<EvalRoutineRecord>(&text).ok()
}

pub(crate) fn read_eval_routine_record(db: &Path) -> Option<String> {
    read_whole_eval_routine_record(db).map(|r| r.hash)
}

pub(crate) fn read_eval_routine_template(db: &Path) -> Option<String> {
    read_whole_eval_routine_record(db).and_then(|r| r.template)
}

/// Best effort on purpose: a record that cannot be written only means the next
/// install treats the routine as possibly changed and keeps a copy of it first,
/// which loses nothing, so it must never stop the routine itself from landing.
pub(crate) fn write_eval_routine_record(db: &Path, hash: &str) {
    let record = EvalRoutineRecord { hash: hash.to_string(), template: Some(eval_template_identity()) };
    if let Ok(json) = serde_json::to_string(&record) {
        let _ = serve::store_dir::write_always(&eval_routine_record_path(db), json);
    }
}

/// Save `old` as `thor-eval.<date>.md.bak` (then `-2`, `-3`, ... on the same
/// day) in the backup folder. An earlier backup is never overwritten: each
/// name is claimed with `create_new`.
pub(crate) fn copy_eval_routine_aside(db: &Path, old: &[u8]) -> anyhow::Result<PathBuf> {
    use std::io::Write;
    let dir = eval_routine_backup_dir(db);
    fs::create_dir_all(&dir)?;
    let today = serve::time::now_iso8601();
    let day = today.get(..10).unwrap_or("undated");
    for n in 1u32.. {
        let name = if n == 1 { format!("thor-eval.{day}.md.bak") } else { format!("thor-eval.{day}-{n}.md.bak") };
        let candidate = dir.join(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(mut file) => {
                file.write_all(old)?;
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!("the loop only ends by returning")
}
