use super::*;

/// Append `model::gate::warnings` to a write that already SUCCEEDED.
///
/// A warning is not a refusal and must never read like one: the item is
/// stored, and the note is about how well it will work, not about whether it
/// was allowed. Hence the wording, and hence the placement after the success
/// line rather than instead of it.
///
/// WHY IT HAS TO BE APPENDED, not prepended. `apply_captured` classifies a
/// drained write by the SUCCESS PREFIX of this very string ("stored ",
/// "revised ", "retracted ") - see its own note on why refusals share no
/// prefix to key on. Putting anything in front of that prefix would silently
/// reclassify every warned write as not-applied, and the queue would then
/// replay writes that had already landed.
///
/// Without this, `warnings` was a complete tested function that nothing ever
/// called, which is the same as not having built it.
pub(crate) fn with_warnings(
    success: String,
    item: &model::item::Item,
    existing: Option<&model::item::Item>,
    root: Option<&std::path::Path>,
    store: Option<&thor_core::event_store::EventStore>,
    teeth_notes: Vec<String>,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
) -> String {
    // THOR's trial receipt first among the notes: what trying this fact's
    // teeth showed (`serve::teeth::trial_for_write`) - its verdict line, the
    // forms it tried, the real calls it replayed. Empty for a kind that is
    // never tried.
    let mut notes: Vec<String> = teeth_notes;
    notes.extend(model::gate::warnings(item).iter().map(|w| w.to_string()));
    // The half of the capacity check that is a note rather than a refusal.
    // Without this call it was dead code: constructed in `model::store` and
    // read by nothing but its own unit test, so a writer filling a pool that
    // is already full of equals was told nothing at all.
    //
    // `existing` tells a REVISE apart from a `remember` (`None`, no prior
    // item to compare against). A revise that kept every binding already IS
    // the live occupant of the place `capacity` is asking about - the
    // store's own `item_served` log can measure whether it is actually
    // reaching a block instead of guessing, and `capacity_for_revise` is the
    // one place that measurement replaces the ordinary prediction. See that
    // function's own doc comment for the day a prediction and a real
    // 55-servings measurement disagreed about the same binding.
    if let Some(store) = store {
        let cap = match existing {
            Some(existing) => model::store::capacity_for_revise(store, existing, item, &serve::time::now_iso8601()),
            None => model::store::capacity(store, item),
        };
        // `Broad` shown the same way as `Crowded`: both are notes about the
        // same write, never a refusal - see `model::store::Capacity::Broad`'s
        // own doc comment for why the all-directory case is its own variant
        // now rather than sharing `Crowded`'s shape.
        if let Ok(model::store::Capacity::Crowded(note) | model::store::Capacity::Broad(note)) = cap {
            notes.push(note);
        }
        // A global write is gated against other globals only; say so when the
        // place it lands on is already full in a registered project.
        match model::store::global_write_crowded_in_projects(store, item, existing) {
            Ok(note) => notes.extend(note),
            Err(error) => notes.push(format!("Whether this global write lands on a full place in a project could not be checked: the log cannot be read ({error}).")),
        }
        notes.extend(unreachable_anchor_notes(store, corpus, item, existing));
        // A subject that has notes but no folder of its own: the same plain line the prompt hook gives.
        if let Some(project) = item.project.as_deref().filter(|_| item.kind.can_fire()) {
            let folderless = serve::other_project::folderless_projects(store);
            if let Some(found) = folderless.iter().find(|f| model::checkout::same_project_name(&f.project, project)) {
                notes.push(serve::other_project::folderless_line(&found.project, found.notes));
            }
        }
        // A note bound only to its project, in a code project, rarely comes back.
        notes.extend(serve::other_project::project_only_note(store, item));
        // What the rule would have done to the calls of the last 30 days
        // (`serve::sweep`): informs, never refuses.
        notes.extend(serve::sweep::would_refuse_note(store, item, std::time::Duration::from_millis(1_500)));
    }
    notes.extend(helper_only_moment_note(item));
    if let Some(root) = root {
        notes.extend(file_aware_warnings(item, root));
        notes.extend(suggested_check(item, root));
    }
    if notes.is_empty() {
        return success;
    }
    let notes: Vec<String> = notes.iter().map(|n| format!("  note: {n}")).collect();
    format!("{success}\n{}", notes.join("\n"))
}

