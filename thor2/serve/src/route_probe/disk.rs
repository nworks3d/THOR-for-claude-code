use super::*;

/// The script files shell calls run, read from the disk NOW (what the hook
/// would read): by normalised path, the needles (by index) each holds. A path
/// that cannot be read is absent, and so is every path on a share that did not
/// answer.
#[derive(Default)]
pub struct DiskScripts {
    by_path: HashMap<String, Vec<usize>>,
}

/// How many distinct script paths one probe tries to read.
pub(crate) const MAX_DISK_PATHS: usize = 4000;

/// The share a path lives on (`//server/share`), so one dead share is asked
/// once.
pub(crate) fn share_of(key: &str) -> Option<String> {
    let rest = key.strip_prefix("//")?;
    let mut parts = rest.split('/');
    Some(format!("//{}/{}", parts.next()?, parts.next().unwrap_or("")))
}

/// What the script of segment `seg` of `row` resolves to, the way the hook
/// resolves it (`script_routes::script_path`, against the call's own `cwd`).
pub(crate) fn resolved(row: &CallRow, seg: &model::shell::Segment, script: &str) -> Option<PathBuf> {
    let cwd = (!row.cwd.is_empty()).then(|| Path::new(row.cwd.as_str()));
    script_path(script, seg.dir.as_deref(), seg.dir != seg.any_cd_dir, cwd)
}

/// The scripts the shell calls in `calls` run that are on the disk now, read
/// the way the hook reads them, and which of `needles` each holds. Stops at
/// `deadline`; a read that does not answer in time marks its whole share dead.
pub fn disk_scripts(calls: &[CallRow], needles: &[String], deadline: Option<Instant>) -> DiskScripts {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for row in calls.iter().filter(|r| is_shell(&r.tool)) {
        let Some(command) = row.input.get("command").and_then(|c| c.as_str()) else { continue };
        let lower = command.to_lowercase();
        if !SCRIPT_EXTENSIONS.iter().any(|e| lower.contains(e)) {
            continue;
        }
        for seg in model::shell::call_segments(&row.tool, command).iter().filter(|s| !s.remote && !s.tool) {
            let Some(script) = script_of(seg) else { continue };
            let Some(path) = resolved(row, seg, &script) else { continue };
            if seen.insert(key_of(&path)) {
                paths.push(path);
            }
        }
        if paths.len() >= MAX_DISK_PATHS {
            break;
        }
    }
    let mut out = DiskScripts::default();
    let mut dead_shares: std::collections::HashSet<String> = std::collections::HashSet::new();
    for path in paths {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        let key = key_of(&path);
        let share = share_of(&key);
        if share.as_ref().is_some_and(|s| dead_shares.contains(s)) {
            continue;
        }
        let wait = deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
            .unwrap_or(crate::script_routes::BUDGET)
            .min(crate::script_routes::BUDGET);
        let target = path.clone();
        match crate::work_folders::within(wait, move || crate::script_routes::read_script(&target)) {
            None => {
                dead_shares.extend(share);
            }
            Some(None) => {}
            Some(Some(text)) => {
                let text = text.to_lowercase();
                let hits = (0..needles.len()).filter(|n| text.contains(&needles[*n])).collect();
                out.by_path.insert(key, hits);
            }
        }
    }
    out
}

/// [`probe`] that stops at `deadline`. The second answer is how many of the
/// calls it looked at when it stopped early, `None` when it saw them all.
pub fn probe_within(store: &EventStore, calls: &[CallRow], deadline: Option<Instant>) -> anyhow::Result<(Vec<RouteGap>, Option<usize>)> {
    probe_with(store, calls, deadline, &DiskScripts::default())
}

/// One script a shell call runs that holds a needle: where it is, which
/// needles, and whether the hook reaches it.
pub(crate) struct ScriptHit {
    path: String,
    hits: Vec<usize>,
    reach: Reach,
}

/// The clock is looked at once per this many calls.
const CALLS_PER_CLOCK_CHECK: usize = 16;

