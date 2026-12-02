use super::*;

pub(crate) fn short(hash: &str) -> &str {
    &hash[..hash.len().min(8)]
}

/// Component 6: which mode surface 4's meaning search (feature `semantic`)
/// runs in right now - the exact same line `serve status` prints (see
/// `serve::semantic_paths::mode_line`), so the two can never disagree about
/// what is active. Never opens the store: whether the mode is active or
/// falling back depends only on the binary's own compile flags and the
/// model directory, not on any particular store's content.
pub fn semantic_line(model_dir: Option<&Path>) -> String {
    serve::semantic_paths::mode_line(model_dir)
}

/// Project names the memory holds that are ONE name written two ways (case,
/// spaces, hyphens: 'Acme tool tracking' and 'Acme-tool-tracking'), one line
/// per name, each with the one thing to do. Silent when there are none. A
/// folder is resolved to the spelling that exists, so no new split opens
/// (`model::checkout::existing_scope_for`); the ones already there are the
/// owner's to join, and nothing is ever renamed or merged by THOR itself. Only
/// items the assistant can move count: THOR's own records (evaluation starts,
/// its open points) are left out, so a spelling only they use is no note.
pub fn split_scope_lines(db: &Path) -> Vec<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("split project names", &why)],
    };
    split_scope_words(&model::store::movable_scope_counts(&store))
}

/// `split_scope_lines` over the scopes and their item counts.
pub(crate) fn split_scope_words(scopes: &[(String, i64)]) -> Vec<String> {
    model::checkout::split_scopes(scopes)
        .into_iter()
        .map(|group| {
            // Keep the spelling with the most items (ties: the first by name).
            let keep = group.iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(name, _)| name.clone()).unwrap_or_default();
            let named: Vec<String> = group.iter().map(|(name, n)| format!("'{name}' ({n} item(s))")).collect();
            let others: Vec<String> = group.iter().filter(|(name, _)| *name != keep).map(|(name, _)| format!("'{name}'")).collect();
            format!(
                "project names: {} are one name written {} ways, so what is filed under one is not found under the other. THOR \
                 changed nothing. The one thing to do: tell your assistant to keep '{keep}' - it then moves the items of {} over \
                 to it one by one, each with a revise that sets project to '{keep}', and nothing is lost. Until then each folder \
                 is filed under the spelling its own name has, and a new item cannot open a third spelling.",
                named.join(" and "),
                match group.len() {
                    2 => "two".to_string(),
                    n => n.to_string(),
                },
                others.join(" and ")
            )
        })
        .collect()
}

/// Component 6: project keys held by live items that NO checkout under
/// `checkouts` resolves to - items that can never reach a pushed surface
/// because nothing answers to their name.
///
/// WHY THIS LINE EXISTS. Three separate defects had exactly
/// one shape: an item named a project that resolution could not produce.
/// The global tier stored as a project called "global"; 1.0's marker file
/// name that 2.0 never read; a linked worktree resolving to its own slug.
/// All three were invisible from every surface - a rule scoped out looks
/// exactly like a rule that never matched. This turns that class from
/// silent into a line anyone can read.
pub fn orphan_projects_line(db: &Path, checkouts: Option<&Path>) -> String {
    let Ok(store) = open_store(db) else {
        return "project keys: store unreadable, not checked".to_string();
    };
    let items = live_items_of(&store, db);
    let held: Vec<String> = items
        .iter()
        .filter(|li| li.item.kind.can_fire())
        .filter_map(|li| li.item.project.clone())
        .collect();
    if held.is_empty() {
        return "project keys: every fireable item is global, nothing to check".to_string();
    }

    let Some(root) = checkouts else {
        let distinct: std::collections::BTreeSet<&str> = held.iter().map(String::as_str).collect();
        return format!(
            "project keys: {} distinct key(s) in use; pass --checkouts <dir> to check that a real checkout answers to each one",
            distinct.len()
        );
    };

    let mut resolvable: std::collections::BTreeSet<String> = Default::default();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(key) = serve::project::resolve_project(&path) {
                    resolvable.insert(key);
                }
            }
        }
    }
    let orphans = serve::project::orphaned_project_keys(held.iter().map(String::as_str), &resolvable);
    if orphans.is_empty() {
        return format!(
            "project keys: every key in use resolves to a checkout under {}",
            root.display()
        );
    }
    let detail: Vec<String> = orphans.iter().map(|(k, n)| format!("{k} ({n} item(s))")).collect();
    format!(
        "project keys: {} key(s) that no checkout under {} answers to, so their items only ever answer a lookup and never fire at a moment: {}",
        orphans.len(),
        root.display(),
        detail.join(", ")
    )
}

