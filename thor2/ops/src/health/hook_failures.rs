use super::*;

/// What the session transcripts and the Windows Code Integrity log say about hooks Claude
/// Code could not start in the last `HOOK_FAILURE_DAYS` days. Read ONCE per doctor run (the
/// transcripts of a week are slow to read) and used twice: the short summary says PROBLEM
/// with the next step, and the long report keeps its detailed line.
#[derive(Default)]
pub struct HookFailures {
    pub(crate) faults: Vec<serve::hook_faults::Scanned>,
    pub(crate) blocks: Vec<i64>,
    /// Why the Windows event log could not be read, when it could not.
    pub(crate) blocks_unchecked: Option<String>,
}

impl HookFailures {
    /// Read the transcripts under `serve::claude_dirs::projects_dir()` and the Code Integrity log.
    pub fn scan(now_unix: i64) -> HookFailures {
        let (blocks, blocks_unchecked) = match code_integrity_blocks(now_unix - HOOK_FAILURE_DAYS * 86_400) {
            Ok(blocks) => (blocks, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        HookFailures { blocks_unchecked, ..HookFailures::scan_in(serve::claude_dirs::projects_dir().as_deref(), blocks, now_unix) }
    }

    /// `scan` for transcripts under `root` and the block times already read.
    pub fn scan_in(root: Option<&Path>, blocks: Vec<i64>, now_unix: i64) -> HookFailures {
        let since = now_unix - HOOK_FAILURE_DAYS * 86_400;
        let faults = root
            .map(|root| serve::hook_faults::faults_since(root, since))
            .unwrap_or_default()
            .into_iter()
            .filter(|f| serve::eval_filing::unix_of_timestamp(&f.fault.at).is_some_and(|at| at >= since))
            .collect();
        HookFailures { faults, blocks, blocks_unchecked: None }
    }

    /// The detailed line of the long report; `None` when there is nothing to say.
    pub fn line(&self) -> Option<String> {
        let words = hook_failures_words(&self.faults, &self.blocks);
        let Some(why) = &self.blocks_unchecked else { return words };
        let unchecked = could_not_check("windows code integrity log", why);
        Some(match words {
            Some(words) => format!("{words} {unchecked}"),
            None => unchecked,
        })
    }

    /// The sentence of the short summary: a hook that could not start, or a THOR program that
    /// Windows blocked, is a PROBLEM, because the memory was silent at those moments. A
    /// failure the machine caused (it was suspending or shutting down) is not: it is said apart
    /// in the long line and needs nothing done.
    pub fn problem_words(&self) -> Option<String> {
        let own: Vec<&serve::hook_faults::Scanned> = self.faults.iter().filter(|f| !f.fault.host_wide).collect();
        let mut parts: Vec<String> = Vec::new();
        if let Some(last) = own.iter().max_by(|a, b| a.fault.at.cmp(&b.fault.at)) {
            parts.push(format!(
                "Claude Code could not start the part of THOR that speaks up by itself {} time(s) in the last {HOOK_FAILURE_DAYS} days (the last at {})",
                own.len(),
                last.fault.at
            ));
        }
        if let Some(last) = self.blocks.iter().max() {
            parts.push(format!(
                "Windows blocked a THOR program {} time(s) in the last {HOOK_FAILURE_DAYS} days (the last at {})",
                self.blocks.len(),
                serve::time::iso8601_from_unix(*last)
            ));
        }
        if parts.is_empty() {
            return None;
        }
        Some(format!(
            "{}, so the memory stayed silent at those moments. Next step: ask your assistant to read the line a little below that names the program and the reason, and to take you through it.",
            parts.join("; ")
        ))
    }
}

/// How far back the hook failure line looks.
pub(crate) const HOOK_FAILURE_DAYS: i64 = 7;

/// Whether a Windows Code Integrity message names one of THOR's programs.
#[cfg(any(windows, test))]
pub(crate) fn names_a_thor_program(message: &str) -> bool {
    let message = message.to_ascii_lowercase().replace('/', "\\");
    ["\\thor2\\", "\\serve.exe", "\\mcp.exe", "\\doctor.exe"].iter().any(|name| message.contains(name))
}

/// The `unix|message` lines the Code Integrity reader prints, as the times of
/// those inside the span that name a THOR program.
#[cfg(any(windows, test))]
pub(crate) fn parse_code_integrity_events(text: &str, since_unix: i64) -> Vec<i64> {
    text.lines()
        .filter_map(|line| {
            let (at, message) = line.split_once('|')?;
            let at: i64 = at.trim().parse().ok()?;
            (at >= since_unix && names_a_thor_program(message)).then_some(at)
        })
        .collect()
}

/// How many of the newest code-integrity events one reading asks Windows for.
#[cfg(windows)]
const EVENT_LOG_MAX_EVENTS: u32 = 500;

/// How long doctor waits for the Windows event log before it reports nothing.
#[cfg(windows)]
const EVENT_LOG_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The times of Windows Code Integrity block events (event 3077) naming a
/// THOR program since `since_unix`. The log is readable without admin rights;
/// a log that cannot be read is an `Err`, and a log with no such event is an empty list. On
/// other systems there is no such log, so the list is empty.
#[cfg(windows)]
pub(crate) fn code_integrity_blocks(since_unix: i64) -> Result<Vec<i64>, String> {
    // "No events match" is the normal empty answer; every other failure ends the script with an error.
    let script = "try { Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-CodeIntegrity/Operational'; Id=3077} -MaxEvents MAX_EVENTS -ErrorAction Stop | ForEach-Object { ([DateTimeOffset]$_.TimeCreated).ToUnixTimeSeconds().ToString() + '|' + ($_.Message -replace '\\s+', ' ') } } catch { if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { exit 0 }; [Console]::Error.WriteLine($_.Exception.Message); exit 1 }";
    let script = script.replace("MAX_EVENTS", &EVENT_LOG_MAX_EVENTS.to_string());
    let text = super::program_versions::powershell_text(&script, EVENT_LOG_LIMIT)?;
    Ok(parse_code_integrity_events(&text, since_unix))
}

#[cfg(not(windows))]
pub(crate) fn code_integrity_blocks(_since_unix: i64) -> Result<Vec<i64>, String> {
    Ok(Vec::new())
}

/// How often a Stop ran out of its time for upkeep (`serve::stop_budget`). The
/// steps it skipped are done at the next Stop, so this is information, not a
/// fault; it says so, and names the step that was cut first at the latest one.
/// Silent when it never happened.
pub fn stop_budget_line(db: &Path) -> Option<String> {
    let skips = serve::stop_budget::read(db);
    if skips.count == 0 {
        return None;
    }
    Some(format!(
        "stop upkeep: {} Stop(s) ran out of their {} seconds and left the rest of the upkeep for the next one (last: {}, cut at '{}'); nothing is lost",
        skips.count,
        serve::stop_budget::STOP_UPKEEP_BUDGET.as_secs(),
        serve::time::iso8601_from_unix(skips.last_at),
        skips.last_step
    ))
}

/// The words of the finding, from the failures found and the Code Integrity
/// block times.
pub fn hook_failures_words(faults: &[serve::hook_faults::Scanned], blocks: &[i64]) -> Option<String> {
    // A failure the machine caused (a hook of another program failed at the
    // same moment: sleep or shutdown) is said apart and is never THOR's.
    let (host_wide, faults): (Vec<&serve::hook_faults::Scanned>, Vec<&serve::hook_faults::Scanned>) =
        faults.iter().partition(|f| f.fault.host_wide);
    let mut parts: Vec<String> = Vec::new();
    if let Some(last) = faults.iter().max_by(|a, b| a.fault.at.cmp(&b.fault.at)) {
        parts.push(format!(
            "hook launch failures: {} in the last {HOOK_FAILURE_DAYS} days, the last at {} ({}, exit {}: {}) - the output of that hook never reached the session, so THOR was silent for it",
            faults.len(),
            last.fault.at,
            last.fault.hook_event,
            last.fault.exit_code,
            last.cause
        ));
    }
    if let Some(last) = blocks.iter().max() {
        parts.push(format!(
            "Windows Code Integrity blocked a THOR program {} time(s) in the last {HOOK_FAILURE_DAYS} days, the last at {}",
            blocks.len(),
            serve::time::iso8601_from_unix(*last)
        ));
    }
    let mut out = String::new();
    if !parts.is_empty() {
        out = format!(
            "{}. THOR cannot change Windows security settings itself. The assistant takes the person through the few clicks in Windows Security (or the antivirus) that allow the program; after that the person needs to restart Claude Code once.",
            parts.join("; ")
        );
    }
    if let Some(last) = host_wide.iter().max_by(|a, b| a.fault.at.cmp(&b.fault.at)) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!(
            "{} hook(s) {} (in the last {HOOK_FAILURE_DAYS} days, the last at {}, {}, exit {}): a hook of another program failed at the same moment, so the machine was suspending or shutting down. Nothing to do.",
            host_wide.len(),
            model::store::HOST_WIDE_WORDS,
            last.fault.at,
            last.fault.hook_event,
            last.fault.exit_code
        ));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}
