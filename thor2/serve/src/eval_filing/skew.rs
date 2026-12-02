use super::*;

/// THE REFUSAL OF A FILING THAT CANNOT COUNT. A tool server
/// renders the machine section with its own build of the renderer; the
/// checker (`serve.exe`, run by the Stop hook) compares it byte for byte with
/// its own. When the two renderer revisions differ the report is on file but
/// dead, and the only cure is a restart of Claude - which no one knew until
/// the Stop refused it, a turn too late (four dead reports in two days).
/// This is the check the tool server runs BEFORE it writes.
///
/// WHY THE RENDERER REVISION AND NOT THE BUILD ID. The build id differs for
/// any change in core, model or serve, including ones that never touch the
/// machine section, and a tool server (mcp.exe) that is simply not part of a
/// partial install would then refuse every filing for good. The revision is
/// the one number the checker compares, so it is the one refused on. It is
/// read from the installed checker's own `--version` line (`serve::renderer_in`).
///
/// `checker_version`: the installed checker's `--version` output, `None` when
/// it could not be run or prints no revision (an older program) - then
/// nothing is refused: this is a courtesy ahead of the Stop, never a new way
/// to block a filing.
pub fn checker_skew_refusal(own_revision: u32, own_filing: u32, checker_version: Option<&str>) -> Option<String> {
    let version = checker_version?;
    let renderer_differs = crate::renderer_in(version).is_some_and(|theirs| theirs != own_revision);
    let filing_differs = crate::filing_in(version).is_some_and(|theirs| theirs != own_filing);
    if !renderer_differs && !filing_differs {
        // Equal (or an older checker prints nothing to compare): a small fix install that
        // changed neither number blocks nobody's evaluation.
        return None;
    }
    let theirs = crate::renderer_in(version).map_or("none".to_string(), |n| n.to_string());
    let their_filing = crate::filing_in(version).map_or("none".to_string(), |n| n.to_string());
    Some(format!(
        "REFUSED: this tool server renders the evaluation machine section in format {own_revision} and files reports in \
         filing format {own_filing}, but the installed checker (serve.exe) reads format {theirs} and filing format \
         {their_filing}, so a report filed now would be on file and would not count. Nothing was written. \
         WHAT TO DO: tell the owner to restart Claude (the tool server loads only when Claude starts), and end your turn; the \
         next end-of-turn ask starts the evaluation again and you file the report then. DONE WHEN: the owner restarted Claude \
         and the ask came again. Do not retry the filing in this session: it would be refused the same way."
    ))
}

