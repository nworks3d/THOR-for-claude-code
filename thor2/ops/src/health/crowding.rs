use super::*;

pub fn crowding_line(db: &Path, checkouts: Option<&Path>, full: bool) -> String {
    let Ok(store) = open_store(db) else {
        return "crowding: store unreadable, not checked".to_string();
    };
    let Some(root) = checkouts else {
        return "crowding: pass --checkouts <dir> to see how many facts never win a place".to_string();
    };

    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return not_checked("crowding", &why),
    };
    let roots = checkout_roots(&store, &live, root);
    // Loaded ONCE for every probe below - see `serve::serve_with_decay`'s own
    // doc comment for the day this loop's own command anchors doubled this
    // line's runtime by re-folding an unchanging log per probe.
    let decay = serve::decay::DecayContext::load(&store);
    let mut prober = Prober::new(&store, &decay);
    let mut text = project_crowding_text(&live, &roots, &mut prober, full);
    let global = global_crowding_lines(&live, &roots, &mut prober, full);
    if !global.is_empty() {
        text.push('\n');
        text.push_str(&global.join("\n"));
    }
    if let Some(why) = &prober.failure {
        return not_checked("crowding", why);
    }
    text
}

/// What one crowding probe found: the id of every item that applies at the
/// probed trigger, in rank order, and the ids the block would actually show.
pub(crate) struct Probe {
    pub(crate) all: Vec<String>,
    pub(crate) shown: std::collections::HashSet<String>,
}

/// Probes anchors the way the runtime would serve them (`serve_with_decay`),
/// for the crowding report.
///
/// Every anchor of the store is probed, so the cost of one probe is paid once per
/// anchor, and almost none of that cost is ranking: a probe reads and parses its
/// candidate pool and builds its input by parsing the command or path, and neither
/// depends on the project being probed. The pool depends only on the input's moments and
/// target kinds (`live::candidate_pool_key`) and the input only on the anchor,
/// so each is built once and reused. The ranking is `serve_from_candidates`,
/// the same code `serve_with_decay` runs.
pub(crate) struct Prober<'a> {
    pub(crate) store: &'a EventStore,
    pub(crate) decay: &'a serve::decay::DecayContext,
    /// (is a command, the anchor) -> the input for it, no project yet.
    pub(crate) inputs: std::collections::HashMap<(bool, String), serve::input::ServeInput>,
    pub(crate) pools: std::collections::HashMap<(Vec<String>, Vec<String>), Vec<serve::live::LiveItem>>,
    /// Why a candidate pool could not be read, when one could not: every probe after it is
    /// then not a real answer, so the report says "could not be checked" instead.
    pub(crate) failure: Option<String>,
}

impl<'a> Prober<'a> {
    pub(crate) fn new(store: &'a EventStore, decay: &'a serve::decay::DecayContext) -> Self {
        Prober { store, decay, inputs: Default::default(), pools: Default::default(), failure: None }
    }

    /// What a command (`is_command`) or a file anchor serves in `project`.
    pub(crate) fn probe(&mut self, is_command: bool, anchor: &str, project: &str) -> Probe {
        let mut input = self
            .inputs
            .entry((is_command, anchor.to_string()))
            .or_insert_with(|| {
                let mut input = serve::input::ServeInput::default();
                if let Some((tool, _)) = model::shell::helper_condition(anchor) {
                    // `<tool> <field>=<helper>` is a place of the tool, probed as a call to a helper.
                    input.add_tool_name(tool);
                    input.assume_helper();
                } else if is_command {
                    input.add_command(anchor);
                } else {
                    input.add_file(anchor);
                }
                input
            })
            .clone();
        // The project is what `rank::select` filters on. Leaving it out serves
        // only global items and makes every pool look empty.
        input.project = Some(project.to_string());
        let store = self.store;
        let failure = &mut self.failure;
        let pool = self.pools.entry(serve::live::candidate_pool_key(&input)).or_insert_with(|| {
            serve::live::candidates_for(store, &input).unwrap_or_else(|e| {
                failure.get_or_insert(format!("{e:#}"));
                Vec::new()
            })
        });
        let served = serve::serve_from_candidates(pool, &input, self.decay);
        Probe {
            all: served.all.iter().map(|r| r.id.clone()).collect(),
            shown: served.selection.shown.iter().map(|r| r.id.clone()).collect(),
        }
    }
}

