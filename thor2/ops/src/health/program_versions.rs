use super::*;

/// The tool server (`mcp.exe`) a Claude Code session talks to is loaded once, when Claude
/// starts. After the program is replaced a running session keeps the old one, and the two can
/// disagree about what the memory says. This names every running `mcp.exe` that started before
/// the file on disk was replaced.
/// `None` when none is stale, none runs, or the platform cannot say; a line saying so when the
/// processes could not be listed.
pub fn stale_tool_server_line(bin_dir: &Path) -> Option<String> {
    let exe = bin_dir.join(if cfg!(windows) { "mcp.exe" } else { "mcp" });
    let modified = std::fs::metadata(&exe).ok()?.modified().ok()?;
    let modified_unix = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    match running_tool_servers(&exe) {
        Ok(started) => stale_servers_line(modified_unix, &started),
        Err(why) => Some(could_not_check("tool server", &why)),
    }
}

/// One running tool server: its process id, its start time in Unix seconds and
/// the name of the program that started it (empty when that is unknown).
pub(crate) type RunningServer = (u32, i64, String);

/// Whether a tool server was started by Claude Code itself. Another program can
/// embed THOR's tool server too (a local model's own harness runs under a `node.exe` parent);
/// restarting Claude never changes those, so they are no Claude session that "needs a restart".
pub(crate) fn started_by_claude(parent: &str) -> bool {
    let name = parent.trim().to_lowercase();
    name == "claude" || name == "claude.exe"
}

/// The words of the finding, from when the file was replaced and every running
/// tool server.
pub(crate) fn stale_servers_line(replaced_unix: i64, started: &[RunningServer]) -> Option<String> {
    let stale: Vec<&RunningServer> = started.iter().filter(|(_, start, _)| *start < replaced_unix).collect();
    let (claude, other): (Vec<&RunningServer>, Vec<&RunningServer>) = stale.into_iter().partition(|(_, _, parent)| started_by_claude(parent));
    if claude.is_empty() && other.is_empty() {
        return None;
    }
    let swapped = serve::time::iso8601_from_unix(replaced_unix);
    let named = |list: &[&RunningServer]| {
        list.iter()
            .map(|(pid, start, _)| format!("{pid} (started {})", serve::time::iso8601_from_unix(*start)))
            .collect::<Vec<String>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    if !claude.is_empty() {
        parts.push(format!(
            "{} running mcp.exe process(es) of Claude Code started before mcp.exe was replaced ({swapped}): {} - they belong to Claude Code sessions that started before the swap and still run the OLD program; a session started after {swapped} already runs the new one, so only those older sessions need a restart",
            claude.len(),
            named(&claude)
        ));
    }
    if !other.is_empty() {
        let mut parents: Vec<String> = other.iter().map(|(_, _, p)| if p.trim().is_empty() { "unknown".to_string() } else { p.trim().to_string() }).collect();
        parents.sort();
        parents.dedup();
        parts.push(format!(
            "{} older mcp.exe process(es) run under another program ({}): {} - not a Claude Code session, so no Claude session needs a restart for them",
            other.len(),
            parents.join(", "),
            named(&other)
        ));
    }
    Some(format!("tool server: {}.", parts.join("; ")))
}

/// How long doctor waits for one program it starts to look something up (a process list, a
/// `--version`): a program that hangs must not hang the report.
const PROGRAM_LOOKUP_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// What a PowerShell script printed, or why it could not be read: PowerShell not starting, taking
/// longer than `limit`, or ending with an error. A failure is never an empty answer.
#[cfg(windows)]
pub(crate) fn powershell_text(script: &str, limit: std::time::Duration) -> Result<String, String> {
    let mut command = std::process::Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    thor_core::process::windows_powershell_own_modules(&mut command);
    let out = crate::limited::output_within(&mut command, Some(limit)).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => format!("PowerShell took longer than {} seconds", limit.as_secs()),
        _ => format!("PowerShell could not be started: {e}"),
    })?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let first = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no reason given");
        return Err(format!("PowerShell failed: {first}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Every running process of `exe`, as (process id, start time in Unix
/// seconds). Windows only: asks PowerShell, windowless; anywhere else the list is empty because
/// the platform cannot say. A PowerShell that fails is an `Err`, not an empty list.
#[cfg(windows)]
pub(crate) fn running_tool_servers(exe: &Path) -> Result<Vec<RunningServer>, String> {
    // The parent lookup may find nothing (the parent has exited); the process list may not fail.
    let script = "Get-CimInstance Win32_Process -Filter \"Name='mcp.exe'\" -ErrorAction Stop | ForEach-Object { $p = Get-CimInstance Win32_Process -Filter (\"ProcessId=\" + $_.ParentProcessId) -ErrorAction SilentlyContinue; $n = if ($p) { $p.Name } else { '' }; $_.ProcessId.ToString() + '|' + ([DateTimeOffset]$_.CreationDate).ToUnixTimeSeconds() + '|' + $n + '|' + $_.ExecutablePath }";
    let text = powershell_text(script, PROGRAM_LOOKUP_LIMIT)?;
    let wanted = exe.to_string_lossy().replace('/', "\\").to_lowercase();
    Ok(text
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(4, '|');
            let pid = parts.next()?.parse::<u32>().ok()?;
            let start = parts.next()?.parse::<i64>().ok()?;
            let parent = parts.next()?.to_string();
            let path = parts.next()?.replace('/', "\\").to_lowercase();
            (path == wanted).then_some((pid, start, parent))
        })
        .collect())
}