/// `serve --version` of the checker installed beside `bin_dir`'s tool server,
/// run without a window and given a few seconds. `None` when it is not there,
/// cannot start or takes too long (the caller then refuses nothing).
pub fn installed_checker_version(bin_dir: &Path) -> Option<String> {
    use std::process::{Command, Stdio};
    let exe = bin_dir.join(format!("serve{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        return None;
    }
    let mut command = Command::new(&exe);
    command.arg("--version").stdout(Stdio::piped()).stderr(Stdio::null()).stdin(Stdio::null());
    thor_core::process::without_console_window(&mut command);
    let mut child = command.spawn().ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if started.elapsed() > std::time::Duration::from_secs(5) => {
                let _ = child.kill();
                return None;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    Some(out)
}

/// A report of `project` that THIS session filed was refused as version skew,
/// and the session has not been restarted since. The Stop
/// then must not start a fresh evaluation and hold the turn for it: the
/// session's tool server is still the old build, so the second report would be
/// dead the same way and the hold would leave no other way out. Returns the
/// one plain line to say instead; `None` when there is no such report, when
/// the session started again after it (a restart resumes the same session id,
/// and its transcript holds a `SessionStart:startup` or `SessionStart:resume`
/// record after the filing - then it is asked normally), or when its
/// transcript cannot be read (fail open: the ask is never lost to a missing
/// file).
pub fn skew_awaiting_restart(store: &EventStore, project: &str, session: &str, root: Option<&Path>) -> Option<String> {
    let valid_seq = newest_valid_evaluation(store, Some(project)).map_or(0, |v| v.report_seq);
    // THIS session's newest skew-refused report: another session's newer dead
    // report of the project must not hide it.
    let (id, skew) = reports_of_project(store, project)
        .into_iter()
        .filter(|(_, seq, _)| *seq > valid_seq)
        .find_map(|(id, _, v)| {
            v.filter(|v| !v.valid && v.session == session && v.why.starts_with(model::store::SKEW_WHY)).map(|v| (id, v))
        })?;
    let filed = skew.filed_at.as_deref().and_then(unix_of_timestamp)?;
    let files = attest::session_transcripts(root?, session);
    if files.is_empty() || restarted_after(&files, filed) {
        return None;
    }
    Some(format!(
        "[THOR] The report '{id}' is on file but does not count: this session's tool server is an older build than the \
         checker. Restart Claude; the evaluation is asked again after the restart, and you file the report then. This \
         Stop does not hold the turn."
    ))
}

/// WHAT THE TOOL SERVER OF A SESSION SAYS ABOUT ITS OWN BUILD, written once when it starts
/// (`note_tool_server_build`): the machine-section renderer and the filing format it
/// files with. The Stop cannot ask a running program, so it reads this to tell a
/// session whose build only DIFFERS from the installed one (nothing it files is
/// affected) from one whose reports would not count.
pub(crate) const BUILDS_FILE: &str = "tool-server-builds.json";

pub(crate) const BUILDS_KEPT: usize = 40;

/// Remember, beside the memory, which renderer and filing format the tool server of
/// `session` runs. Best effort: a failure only means the Stop stays strict.
pub fn note_tool_server_build(db: &Path, session: &str, started: i64, renderer: u32, filing: u32) {
    if session.trim().is_empty() {
        return;
    }
    let path = db.with_file_name(BUILDS_FILE);
    // Read and rewritten under the file's lock: two sessions doing this at
    // the same moment each wrote the file from its own reading, and one entry was lost.
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&path));
    let mut all: Vec<Value> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    all.retain(|e| e.get("session").and_then(Value::as_str) != Some(session));
    all.push(serde_json::json!({ "session": session, "started": started, "renderer": renderer, "filing": filing }));
    let skip = all.len().saturating_sub(BUILDS_KEPT);
    let all: Vec<Value> = all.into_iter().skip(skip).collect();
    let _ = crate::store_dir::write(&path, serde_json::to_string(&all).unwrap_or_default());
}

/// The (renderer, filing format) the tool server of `session` recorded, if it did.
pub fn tool_server_build(db: &Path, session: &str) -> Option<(u32, u32)> {
    let entry = tool_server_entry(db, session)?;
    Some((entry.get("renderer")?.as_u64()? as u32, entry.get("filing")?.as_u64()? as u32))
}

/// The unix time the tool server of `session` says it started (it records itself again at
/// every start or resume, so this is the running server's own start). `None` when nothing
/// usable is recorded.
pub fn tool_server_started(db: &Path, session: &str) -> Option<i64> {
    tool_server_entry(db, session)?.get("started")?.as_i64().filter(|started| *started > 0)
}

pub(crate) fn tool_server_entry(db: &Path, session: &str) -> Option<Value> {
    let all: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(db.with_file_name(BUILDS_FILE)).ok()?).ok()?;
    all.into_iter().rev().find(|e| e.get("session").and_then(Value::as_str) == Some(session))
}

/// A session whose tool server is an older build than the installed one, and what that means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerGap {
    /// The one plain line to say.
    pub line: String,
    /// True when the tool server's report format equals the installed checker's: a
    /// report it files COUNTS, so the line is information and nothing is held back.
    pub counts: bool,
}

