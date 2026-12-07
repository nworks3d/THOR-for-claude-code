use super::*;

/// What one read of the tools folder found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolsRead {
    /// The listing has the fingerprint the caller already holds an overview
    /// for: no README was opened.
    Unchanged { fingerprint: String },
    Built { fingerprint: String, tool_count: usize, overview: String, findings: ToolsFindings, copies: Vec<ToolCopies> },
}

/// Read the tools folder. With `known` (the fingerprint of the overview the
/// caller already holds), a folder that has not changed costs a listing and
/// nothing more.
pub fn read_tools(root: &Path, known: Option<&str>) -> std::io::Result<ToolsRead> {
    let listing = list_tools_folder(root)?;
    let fingerprint = fingerprint(&listing);
    if known == Some(fingerprint.as_str()) {
        return Ok(ToolsRead::Unchanged { fingerprint });
    }
    let entries = read_summaries(root, &listing);
    let (overview, findings) = assemble(&root.display().to_string(), &entries, &listing.loose_scripts);
    let copies = read_declared(root, &listing);
    Ok(ToolsRead::Built { fingerprint, tool_count: entries.len(), overview, findings, copies })
}

// ------------------------------------------------------------------ cache

/// The overview kept beside the store, so a folder that has not changed costs
/// a listing and one that cannot be reached still has an answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsCache {
    /// The tools folder it was built for, as the settings spell it.
    pub tools: String,
    pub fingerprint: String,
    /// When it was built, as a unix time.
    pub built_at: i64,
    pub overview: String,
    #[serde(default)]
    pub findings: ToolsFindings,
    /// The files the READMEs say repos keep as copies (`outdated_copy_lines`).
    #[serde(default)]
    pub copies: Vec<ToolCopies>,
}

pub(crate) fn read_cache(db: &Path, tools_label: &str) -> Option<ToolsCache> {
    let text = std::fs::read_to_string(cache_path(db)).ok()?;
    serde_json::from_str::<ToolsCache>(text.trim_start_matches('\u{feff}')).ok().filter(|cache| cache.tools == tools_label)
}

pub(crate) fn write_cache(db: &Path, cache: &ToolsCache) {
    if let Ok(text) = serde_json::to_string(cache) {
        let _ = store_dir::write(&cache_path(db), text);
    }
}

/// The cached overview, said to be old: its first line gets the date it was
/// built and why it is not fresh.
pub(crate) fn mark_as_old(cache: &ToolsCache) -> String {
    let header = format!("Helper tools available in {}:", cache.tools);
    let date = time::iso8601_from_unix(cache.built_at);
    let date = date.get(..10).unwrap_or(&date);
    match cache.overview.strip_prefix(&header) {
        Some(rest) => format!(
            "Helper tools available in {} (list from {date}; the folder could not be reached just now):{rest}",
            cache.tools
        ),
        None => cache.overview.clone(),
    }
}

// ----------------------------------------------------------- the readers

/// The two disk reads, passed in as plain functions so a test can hand in one
/// that sleeps or fails.
#[derive(Clone, Copy)]
pub struct Readers {
    pub temp: fn(&Path) -> std::io::Result<Vec<TempEntry>>,
    pub tools: fn(&Path, Option<&str>) -> std::io::Result<ToolsRead>,
}

/// The real readers.
pub const READERS: Readers = Readers { temp: read_temp_folder, tools: read_tools };

// ---------------------------------------------------------- session start

/// What a session start adds to its block. Every part is `None` when nothing
/// is configured, when there is nothing to say, or when the folder could not
/// be read in time and there is no older answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartLines {
    pub temp_notice: Option<String>,
    pub tools_overview: Option<String>,
    pub tools_check: Option<String>,
}

impl StartLines {
    /// The lines in the order the block carries them.
    pub fn into_lines(self) -> Vec<String> {
        [self.temp_notice, self.tools_check, self.tools_overview].into_iter().flatten().collect()
    }
}