/// [`probe_within`] with the script files read from the disk (`disk_scripts`):
/// a script on the disk decides over what the Write record says it held, and
/// is one the hook reaches now.
pub fn probe_with(store: &EventStore, calls: &[CallRow], deadline: Option<Instant>, disk: &DiskScripts) -> anyhow::Result<(Vec<RouteGap>, Option<usize>)> {
    let rules = rules_of(store)?;
    if rules.is_empty() {
        return Ok((Vec::new(), None));
    }
    let out_of_time = |seen: usize| seen.is_multiple_of(CALLS_PER_CLOCK_CHECK) && deadline.is_some_and(|d| Instant::now() >= d);
    let needles = needles_of(&rules);
    // The content written by Write and Edit calls, by full path: the fallback
    // for a script that is no longer on the disk.
    let mut written = Written::default();
    for (seen, row) in calls.iter().enumerate() {
        if out_of_time(seen) {
            return Ok((Vec::new(), Some(0)));
        }
        if !is_writer(&row.tool) {
            continue;
        }
        if let Some(path) = row.input.get("file_path").and_then(|p| p.as_str()) {
            written.add(path, &call_text(row));
        }
    }
    // Which needles each written file holds, once; only the names of the files
    // that hold any are worth looking for in a command.
    let mut hot_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (key, file) in written.files.iter_mut() {
        file.hits = (0..needles.len()).filter(|n| file.content.contains(&needles[*n])).collect();
        file.content = String::new();
        if !file.hits.is_empty() {
            hot_names.insert(file_name_of(key));
        }
    }
    // Per rule and literal: how many calls, and the newest one. The example and
    // the `revise` text are built once at the end, not for every call.
    let mut found: BTreeMap<(usize, usize), Found> = BTreeMap::new();
    // The working copy of each rule's project, read once: a relative anchor reaches a file only inside it.
    let mut roots: std::collections::HashMap<Option<String>, Option<PathBuf>> = std::collections::HashMap::new();
    for (seen, row) in calls.iter().enumerate() {
        if out_of_time(seen) {
            return Ok((gaps_of(store, &rules, calls, found), Some(seen)));
        }
        let text = call_text(row);
        let named: Vec<bool> = needles.iter().map(|n| text.contains(n)).collect();
        let writes_script = is_writer(&row.tool)
            && row.input.get("file_path").and_then(|p| p.as_str()).is_some_and(|p| {
                let flat = p.replace('\\', "/").to_lowercase();
                SCRIPT_EXTENSIONS.iter().any(|e| flat.ends_with(e))
            });
        // The shell call read as a command, once and only when needed.
        let command = row.input.get("command").and_then(|c| c.as_str());
        let mut segments: Option<Vec<model::shell::Segment>> = None;
        // The scripts this shell call really executes that hold a needle.
        let mut scripts: Vec<ScriptHit> = Vec::new();
        if is_shell(&row.tool) && (!hot_names.is_empty() || !disk.by_path.is_empty()) {
            let lower = command.unwrap_or("").to_lowercase();
            if SCRIPT_EXTENSIONS.iter().any(|e| lower.contains(e)) {
                let run: Vec<(String, Option<PathBuf>)> = segments_of(&mut segments, &row.tool, command)
                    .iter()
                    .filter(|s| !s.remote && !s.tool)
                    .filter_map(|seg| script_of(seg).map(|script| (script.clone(), resolved(row, seg, &script))))
                    .collect();
                for (script, path) in run {
                    // A script on the disk now decides: the hook reads it.
                    if let Some(path) = &path {
                        if let Some(hits) = disk.by_path.get(&key_of(path)) {
                            if !hits.is_empty() {
                                scripts.push(ScriptHit { path: path.to_string_lossy().replace('\\', "/"), hits: hits.clone(), reach: Reach::Now });
                            }
                            continue;
                        }
                    }
                    let why = match path {
                        None => "the script's path holds a variable or a glob, or its folder cannot be told",
                        Some(_) => "the script is not on the disk any more (what it held comes from the record of what was written)",
                    };
                    for file in written.find(&script).into_iter().filter(|f| !f.hits.is_empty()) {
                        scripts.push(ScriptHit { path: file.path.clone(), hits: file.hits.clone(), reach: Reach::Cannot(why) });
                    }
                }
            }
        }
        // What the hook would see: with its moments (costly to work out) only
        // for a rule bound to a moment, else the targets alone.
        let mut targets_input: Option<ServeInput> = None;
        let mut full_input: Option<ServeInput> = None;
        for (r, (_, item, lits)) in rules.iter().enumerate() {
            for (h, lit) in lits.iter().enumerate() {
                let needle = lit.text.to_lowercase();
                let Some(n) = needles.iter().position(|x| *x == needle) else { continue };
                let via = scripts.iter().find(|f| f.hits.contains(&n));
                // Only two kinds of call are a route: a shell call that runs a
                // script with the host in it, and a Write or Edit that puts
                // the host into a script. A mention of the host in a command,
                // a brief, a tool argument or a document is only text.
                let writes_it_into_script = named[n] && writes_script;
                if via.is_none() && !writes_it_into_script {
                    continue;
                }
                let needs_moments = item.bindings.iter().any(|b| matches!(b, Binding::Moment(_)));
                let slot = if needs_moments { &mut full_input } else { &mut targets_input };
                if slot.is_none() {
                    *slot = if needs_moments { input_of(row) } else { targets_of(row) };
                }
                let Some(call_input) = slot.as_ref() else { continue };
                let root = roots.entry(item.project.clone()).or_insert_with(|| model::store::project_root_for(store, item.project.as_deref()));
                if reached(item, call_input, segments_of(&mut segments, &row.tool, command), root.as_deref()) {
                    continue;
                }
                let reach = via.map(|f| f.reach).unwrap_or(Reach::Later);
                let entry = found.entry((r, h)).or_insert(Found { calls: 0, t: i64::MIN, at: seen, via_script: None, reach });
                entry.calls += 1;
                if row.t >= entry.t {
                    entry.t = row.t;
                    entry.at = seen;
                    entry.via_script = via.map(|f| f.path.clone());
                    entry.reach = reach;
                }
            }
        }
    }
    Ok((gaps_of(store, &rules, calls, found), None))
}