/// THIS SESSION'S TOOL SERVER IS AN OLDER BUILD THAN THE INSTALLED ONE
/// H1): the session's last `SessionStart:startup` or `SessionStart:resume` in
/// its transcript is older than the modification time of the installed tool
/// server (`mcp_exe`). A tool server loads only when Claude starts. When it
/// recorded the same machine-section renderer and filing format this checker
/// reads (`note_tool_server_build`), a report it files counts: the line is
/// information (`counts`) and the evaluation is asked as usual. Otherwise (a
/// different format, or nothing recorded) a report filed now would be dead, and
/// the Stop must not ask for it nor hold the turn. `None` (fail open: the ask is
/// never lost) when the installed program or its time cannot be read, when the
/// transcript is missing or records no start, or when the session started after the install.
pub fn tool_server_stale(session: &str, root: Option<&Path>, mcp_exe: Option<&Path>, db: Option<&Path>) -> Option<ServerGap> {
    let installed = installed_unix_of(mcp_exe?)?;
    // The running tool server's own start (it records itself at every start or resume) counts
    // as well as the transcript's last start record: a resumed session whose transcript has no
    // resume record is judged by the build it actually runs.
    let from_transcript = root.and_then(|root| last_session_start(&attest::session_transcripts(root, session)));
    let reported = db.and_then(|db| tool_server_started(db, session));
    let started = from_transcript.max(reported)?;
    if started >= installed {
        return None;
    }
    let same_format = db.and_then(|db| tool_server_build(db, session))
        == Some((model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV));
    if same_format {
        return Some(ServerGap {
            line: format!(
                "[THOR] For your information: this session's tool server is an older build than the installed one (the \
                 session started at {}, the tool server was replaced at {}). Both build and check evaluation reports the \
                 same way (machine section format {}, filing format {}), so a report filed now counts. Nothing is needed; \
                 restarting Claude picks up the new build when it suits you.",
                crate::time::iso8601_from_unix(started),
                crate::time::iso8601_from_unix(installed),
                model::gate::MACHINE_RENDERER_REV,
                model::gate::FILING_FORMAT_REV
            ),
            counts: true,
        });
    }
    Some(ServerGap {
        line: format!(
            "[THOR] This session's tool server is older than the installed one (the session started at {}, the tool server \
             was replaced at {}) and builds evaluation reports another way, or says nothing about how. A report filed now \
             would be on file and would not count. Restart Claude; the evaluation is asked again after the restart, and you \
             file the report then. This Stop does not hold the turn.",
            crate::time::iso8601_from_unix(started),
            crate::time::iso8601_from_unix(installed)
        ),
        counts: false,
    })
}

/// When the file at `path` was last written, in unix seconds; `None` when it
/// cannot be read.
pub(crate) fn installed_unix_of(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// The newest `SessionStart:startup` or `SessionStart:resume` time (unix
/// seconds) recorded in `files`; a compaction restarts no tool server.
pub(crate) fn last_session_start(files: &[PathBuf]) -> Option<i64> {
    files
        .iter()
        .filter_map(|file| std::fs::File::open(file).ok())
        .flat_map(|handle| {
            crate::attest::text_lines(BufReader::new(handle)).filter_map(|line| {
                if !line.contains("\"hookName\":\"SessionStart:") {
                    return None;
                }
                let record = serde_json::from_str::<Value>(&line).ok()?;
                let name = record.pointer("/attachment/hookName").and_then(Value::as_str)?;
                if !matches!(name, "SessionStart:startup" | "SessionStart:resume") {
                    return None;
                }
                record.get("timestamp").and_then(Value::as_str).and_then(unix_of_timestamp)
            })
        })
        .max()
}

/// Whether any of `files` records the session starting (or resuming) after
/// `after_unix`. A compaction restarts no tool server and does not count.
pub(crate) fn restarted_after(files: &[PathBuf], after_unix: i64) -> bool {
    files.iter().any(|file| {
        let Ok(handle) = std::fs::File::open(file) else { return false };
        crate::attest::text_lines(BufReader::new(handle)).any(|line| {
            if !line.contains("\"hookName\":\"SessionStart:") {
                return false;
            }
            let Ok(record) = serde_json::from_str::<Value>(&line) else { return false };
            let name = record.pointer("/attachment/hookName").and_then(Value::as_str).unwrap_or_default();
            let at = record.get("timestamp").and_then(Value::as_str).and_then(unix_of_timestamp);
            matches!(name, "SessionStart:startup" | "SessionStart:resume") && at.is_some_and(|at| at > after_unix)
        })
    })
}