#[cfg(not(windows))]
pub(crate) fn running_tool_servers(_exe: &Path) -> Result<Vec<RunningServer>, String> {
    Ok(Vec::new())
}

/// The installed programs, run once each with `--version`: `None` for one that
/// is missing or could not be started (the installer says so when it refuses;
/// here that is not a skew finding).
pub(crate) fn version_output(program: &Path) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command.arg("--version");
    let out = crate::limited::output_within(&mut command, Some(PROGRAM_LOOKUP_LIMIT)).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// THE SKEW A SINGLE VERSION NUMBER HIDES. Every program prints the release
/// version, so a tool server older than the hook's checker looked identical to
/// the current one, and a filing it wrote was refused with a reason that blamed
/// the agent. The build id (`serve::BUILD_ID`) tells two builds
/// apart: this runs the programs installed beside doctor and names the case
/// where they were not built from one source. `None` when they agree, or when
/// there is nothing to compare.
pub fn version_skew_line(bin_dir: &Path) -> Option<String> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let mut programs: Vec<(String, Option<String>)> = ["serve", "mcp"]
        .iter()
        .map(|name| (format!("{name}{suffix}"), version_output(&bin_dir.join(format!("{name}{suffix}")))))
        .collect();
    programs.push((format!("doctor{suffix}"), Some(serve::version_line("doctor"))));
    version_skew_words(&programs)
}

/// The words of the finding, from each program's `--version` output.
pub fn version_skew_words<S: AsRef<str>>(programs: &[(S, Option<String>)]) -> Option<String> {
    let mut with_id: Vec<(&str, &str)> = Vec::new();
    let mut without_id: Vec<&str> = Vec::new();
    for (name, output) in programs {
        let Some(output) = output else { continue };
        match serve::build_id_in(output) {
            Some(id) => with_id.push((name.as_ref(), id)),
            None => without_id.push(name.as_ref()),
        }
    }
    let first = with_id.first()?.1;
    let differ = with_id.iter().any(|(_, id)| *id != first);
    if !differ && without_id.is_empty() {
        return None;
    }
    // WHAT DECIDES WHETHER A FILING COUNTS is the machine-section renderer each
    // program prints, not the build id: programs of two
    // builds that render alike (a deliberate serve-only install) leave every
    // filing counting, so the line must not tell the owner to restart.
    let renderer_of = |name: &str| programs.iter().find(|(n, _)| n.as_ref() == name).and_then(|(_, out)| out.as_deref()).and_then(serve::renderer_in);
    let mut renderers: Vec<Option<u32>> = Vec::new();
    let mut parts: Vec<String> = with_id
        .iter()
        .map(|(name, id)| {
            let renderer = renderer_of(name);
            renderers.push(renderer);
            match renderer {
                Some(n) => format!("{name} is build {id} (renderer {n})"),
                None => format!("{name} is build {id} (prints no renderer)"),
            }
        })
        .collect();
    parts.extend(without_id.iter().map(|name| format!("{name} prints no build id (it is older than the others)")));
    renderers.extend(without_id.iter().map(|_| None));
    let known: Vec<u32> = renderers.iter().flatten().copied().collect();
    let apart = known.iter().any(|r| *r != known[0]);
    let all_known_and_alike = !apart && renderers.iter().all(|r| r.is_some());
    let verdict = if apart {
        "Renderers differ: a report filed by the program with the older renderer is on file and dead. Copy every program from one build into the folder (run install.exe again), then restart Claude."
    } else if all_known_and_alike {
        "Renderers match: evaluation filings count, so this does not hold your report. Restart Claude only when a \"tool server:\" line is also printed."
    } else {
        "Evaluation filings still count. Restart Claude only when a \"tool server:\" line is also printed."
    };
    Some(format!(
        "installed programs: {} - the programs come from different builds, which happens when a fix is installed into one program without a restart. {verdict}",
        parts.join(", ")
    ))
}

/// The lines about THOR programs that something calls and that are not on
/// disk (hooks, the tool server, the sidecars' programs and the scheduled
/// tasks), plus the ship that left no record. Empty when all is in place.
/// Reads Windows Defender's history only when something is missing, and only
/// as far as Windows lets this user read it.
pub fn program_lines(db: &Path, settings: Option<&Path>, mcp_json: Option<&Path>, bin_dir: Option<&Path>) -> Vec<String> {
    let xml = serve::missing_programs::scheduled_tasks_xml();
    let mut task_called = serve::missing_programs::task_programs(&xml, &|p| std::fs::read_to_string(p).ok());
    // The Task Scheduler is machine-wide: only a task that points at THIS
    // store's folder (the program lies in it, or the script names it) is this
    // memory's, never another install's.
    let folder = db.parent().map(|d| d.display().to_string().replace('\\', "/").to_lowercase()).unwrap_or_default();
    // THOR's programs usually sit in another folder than the memory (the download folder against
    // the data folder), so a program in that folder is this install's too.
    let programs = bin_dir.map(|d| d.display().to_string().replace('\\', "/").to_lowercase()).unwrap_or_default();
    task_called.retain(|program| task_is_this_memorys(program, &folder, &programs));
    let gone = match serve::missing_programs::find(db, settings, mcp_json, bin_dir, Some(&xml)) {
        Ok(gone) => gone,
        Err(why) => return vec![format!("programs: could not be checked, {why}")],
    };
    let detected = if gone.is_empty() || !cfg!(windows) { Vec::new() } else { serve::missing_programs::defender_names() };
    serve::missing_programs::words_for(&gone, &detected, cfg!(windows))
        .into_iter()
        .chain(ship_never_recorded_line(db, &task_called))
        .collect()
}