/// The crowding report for items that belong to a project: each is probed at
/// its own anchors, in its own project. A GLOBAL item is not probed here -
/// see `global_crowding_lines`.
pub(crate) fn project_crowding_text(
    live: &[serve::live::LiveItem],
    roots: &std::collections::BTreeMap<String, std::path::PathBuf>,
    prober: &mut Prober,
    full: bool,
) -> String {
    // Every distinct anchor that resolves, and the pool it stands for.
    let mut anchors: std::collections::BTreeSet<(String, String)> = Default::default();
    // Every distinct COMMAND binding value of a live item whose project resolves to one of the
    // checkouts above. A command is probed the same way a Path anchor is, with nothing on disk
    // to check for existence against: it is text a Rule/Orientation names, never a file.
    // Probing files only would miss a crowd at a command: `serve why --command ...` can show
    // more items applying than are shown.
    let mut command_anchors: std::collections::BTreeSet<(String, String)> = Default::default();
    for li in live.iter().filter(|li| li.item.kind.can_fire()) {
        let Some(project) = li.item.project.clone() else { continue };
        let Some(base) = roots.get(&project) else { continue };
        for binding in &li.item.bindings {
            match binding {
                model::item::Binding::Target { kind: model::item::TargetKind::Path, value } => {
                    if model::checkout::is_absolute_path(value) {
                        continue;
                    }
                    if base.join(value.replace('\\', "/")).exists() {
                        anchors.insert((project.clone(), value.clone()));
                    }
                }
                model::item::Binding::Target { kind: model::item::TargetKind::Command, value } => {
                    command_anchors.insert((project.clone(), value.clone()));
                }
                _ => {}
            }
        }
    }
    if anchors.is_empty() && command_anchors.is_empty() {
        return "crowding: no resolvable anchor to probe, nothing to say".to_string();
    }

    let (mut eligible, mut reachable) = (
        std::collections::HashSet::new(),
        std::collections::HashSet::new(),
    );
    let mut worst: Option<(usize, String, String)> = None;
    // Where each item lost, so the ones that never win anywhere can be NAMED
    // and folded. Same reason as the decay line: a bare count of invisible items
    // is a number nobody can act on, and this loop is the only place that knows which ones.
    let mut lost_at: std::collections::BTreeMap<String, String> = Default::default();
    for (project, path) in &anchors {
        let probe = prober.probe(false, path, project);
        for id in &probe.all {
            eligible.insert(id.clone());
            if probe.shown.contains(id) {
                reachable.insert(id.clone());
            } else {
                lost_at.entry(id.clone()).or_insert_with(|| format!("{path} in {project}"));
            }
        }
        if worst.as_ref().map(|(n, _, _)| probe.all.len() > *n).unwrap_or(true) {
            worst = Some((probe.all.len(), project.clone(), path.clone()));
        }
    }
    // The identical probe, for a command anchor instead of a file - see
    // `command_anchors`'s own doc comment above for why this exists. Named
    // "<command> (command)" everywhere a path would otherwise print bare, so
    // a reader can tell the two apart in `lost_at` and in the worst-pool
    // line below without opening the store.
    for (project, command) in &command_anchors {
        let probe = prober.probe(true, command, project);
        let where_lost = format!("{command} (command)");
        for id in &probe.all {
            eligible.insert(id.clone());
            if probe.shown.contains(id) {
                reachable.insert(id.clone());
            } else {
                lost_at.entry(id.clone()).or_insert_with(|| format!("{where_lost} in {project}"));
            }
        }
        if worst.as_ref().map(|(n, _, _)| probe.all.len() > *n).unwrap_or(true) {
            worst = Some((probe.all.len(), project.clone(), where_lost));
        }
    }

    let invisible = eligible.len() - reachable.len();
    if invisible == 0 {
        return format!("crowding: none - every one of {} eligible item(s) wins a place somewhere", eligible.len());
    }
    let headline = match worst {
        Some((n, project, path)) if n > serve::render::MAX_ITEMS => format!(
            "crowding: {invisible} of {} item(s) are eligible at their own trigger and NEVER shown there, \
             because a block holds {} - they are current and correctly bound, just permanently outranked; \
             worst pool: {n} claimants at {path} in {project}. Fold them into the item that already carries \
             their ground, or archive them - a place that is full is not fixed by adding another claimant",
            eligible.len(),
            serve::render::MAX_ITEMS
        ),
        _ => format!(
            "crowding: {invisible} of {} item(s) are eligible at their own trigger and never shown there",
            eligible.len()
        ),
    };
    // An item already judged deliberately crowded is not a repair job, and
    // listing it again every run is what turns a work list into wallpaper.
    // Judging one therefore SHRINKS this list - that is the finish line the
    // grind needs - while the count of them is still said out loud, so the
    // list getting shorter can never be mistaken for the crowd getting
    // smaller.
    let judged_crowded: std::collections::HashSet<String> = live
        .iter()
        .filter(|li| li.item.tags.iter().any(|t| t == model::store::CROWDED_ON_PURPOSE_TAG))
        .map(|li| li.id.clone())
        .collect();
    let mut never_won: Vec<(&String, &String)> = lost_at
        .iter()
        .filter(|(id, _)| !reachable.contains(*id) && !judged_crowded.contains(*id))
        .collect();
    never_won.sort_by(|a, b| a.0.cmp(b.0));
    let settled = invisible - never_won.len().min(invisible);
    let mut out = vec![headline];
    if settled > 0 {
        out.push(format!("  outranked: {settled} of them already judged as crowded on purpose, not listed"));
    }
    for (id, where_lost) in never_won.iter().take(name_cap(full)) {
        out.push(format!("  outranked: {id} at {where_lost}"));
    }
    if never_won.len() > name_cap(full) {
        out.push(format!(
            "  outranked: and {} more, not named here",
            never_won.len() - name_cap(full)
        ));
    }
    out.join("\n")
}

