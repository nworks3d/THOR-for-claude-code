use super::*;

/// Up to twenty ids in quotes, then how many more.
pub(crate) fn named(ids: &[String]) -> String {
    const SHOWN: usize = 20;
    let mut out = ids.iter().take(SHOWN).map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
    if ids.len() > SHOWN {
        out.push_str(&format!(" and {} more", ids.len() - SHOWN));
    }
    out
}

/// The first words of a fact's text, on one line, for a point that names it.
pub(crate) fn first_words(text: &str) -> String {
    cut_words(text, 70)
}

/// `text` on one line, cut to `max` characters with three dots when longer.
pub(crate) fn cut_words(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let head: String = one_line.chars().take(max).collect();
    if one_line.chars().count() > max { format!("{head}...") } else { head }
}

/// The text of THOR's open point for `blocker`: the rules it holds and the
/// step that clears it, with the exact command.
pub(crate) fn point_text(
    store: &EventStore,
    project: &str,
    blocker: &Blocker,
    rules: &[String],
    reached_all: bool,
    carried_by: &[model::store::Carrier],
) -> String {
    let more = if reached_all { "" } else { " THOR's pass did not reach every rule this time, so the list can grow." };
    let text = point_text_of(store, project, blocker, rules, more);
    if carried_by.is_empty() {
        return text;
    }
    format!(
        "IN THE OWNER QUEUE - the owner decides - carried by {}: {} valid evaluation(s) were filed while this still held, \
         and no agent can lift it. {text}",
        model::store::carriers_in_words(carried_by),
        carried_by.len()
    )
}

/// `point_text` without the owner-queue opening.
pub(crate) fn point_text_of(store: &EventStore, project: &str, blocker: &Blocker, rules: &[String], more: &str) -> String {
    match blocker {
        Blocker::NoWorkingCopy { .. } if blocker.is_global_rules() => format!(
            "THOR's own open point, one for the whole memory (not for one project): {} rule(s) with no project carry a \
             check that reads a file by a relative path (an absolute path is tried as it is and holds nothing), and \
             a rule with no project has no working copy THOR could try that check in: \
             {}.{more} Every project's evaluation holds these rules by this one point, and none of them is that \
             evaluation's to settle. Nothing needs doing: each keeps its check and is counted apart - clearing a check \
             that is true is never the way past this. Only when a rule is really about one project: give it that \
             project (mcp__thor__revise with the rule's id, project and a because); otherwise the owner decides. This \
             point closes itself at the first evaluation start, in any project, after no rule with no project carries \
             a file check that needs a working copy (one with a relative path).",
            rules.len(),
            named(rules)
        ),
        Blocker::NoWorkingCopy { project: held } => {
            let why = match project::registered_checkout(store, Some(held)) {
                Err(problem) => problem.to_string(),
                Ok(_) => "no working copy is registered".to_string(),
            };
            format!(
                "THOR's own open point: '{held}' has no working copy THOR can use on this machine ({why}), so it cannot \
                 try the file checks of {} rule(s): {}.{more} What clears it: open that project's folder on this machine \
                 and run: {} - if the project is not on this machine, nothing needs doing: its rules stay as they are \
                 and are counted apart. This point closes itself at the first evaluation start after the folder is \
                 registered.",
                rules.len(),
                named(rules),
                model::store::register_command_for(store.path().as_deref())
            )
        }
        Blocker::WorkingTreeDiffers { path } => {
            let root = project::registered_checkout(store, Some(project)).ok();
            let literals: Vec<String> = rules
                .iter()
                .filter_map(|id| model::store::show(store, id).ok())
                .filter_map(|item| match item.check {
                    Some(Check::Contains { literal, .. }) => Some(format!("'{}'", model::gate::shown_literal(&literal))),
                    _ => None,
                })
                .collect::<BTreeSet<String>>()
                .into_iter()
                .collect();
            format!(
                "THOR's own open point: {path} in {} no longer holds {}, while the default branch still does - the \
                 checkout is mid-change; nothing to do until that change is committed or dropped. It holds {} rule(s): \
                 {}.{more} This point closes itself at the first evaluation start after the file holds the text again.",
                root.map_or_else(|| "the registered working copy".to_string(), |r| r.display().to_string().replace('\\', "/")),
                literals.join(" and "),
                rules.len(),
                named(rules)
            )
        }
        Blocker::AnchorFull { path } => {
            let anchor = model::item::Binding::Target { kind: model::item::TargetKind::Path, value: path.clone() };
            let read = rules.iter().find_map(|id| model::store::show(store, id).ok()).map(|item| model::store::full_place_occupants(store, &item, &anchor));
            let occupants = match read {
                Some(Ok(Some(occupants))) => occupants,
                Some(Ok(None)) | None => Vec::new(),
                Some(Err(error)) => return format!("THOR's own open point: {path} cannot be described now: the log cannot be read ({error})."),
            };
            let shown = occupants.iter().map(|(id, text)| format!("'{id}' ({})", first_words(text))).collect::<Vec<_>>().join("; ");
            // This point exists only while no fact on the place
            // honestly gives way - every one a heavier rule whose check can
            // refuse. A place with an honest exit is the agent's (its batch
            // line names the occupants and the exits), never the owner's.
            format!(
                "THOR's own open point: {path} already holds {} live fact(s), the most a place ever shows - {shown} - and \
                 every one is a heavier rule whose check can refuse, so no fact there honestly gives way and the {} rule(s) \
                 whose check reads {path} without being anchored to it cannot be anchored there: {}.{more} Nothing needs \
                 doing from a session: each keeps its true check and is counted apart - clearing a check that is true is \
                 never the way past this. This point closes itself at the first evaluation start after {path} has room again \
                 or a fact on it no longer outweighs these rules; they are then tried again, and making room is the agent's.",
                occupants.len(),
                rules.len(),
                named(rules)
            )
        }
    }
}