/// The working copy each project is registered at (`install.exe
/// --register-root`, or the per-project install), one line per project -
/// its folder, since when, where it was before a move, and what is wrong with
/// it when the registration can no longer be used - then one line naming the
/// projects that own rules but have no registered working copy yet, with the
/// command that registers one (always with `--db`, F7).
///
/// WHY DOCTOR SHOWS THIS. The first registration of a project is first-come
/// (N11): whoever runs the command first fixes the path. A registration that
/// nobody ever sees is one nobody can correct, so every registration is
/// listed here, and at the session start for seven days after it is made.
pub fn working_copy_lines(db: &Path) -> Vec<String> {
    let Ok(store) = open_store(db) else {
        return vec!["working copies: store unreadable, not checked".to_string()];
    };
    let items = live_items_of(&store, db);
    let mut registered: std::collections::BTreeSet<String> = Default::default();
    let mut owners: std::collections::BTreeMap<String, usize> = Default::default();
    for li in items.iter() {
        let key = li
            .id
            .strip_prefix("project-")
            .and_then(|rest| rest.strip_suffix("-opened-by-install").or_else(|| rest.strip_suffix("-root-by-install")));
        if let Some(key) = key {
            registered.insert(key.to_string());
        }
        if li.item.kind.can_fire() {
            if let Some(project) = &li.item.project {
                *owners.entry(project.clone()).or_default() += 1;
            }
        }
    }
    // A record retracted before this build is not live, but its fallback
    // record is - and a project that owns rules is asked about either way.
    registered.extend(owners.keys().cloned());

    let mut lines = Vec::new();
    let mut unregistered: Vec<String> = Vec::new();
    for key in &registered {
        let regs = model::store::registrations_for_machine(&store, key, &model::machine::current_machine_id());
        let Some(last) = regs.last() else {
            if let Some(n) = owners.get(key) {
                unregistered.push(format!("{key} ({n} rule(s))"));
            }
            continue;
        };
        let since = last.at.as_deref().map(|t| t.chars().take(10).collect::<String>()).unwrap_or_else(|| "an unknown date".to_string());
        let mut line = format!("working copy: {key} -> {} (registered {since})", last.root);
        if let Some(prev) = regs.iter().rev().nth(1).filter(|p| p.root != last.root) {
            line.push_str(&format!(", moved from {}", prev.root));
        }
        if let Err(problem) = serve::project::validate_checkout(Path::new(&last.root), key) {
            line.push_str(&format!(" - NOT USABLE: {problem}"));
        }
        lines.push(line);
    }
    if !unregistered.is_empty() && thor_core::copy_mode::is_copy(db) {
        // A copy has one writer, the main machine: it cannot record a working copy itself.
        lines.push(format!(
            "working copies: NOTE (optional, nothing is wrong): this is a read-only copy, so {} project(s) have no registered working copy here: {}. Their file checks cannot be tried on this machine. To change that, run THOR's install with --register-root --per-machine inside a project's folder; it prints one line to run on the main machine",
            unregistered.len(),
            unregistered.join(", ")
        ));
    } else if !unregistered.is_empty() {
        lines.push(format!(
            "working copies: {} project(s) own rules but have no registered working copy: {} - run {} from inside \
             each one's checkout (a project not on this machine needs nothing)",
            unregistered.len(),
            unregistered.join(", "),
            model::store::register_command_for(Some(db))
        ));
    }
    if lines.is_empty() {
        lines.push("working copies: no project has one registered, and no project owns a rule".to_string());
    }
    lines
}

/// Standing rules that do not fit in the session start block, per registered
/// project. ONE line: in how many registered projects some do not fit, and the
/// smallest and largest hidden count; silent when everything fits everywhere.
/// With `full`, one more line per project names the hidden rules.
///
/// THE SAME FUNCTION THE SESSION START USES (`serve::session_start::
/// render_for_project`, which runs the hook's own selection, ranking and
/// fitting), never a second implementation, so it reports what a real start hides.
pub fn standing_rules_overflow_lines(db: &Path, full: bool) -> Vec<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("standing rules overflow", &why)],
    };
    let machine = model::machine::current_machine_id();
    let mut projects: std::collections::BTreeSet<String> = Default::default();
    for li in live_items_of(&store, db).iter() {
        let key = li
            .id
            .strip_prefix("project-")
            .and_then(|rest| rest.strip_suffix("-opened-by-install").or_else(|| rest.strip_suffix("-root-by-install")));
        if let Some(key) = key {
            projects.insert(key.to_string());
        }
        if li.item.kind.can_fire() {
            projects.extend(li.item.project.clone());
        }
    }
    let now = serve::time::now_unix();
    let start = serve::session_start::DoctorStart::load(&store, db);
    let mut cut: Vec<(String, Vec<String>)> = Vec::new();
    let mut registered = 0usize;
    for key in &projects {
        if model::store::registrations_for_machine(&store, key, &machine).is_empty() {
            continue;
        }
        registered += 1;
        if let Some(r) = serve::session_start::render_for_project(&start, db, Some(key), now).filter(|r| r.hidden > 0) {
            cut.push((key.clone(), r.hidden_ids));
        }
    }
    if cut.is_empty() {
        return Vec::new();
    }
    let smallest = cut.iter().map(|(_, ids)| ids.len()).min().unwrap_or(0);
    let largest = cut.iter().map(|(_, ids)| ids.len()).max().unwrap_or(0);
    let mut lines = vec![format!(
        "standing rules: in {} of {registered} registered project(s), some standing rules do not fit in the session start block \
         (smallest {smallest}, largest {largest} hidden in one project, as a session start there would). The block names \
         them, and the get tool opens one{}",
        cut.len(),
        if full { "; the ids per project follow" } else { "; run doctor with --full to list the ids per project" }
    )];
    if full {
        for (key, ids) in &cut {
            lines.push(format!("standing rules not shown at a session start in '{key}' ({}): {}", ids.len(), ids.join(", ")));
        }
    }
    lines
}