/// The reply of a write of a Report with the line that proposes storing its owner agreements as
/// notes (`serve::report_decisions`). The write has happened; the line only informs.
pub(crate) fn with_report_proposal(
    reply: String,
    store: &thor_core::event_store::EventStore,
    session_id: Option<&str>,
    written: &model::item::Item,
    before: Option<&model::item::Item>,
) -> String {
    let Some(db) = store.path() else { return reply };
    match serve::report_decisions::proposal_line(&db, session_id, written, before) {
        Some(line) => format!("{reply}
{line}"),
        None => reply,
    }
}

/// The moments that, in helper-agent mode, only a helper agent runs: the main
/// session judges and writes the briefs but never pushes or deploys itself.
pub(crate) const HELPER_ONLY_MOMENTS: [&str; 2] = ["push", "deploy"];

/// A note when a rule is bound ONLY to moments the main session usually never
/// reaches: it would then arrive inside a helper agent and never in the
/// session that writes the briefs. A note, never a refusal.
pub(crate) fn helper_only_moment_note(item: &model::item::Item) -> Option<String> {
    use model::item::Binding;
    if !item.kind.can_fire() || item.bindings.is_empty() {
        return None;
    }
    let helper_moments: Vec<Binding> = HELPER_ONLY_MOMENTS.iter().filter_map(|n| model::gate::parse_moment(n).ok()).collect();
    let only_helper_moments = item.bindings.iter().all(|b| helper_moments.contains(b));
    only_helper_moments.then(|| {
        "this moment is usually reached only inside helper agents, so the session that writes the briefs may never see this rule: \
         pin it or bind it to the tool the session calls (for example 'Agent'). Nothing was refused."
            .to_string()
    })
}

/// The short names of the tools this server serves (`remember`, `shelve`...):
/// what `serve::dead_anchor` reads a bare tool name against. Read from the
/// router itself, so a tool added later is covered without a second list.
pub fn served_tool_tails() -> Vec<String> {
    ThorMcpServer::tool_router().list_all().iter().map(|t| t.name.to_string()).collect()
}

/// A note for every NEW command anchor of a write that has never fired and that
/// no call can reach (`serve::dead_anchor`): the rule is stored, and as a command
/// the anchor only matches calls that start with it.
/// Never a refusal - a rule that waits for a tool or program that does not
/// exist yet is legitimate. A revise is asked only about the anchors it adds.
pub(crate) fn unreachable_anchor_notes(
    store: &thor_core::event_store::EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    item: &model::item::Item,
    existing: Option<&model::item::Item>,
) -> Vec<String> {
    if !item.kind.can_fire() {
        return Vec::new();
    }
    let before: Vec<&str> = existing.map(serve::dead_anchor::command_anchors).unwrap_or_default();
    let fresh: Vec<&str> = serve::dead_anchor::command_anchors(item).into_iter().filter(|a| !before.contains(a)).collect();
    if fresh.is_empty() {
        return Vec::new();
    }
    let mut cached = corpus.lock().unwrap_or_else(|p| p.into_inner());
    let corpus = cached.get_or_insert_with(|| serve::legit::Corpus::load(store));
    corpus.refresh(store);
    let judge = serve::dead_anchor::Judge::new(corpus, &served_tool_tails(), &serve::dead_anchor::own_dirs(store.path().as_deref()));
    fresh
        .into_iter()
        .filter_map(|anchor| {
            judge.judge(anchor).map(|reason| {
                format!(
                    "the command anchor '{anchor}' has never fired, and no call can reach it ({}): {}. What to do: {}. \
                     Nothing was refused - a rule that waits for a program, a tool or a phrase the owner will type is legitimate.",
                    reason.class(),
                    reason.why(anchor),
                    reason.fix(anchor)
                )
            })
        })
        .collect()
}

/// The half of the hollow-check problem the write gate cannot see, because it
/// never reads a file: a literal that occurs everywhere, and one that only
/// ever sits in a comment.
///
/// The second is the dangerous one. A check on a function name matched a
/// passing remark in a comment while the real implementation lived in another
/// file, so the rule looked enforced and reached nobody who touched the code
/// it was about. Measured in a live repository, three checks failed that way.
///
/// A warning, never a refusal: a literal in a doc comment IS sometimes the
/// only place a file states what it does, and that is a weaker proof rather
/// than a wrong one.
pub(crate) fn file_aware_warnings(item: &model::item::Item, root: &std::path::Path) -> Vec<String> {
    let Some(model::item::Check::Contains { path, literal }) = item.check.as_ref() else {
        return Vec::new();
    };
    let Ok(body) = std::fs::read_to_string(root.join(path.replace('\\', "/"))) else {
        return Vec::new();
    };
    let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");

    let mut out = Vec::new();
    let hits: Vec<&str> = body.lines().filter(|l| l.contains(literal.as_str())).collect();
    if hits.len() >= 25 {
        out.push(format!(
            "{literal:?} occurs {} times in {path}, so this check cannot tell you much - a whole \
             phrase or a signature would prove more",
            hits.len()
        ));
    }
    if !hits.is_empty() && hits.iter().all(|l| model::check::looks_like_comment(l, extension)) {
        out.push(format!(
            "{literal:?} appears only inside comments in {path}. That passes while the behaviour \
             it guards may live in another file entirely - check the anchor points at the code, \
             not at a remark about it"
        ));
    }
    out
}

/// The other half: a rule with NO check whose own falsifier names a real
/// file. That falsifier is already saying what would prove the rule wrong,
/// and half the time the file it names is right there - so the check writes
/// itself and nobody thought to ask for one.
///
/// A suggestion and nothing more. It never guesses a literal, because a
/// guessed proof is worse than none: it would put a rule back among the ones
/// allowed to block, on the strength of something nobody chose.
pub(crate) fn suggested_check(item: &model::item::Item, root: &std::path::Path) -> Vec<String> {
    if item.check.is_some() || !item.kind.can_fire() {
        return Vec::new();
    }
    let Some(falsifier) = item.falsifier.as_deref() else { return Vec::new() };
    for raw in falsifier.split_whitespace() {
        let token = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-');
        if token.len() < 5 || !token.contains('/') || token.contains("://") {
            continue;
        }
        if root.join(token).is_file() {
            return vec![format!(
                "this rule has no check, and its falsifier names {token}, which is really there. \
                 A contains check on a distinctive line of that file would prove this rule is still \
                 about something real, and would refuse a write to {token} that REMOVES that line. \
                 It does NOT refuse a write that introduces something forbidden - only absent, \
                 absent_all and forbidden do that, and only where a literal can honestly be named"
            )];
        }
    }
    Vec::new()
}

/// A SIDE-DOOR WRITE TO A FROZEN ITEM IS REFUSED ON THE SPOT.
/// An item on the frozen lists of an open evaluation may only be changed by
/// an attested THOR call of the evaluating session; any other write would
/// make that evaluation's filing refused. A call whose in-flight check
/// already says side door is therefore refused here, before anything is
/// written, so a script or a second client learns it at once - and the
/// evaluation stands. Every other write through a side door still lands
/// (it simply never counts as attested), and a verdict (`mark`) is never
/// refused here: it settles nothing and is listed in the machine section.
/// THE GUARD A RETRACT TAKES WITH IT: a fold retracted
/// a rule whose check still held (`contains durable dark`) and no reply said
/// so. When `item` carries a check that holds now - a command check always
/// does; a file check when it holds in the project's registered working copy
/// - the warning names it. A file check THOR cannot try here is named too, as
///   "could not be tried". `None` for an item with no check.
pub(crate) fn lost_check_warning(store: &EventStore, item: &model::item::Item) -> Option<String> {
    let check = item.check.as_ref()?;
    let named = model::store::check_named(check);
    let holds = match model::store::check_file_of(check) {
        None => Some(true),
        Some(_) => serve::project::registered_checkout(store, item.project.as_deref())
            .ok()
            .map(|root| model::check::run(check, &root) == model::check::Outcome::Holds),
    };
    let after = "that guard is gone with it. If its point lives on in another rule, give that rule the same check \
                 (revise it with check_kind and its literal), or say in your report that this check was dropped and why";
    match holds {
        Some(true) => Some(format!("WARNING: its check held ({named}) - {after}")),
        Some(false) => None,
        None => Some(format!("WARNING: its check ({named}) could not be tried here; if it held, {after}")),
    }
}