/// Whether the blocker of one of THOR's open points still holds, read now -
/// for a point this pass found no rule blocked by. `None` when it holds;
/// else the derived reason the point is closed with.
pub(crate) fn lifted(store: &EventStore, project: &str, blocker: &Blocker) -> Option<String> {
    match blocker {
        Blocker::NoWorkingCopy { .. } if blocker.is_global_rules() => {
            // The same judgement the trial and doctor use: a rule with no
            // project and an ABSOLUTE path is tried for real and holds nothing.
            // A log that cannot be read lifts nothing: the point stays until it can be judged.
            let Ok(live) = crate::live::live_items(store) else { return None };
            let still = live.into_iter().any(|li| {
                li.item.kind.can_fire()
                    && model::checkout::read_time_blocker(store, &li.item).is_some_and(|b| b.is_global_rules())
            });
            (!still).then(|| "no rule with no project carries a file check that needs a working copy any more".to_string())
        }
        Blocker::NoWorkingCopy { project: held } => {
            project::registered_checkout(store, Some(held)).is_ok().then(|| "the working copy is registered now".to_string())
        }
        Blocker::WorkingTreeDiffers { path } => {
            let Ok(root) = project::registered_checkout(store, Some(project)) else {
                return Some("the working copy is no longer registered - the rules are held by that instead".to_string());
            };
            let branch = model::checkout::default_branch(&root);
            let Ok(live) = crate::live::live_items(store) else { return None };
            let still = live.into_iter().any(|li| {
                let Some(check @ Check::Contains { path: p, literal }) = &li.item.check else { return false };
                li.item.kind.can_fire()
                    && p == path
                    && model::normalize::normalize_project(li.item.project.as_deref()).as_deref() == Some(project)
                    && model::check::run(check, &root) == model::check::Outcome::Fails
                    && model::checkout::in_blob(&root, &branch, p, literal)
            });
            (!still).then(|| format!("the registered working tree and the default branch agree about {path} again"))
        }
        Blocker::AnchorFull { path } => {
            let Ok(root) = project::registered_checkout(store, Some(project)) else {
                return Some("the working copy is no longer registered - the rules are held by that instead".to_string());
            };
            anchor_full_rules(store, project, path, &root)
                .ok()?
                .is_empty()
                .then(|| format!("{path} has room again, or no rule is held by it any more"))
        }
    }
}