/// Same-file pairs of live Rule/Orientation checks whose proofs currently
/// disagree - one comes back `Holds`, the other `Fails`, on the exact same
/// file, right now. See `serve/examples/check_contradictions.rs`'s own "(b)
/// BOTH RUNNABLE, DISAGREEING NOW" for the full definition this line shares:
/// neither side may be `CannotRun` (the absence of information - a missing
/// file, usually a different checkout - never a disagreement, see `model::
/// check::Outcome`'s own doc comment), and this says nothing about whether
/// the two checks could ever coexist in principle. That structural question
/// - can they NEVER both hold, regardless of the file's content - is GROUND
///   29's own job (`model::gate::opposing_literals`), refused at write time;
///   this line answers a narrower, purely empirical one about right now, and
///   on purpose does NOT feed the write gate either way: a false alarm here is
///   exactly as expensive as one at write time, and this signal is measured
///   against the file as it happens to stand today, never proven the way
///   GROUND 29's structural test is.
///
/// PROJECT RESOLUTION is identical to `decay_check`'s own: every immediate
/// subdirectory of `checkouts` is handed to `serve::project::resolve_
/// project`, and a GLOBAL item (`project: None`) is skipped entirely - it
/// names no single checkout to run its check against, the same restriction
/// `decay_check` already places on itself, for the identical reason.
///
/// SILENT AT ZERO, the same convention `judgement_debt_line` above already
/// uses: a store with nothing disagreeing is not a finding, and a permanent
/// "0 pairs" line on every quiet run would be exactly the noise that trains
/// a reader to stop reading this report. Also silent (never a separate error
/// line) when the store cannot be opened or `checkouts` was not given - the
/// same fails-open stance `judgement_debt_line` takes; decay/crowding/
/// orphan-projects above already say, once, whether `--checkouts` was
/// resolved at all, so a fourth line repeating that would only be noise.
///
/// before this line existed:
/// 0 same-file pairs disagree right now - see `serve/examples/
/// check_contradictions.rs`'s own phase-1 report for the full count this was
/// built from (357 checked items, 323 naming a file, 265 same-file pairs).
pub fn contradiction_line(db: &Path, checkouts: Option<&Path>) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("contradictions", &why)),
    };
    let root = checkouts?;

    let roots = checkout_roots(&store, root);

    let mut by_file: std::collections::BTreeMap<(String, String), Vec<model::item::Check>> = Default::default();
    for li in live_items_of(&store, db).iter() {
        if !li.item.kind.can_fire() {
            continue; // only Rule/Orientation can ever carry a check (gate::declare ground 12)
        }
        let Some(project) = li.item.project.clone() else { continue };
        let Some(check) = li.item.check.clone() else { continue };
        let Some(path) = model::check::named_path(&check) else { continue };
        let path = model::normalize::normalize_target(path);
        by_file.entry((project, path)).or_default().push(check);
    }

    let mut disagreeing = 0usize;
    for ((project, _path), checks) in &by_file {
        let Some(base) = roots.get(project) else { continue };
        let decided = |o: model::check::Outcome| matches!(o, model::check::Outcome::Holds | model::check::Outcome::Fails);
        // Each check is run once, however many pairs it is in.
        let outcomes: Vec<model::check::Outcome> = checks.iter().map(|check| model::check::run(check, base)).collect();
        for (i, &outcome_a) in outcomes.iter().enumerate() {
            for &outcome_b in &outcomes[i + 1..] {
                if decided(outcome_a) && decided(outcome_b) && outcome_a != outcome_b {
                    disagreeing += 1;
                }
            }
        }
    }

    if disagreeing == 0 {
        return None;
    }
    Some(format!(
        "contradictions: {disagreeing} same-file pair(s) of live notes have proofs that cannot both be \
         true right now - see serve/examples/check_contradictions.rs for the full list; a measured \
         disagreement on the file as it stands today, not a proof the two could never coexist"
    ))
}