/// The session start's part of this feature. `for_owner` is false for a
/// headless run: it gets the tools overview (an agent can use it) but not the
/// notices, which are for the person and must not use up the day's showing.
/// `record` is false for a measurement run, which leaves no trace.
pub fn session_start_lines(db: &Path, now: i64, for_owner: bool, record: bool, limit: Duration, readers: &Readers) -> StartLines {
    let settings = settings(db);
    let mut lines = StartLines::default();
    if settings.is_empty() {
        return lines;
    }
    let deadline = Instant::now() + limit;

    // Both reads start before either is waited for, so they share one limit.
    // A temp folder that has already been reported today is not even read.
    let temp_job = settings
        .temp_until_live
        .clone()
        .filter(|_| for_owner && notices::due(db, NOTICE_PROJECT, TEMP_KIND, now, false))
        .map(|root| {
            let read = readers.temp;
            spawn(move || read(&root))
        });
    let tools_label = settings.tools.as_ref().map(|tools| tools.display().to_string());
    let cache = tools_label.as_deref().and_then(|label| read_cache(db, label));
    let tools_job = settings.tools.clone().map(|root| {
        let read = readers.tools;
        let known = cache.as_ref().map(|cache| cache.fingerprint.clone());
        spawn(move || read(&root, known.as_deref()))
    });

    let entries = temp_job.and_then(|job| job.wait(deadline)).and_then(|read| read.ok());
    if let Some(entries) = entries {
        let report = judge_temp(&entries, now, settings.temp_max_age_days);
        if !report.is_quiet() && notices::due(db, NOTICE_PROJECT, TEMP_KIND, now, record) {
            lines.temp_notice = report.session_line();
        }
    }

    let (Some(label), Some(job)) = (tools_label, tools_job) else { return lines };
    let findings = match job.wait(deadline).and_then(|read| read.ok()) {
        Some(ToolsRead::Built { fingerprint, overview, findings, copies, .. }) => {
            write_cache(db, &ToolsCache { tools: label.clone(), fingerprint, built_at: now, overview: overview.clone(), findings: findings.clone(), copies });
            lines.tools_overview = Some(overview);
            Some(findings)
        }
        Some(ToolsRead::Unchanged { .. }) => cache.map(|cache| {
            lines.tools_overview = Some(cache.overview);
            cache.findings
        }),
        // Not reached in time, or an error: the older answer, said to be old.
        None => {
            lines.tools_overview = cache.as_ref().map(mark_as_old);
            None
        }
    };
    if let Some(findings) = findings.filter(|f| for_owner && !f.is_empty()) {
        if notices::due(db, NOTICE_PROJECT, TOOLS_CHECK_KIND, now, record) {
            lines.tools_check = findings.session_line(&label);
        }
    }
    lines
}

// ----------------------------------------------------------------- doctor

/// What `doctor` says about the two folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoctorLines {
    /// Plain sentences for the short version: only what needs a look.
    pub notes: Vec<String>,
    /// One line per configured folder for the detailed report.
    pub detail: Vec<String>,
}

pub(crate) fn seconds(limit: Duration) -> String {
    match limit.as_secs().max(1) {
        1 => "1 second".to_string(),
        n => format!("{n} seconds"),
    }
}

/// Why a folder could not be read, in words for the person.
pub(crate) fn failure_reason(read: Option<std::io::Result<()>>, limit: Duration) -> String {
    match read {
        Some(Err(e)) => format!("could not be read ({e})"),
        _ => format!("did not answer within {}", seconds(limit)),
    }
}

/// A folder that could not be read: the sentence for the short version.
pub(crate) fn unreadable_note(what: &str, root: &str, reason: &str) -> String {
    format!(
        "your {what} folder ({root}) {reason}. Check that the folder is still there and, if it is on a network share, that the share is switched on and connected."
    )
}

/// Read both folders afresh (no cache) and say what is found.
pub fn doctor_lines(db: &Path, now: i64, limit: Duration, readers: &Readers) -> DoctorLines {
    let settings = settings(db);
    let mut out = DoctorLines::default();
    // A settings file nobody can read leaves both folders unset, which must not read as "not named".
    if let Err(why) = read_object_strict(db) {
        out.detail.push(format!("work folders: the settings file could not be read, so no folder is checked ({why})"));
        out.notes.push(format!(
            "the file that names your work folders could not be read ({why}). Until it is repaired or removed THOR checks neither folder."
        ));
    }
    let deadline = Instant::now() + limit;
    let temp = settings.temp_until_live.clone().map(|root| {
        let read = readers.temp;
        let label = root.display().to_string();
        (label, spawn(move || read(&root)))
    });
    let tools = settings.tools.clone().map(|root| {
        let read = readers.tools;
        let label = root.display().to_string();
        (label, spawn(move || read(&root, None)))
    });

    if let Some((label, job)) = temp {
        match job.wait(deadline) {
            Some(Ok(entries)) => {
                let report = judge_temp(&entries, now, settings.temp_max_age_days);
                out.detail.push(report.doctor_detail(&label));
                if !report.is_quiet() {
                    out.notes.push(format!(
                        "in your temp-until-live folder, {}. THOR deletes nothing: look at them and delete what you agree with.",
                        report.parts().join(", ")
                    ));
                }
            }
            failed => {
                let reason = failure_reason(failed.map(|read| read.map(|_| ())), limit);
                out.detail.push(format!("work folders: temp-until-live {label}: {reason}"));
                out.notes.push(unreadable_note("temp-until-live", &label, &reason));
            }
        }
    }
    if let Some((label, job)) = tools {
        match job.wait(deadline) {
            Some(Ok(ToolsRead::Built { tool_count, findings, .. })) => {
                out.detail.push(findings.doctor_detail(&label, tool_count));
                if !findings.is_empty() {
                    out.notes.push(format!(
                        "in your tools folder, {}. Next step: ask your assistant to tidy it, so that each tool has its own folder with a README whose first line says what it does.",
                        findings.parts().join("; ")
                    ));
                }
            }
            failed => {
                let reason = failure_reason(failed.map(|read| read.map(|_| ())), limit);
                out.detail.push(format!("work folders: tools {label}: {reason}"));
                out.notes.push(unreadable_note("tools", &label, &reason));
            }
        }
    }
    out
}