/// The live rules of `project` whose check reads the full place `path` without
/// being anchored to it, and that no fact there honestly gives way for (the
/// Rule): the rules THOR's open point for that place holds.
pub(crate) fn anchor_full_rules(store: &EventStore, project: &str, path: &str, root: &std::path::Path) -> anyhow::Result<Vec<String>> {
    Ok(crate::live::live_items(store)?
        .into_iter()
        .filter(|li| {
            li.item.kind.can_fire()
                && model::normalize::normalize_project(li.item.project.as_deref()).as_deref() == Some(project)
                && match &li.item.check {
                    Some(Check::PathExists { path: p }) if p == path => {
                        model::checkout::crowded_path_anchor(store, &li.item, root, path).is_some()
                    }
                    // A contains or absent check the rule is not anchored
                    // to, on that same full place.
                    Some(Check::Contains { path: p, .. } | Check::Absent { path: p, .. } | Check::AbsentAll { path: p, .. })
                        if p == path =>
                    {
                        model::checkout::crowded_file_anchor(store, &li.item, root, path).is_some()
                    }
                    _ => false,
                }
        })
        .map(|li| li.id)
        .collect())
}

/// The session id THOR's own writes at a session start carry: no session's.
pub const MACHINE_SESSION: &str = "machine";

/// The words an older full-place point carries ("the owner decides which
/// fact gives way"). A point still carrying them is judged again under the
/// current rule.
pub(crate) const OLD_ANCHOR_FULL_TEXT: &str = "owner decides which fact gives way";

/// THE POINTS AN OLDER BUILD LEFT. A full-place open point written by an
/// older build says the owner decides which fact gives way, and keeps saying
/// so until some evaluation starts in its project; the reader stays so such a
/// stored point is brought up to date. Judged again here,
/// at the first start of a session in that project: closed when no rule is held
/// by the place any more (a place with an honest exit is the agent's, and its
/// rules are tried again at the next evaluation), reworded to the current text
/// otherwise. Only points that still carry the old words are touched, so this
/// does nothing the second time. Written as THOR's eval-machine, like every
/// machine point; returns the ids it closed or reworded.
///
/// NO SESSION ID: THOR's own housekeeping at a session start is not
/// the session's work. Written under the agent's session id
/// a retraction by eval-machine under a headless agent's session), it read as
/// something that session did. It is written under `MACHINE_SESSION`.
pub fn refresh_old_anchor_full_points(store: &mut EventStore, project: &str) -> anyhow::Result<Vec<String>> {
    let session = MACHINE_SESSION;
    let stale: Vec<model::store::OpenPoint> = model::store::open_points(store, Some(project))?
        .into_iter()
        .filter(|p| p.machine && p.blocker.as_deref() == Some("anchor-full") && p.text.contains(OLD_ANCHOR_FULL_TEXT))
        .collect();
    let mut done = Vec::new();
    for point in stale {
        let Some(path) = point.subject.clone() else { continue };
        let blocker = Blocker::AnchorFull { path: path.clone() };
        let written = match lifted(store, project, &blocker) {
            Some(reason) => model::store::retract_machine_point(store, eval_machine(), session, &point.id, &reason).is_ok(),
            None => {
                let Ok(root) = project::registered_checkout(store, Some(project)) else { continue };
                let Ok(rules) = anchor_full_rules(store, project, &path, &root) else { continue };
                let carried_by = model::store::carriers_of(store, project, &path, i64::MAX);
                let text = point_text(store, project, &blocker, &rules, true, &carried_by);
                model::store::write_machine_point(store, eval_machine(), session, project, &blocker, &text).is_ok()
            }
        };
        if written {
            done.push(point.id);
        }
    }
    Ok(done)
}