/// The crowding report for GLOBAL items (no project): each is probed at its
/// own anchors in EVERY registered working copy, the way the runtime would
/// rank it there, and named with the project(s) where it applies but is not
/// shown.
///
/// This is a second pass because `project_crowding_text` probes an item only in the project
/// that owns it, so a global item would be counted only when a project's probe happened to
/// reach it. A global item hidden in one project is not healthy because it wins in another.
/// Reported as its own line group, so the project-scoped numbers keep their meaning. Empty
/// when no global item is outranked anywhere.
pub(crate) fn global_crowding_lines(
    live: &[serve::live::LiveItem],
    roots: &std::collections::BTreeMap<String, std::path::PathBuf>,
    prober: &mut Prober,
    full: bool,
) -> Vec<String> {
    // (is_command, anchor) -> the global items bound to it.
    let mut anchors: std::collections::BTreeMap<(bool, String), std::collections::BTreeSet<String>> = Default::default();
    for li in live.iter().filter(|li| li.item.kind.can_fire() && li.item.project.is_none()) {
        for binding in &li.item.bindings {
            match binding {
                model::item::Binding::Target { kind: model::item::TargetKind::Path, value } => {
                    if model::checkout::is_absolute_path(value) {
                        continue;
                    }
                    anchors.entry((false, value.clone())).or_default().insert(li.id.clone());
                }
                model::item::Binding::Target { kind: model::item::TargetKind::Command, value } => {
                    anchors.entry((true, value.clone())).or_default().insert(li.id.clone());
                }
                _ => {}
            }
        }
    }
    // item id -> anchor label -> the projects where it applies and is not shown.
    let mut hidden: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<String>>> =
        Default::default();
    for ((is_command, anchor), ids) in &anchors {
        for (project, base) in roots {
            // A path anchor only means something where the file exists.
            if !*is_command && !base.join(anchor.replace('\\', "/")).exists() {
                continue;
            }
            let probe = prober.probe(*is_command, anchor, project);
            for id in ids {
                if probe.all.contains(id) && !probe.shown.contains(id) {
                    let label = if *is_command { format!("{anchor} (command)") } else { anchor.clone() };
                    hidden.entry(id.clone()).or_default().entry(label).or_default().push(project.clone());
                }
            }
        }
    }
    // Same rule as the project list: an item already judged crowded on
    // purpose is counted, not listed.
    let judged_crowded: std::collections::HashSet<&str> = live
        .iter()
        .filter(|li| li.item.tags.iter().any(|t| t == model::store::CROWDED_ON_PURPOSE_TAG))
        .map(|li| li.id.as_str())
        .collect();
    let listed: Vec<(&String, &std::collections::BTreeMap<String, Vec<String>>)> =
        hidden.iter().filter(|(id, _)| !judged_crowded.contains(id.as_str())).collect();
    if hidden.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!(
        "crowding (global): {} global item(s) are eligible at their own trigger and outranked in at least one project, \
         even where they win elsewhere - they are not shown there until a place is freed",
        hidden.len()
    )];
    let settled = hidden.len() - listed.len();
    if settled > 0 {
        out.push(format!("  outranked: {settled} of them already judged as crowded on purpose, not listed"));
    }
    for (id, places) in listed.iter().take(name_cap(full)) {
        let at: Vec<String> =
            places.iter().map(|(anchor, projects)| format!("{anchor} in {}", projects.join(", "))).collect();
        out.push(format!("  outranked: {id} (global) at {}", at.join("; ")));
    }
    if listed.len() > name_cap(full) {
        out.push(format!("  outranked: and {} more, not named here", listed.len() - name_cap(full)));
    }
    out
}
