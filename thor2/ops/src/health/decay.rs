use super::*;

/// One rotted item, named. The check knows exactly which item is broken, so the line lists the
/// ids instead of only a count that nothing else could turn back into a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rot {
    pub id: String,
    pub project: String,
    /// The anchor that points at nothing, or the proof that came out false.
    pub what: String,
}

/// The result of trying to check decay: either it could not be checked at
/// all (and why), or it was, and every rotted item is named. The one place
/// that computes decay - shared by `decay_line` (prose, every project under
/// `checkouts`) and `gate_verdict` (pass/fail, optionally narrowed to one
/// project).
pub(crate) enum DecayCheck {
    StoreUnreadable,
    NoCheckouts,
    Counted { dead: Vec<Rot>, failing: Vec<Rot>, judged: usize },
}

/// How many rotted items the decay line names before it stops. Enough that a
/// normal repair session needs no second surface, small enough that a sweep
/// of 128 does not bury every other line in the report - and whatever it
/// holds back, it says so out loud rather than reading as the whole list.
pub(crate) const NAMES_AT_MOST: usize = 20;

/// How many to name: the readable default, or every one of them when the
/// caller asked for the whole list (`doctor --full`) - a cleanup needs all of
/// them, and reading the store by hand to get them is the detour this report
/// exists to remove.
pub(crate) fn name_cap(full: bool) -> usize {
    if full { usize::MAX } else { NAMES_AT_MOST }
}

/// The reason `id`'s dispute was written with, in words for a doctor line:
/// the writer's own `because`, or "no reason recorded" for every dispute from
/// before one was required.
pub(crate) fn dispute_reason_in_words(store: &EventStore, id: &str) -> String {
    match model::store::current_dispute_reason(store, id) {
        Some(reason) => reason.split_whitespace().collect::<Vec<_>>().join(" "),
        None => "no reason recorded".to_string(),
    }
}

/// The rotted items as text, one per line, indented under their own line.
pub(crate) fn name_rot(label: &str, rot: &[Rot], full: bool) -> Vec<String> {
    let cap = name_cap(full);
    let mut out = Vec::new();
    for r in rot.iter().take(cap) {
        out.push(format!("  {label}: {} [{}] {}", r.id, r.project, r.what));
    }
    if rot.len() > cap {
        out.push(format!("  {label}: and {} more, not named here (use --full)", rot.len() - cap));
    }
    out
}


/// For every live, fireable item whose project resolves to a checkout under
/// `checkouts`, does its anchor exist and does its proof still hold. Every project's rot is
/// computed ONCE per report (the answer is kept while a reading is shared, see
/// `share_one_reading_of_the_log`), and `decay_line` and `gate_verdict` both read it:
/// the gate narrows it to one project by `Rot::project`, so that repository cannot be failed
/// by another checkout's rot under the same `--checkouts` directory.
pub(crate) fn decay_check(db: &Path, checkouts: Option<&Path>) -> Rc<DecayCheck> {
    shared_decay(db, checkouts, || decay_scan(db, checkouts))
}

fn decay_scan(db: &Path, checkouts: Option<&Path>) -> DecayCheck {
    #[cfg(test)]
    super::store_read::DECAY_SCANS.with(|n| n.set(n.get() + 1));
    let Ok(store) = open_store(db) else {
        return DecayCheck::StoreUnreadable;
    };
    let Some(root) = checkouts else {
        return DecayCheck::NoCheckouts;
    };

    let Ok(items) = live_items_of(&store, db) else {
        return DecayCheck::StoreUnreadable;
    };
    let roots = checkout_roots(&store, &items, root);
    // A project can have two folders that both resolve to it (an outer folder
    // with the marker, and a repository nested inside it that is the
    // registered working copy), and a session stands in either. An anchor or
    // a proof that holds in the folder the scan found is not decay, even when
    // the registered working copy is the other one (two
    // anchors written relative to the outer folder fire from it, and read as
    // dead against the nested repository alone).
    let scanned = scanned_roots(root);

    let (mut dead, mut failing, mut judged) = (Vec::new(), Vec::new(), 0usize);
    for li in items.iter().filter(|li| li.item.kind.can_fire()) {
        let Some(project) = li.item.project.as_deref() else { continue };
        let Some(base) = roots.get(project) else { continue };
        // An anchor on something DELIBERATELY absent is not decay. A rule
        // guarding a gitignored secrets file is anchored there exactly so it
        // fires the moment that file appears; counting it as rot is what got
        // six of them swept into the archive.
        if li.item.tags.iter().any(|t| t == model::store::DELIBERATE_ANCHOR_TAG) {
            continue;
        }
        judged += 1;
        for binding in &li.item.bindings {
            // Path AND Dir. A fact anchored to a directory that no longer
            // exists fires exactly as nowhere as one anchored to a deleted
            // file. `proof_line`'s location arm
            // treats the two kinds as one thing; this is the same pair, so "no decay" covers
            // every anchor and not only the files.
            if let model::item::Binding::Target {
                kind: model::item::TargetKind::Path | model::item::TargetKind::Dir,
                value,
            } = binding
            {
                // An absolute path is somewhere else on this machine, not in
                // the checkout, so it is not this line's business.
                if model::checkout::is_absolute_path(value) {
                    continue;
                }
                let relative = value.replace('\\', "/");
                let alive_in_the_scanned_folder = scanned.get(project).is_some_and(|alt| alt.join(&relative).exists());
                if !base.join(&relative).exists() && !alive_in_the_scanned_folder {
                    dead.push(Rot {
                        id: li.id.clone(),
                        project: project.to_string(),
                        what: value.clone(),
                    });
                }
            }
        }
        if let Some(check) = li.item.check.as_ref() {
            let fails_in_the_scanned_folder = scanned
                .get(project)
                .is_none_or(|alt| alt == base || model::check::run(check, alt) == model::check::Outcome::Fails);
            if model::check::run(check, base) == model::check::Outcome::Fails && fails_in_the_scanned_folder {
                failing.push(Rot {
                    id: li.id.clone(),
                    project: project.to_string(),
                    // The check's own Debug form. Deliberately not a hand-written
                    // sentence per kind: a description that has to be kept in
                    // step with the enum is a description that goes stale, and
                    // this one only has to say enough to find the thing.
                    what: format!("{check:?}"),
                });
            }
        }
    }
    DecayCheck::Counted { dead, failing, judged }
}

/// What has quietly rotted since the last time anyone looked: anchors that resolve to nothing,
/// and proofs that now come out false.
///
/// A memory decays between writes, not during them. The write gate can refuse a bad declaration
/// and the neighbourhood toll can refuse a write next to rot, but neither fires while a file is
/// simply moved or deleted by ordinary work. Such an anchor points at nothing, so its fact fires
/// nowhere and no other surface says so; counting it here makes the rot announce itself.
///
/// Needs `--checkouts`, for the same reason `orphan_projects_line` does: an anchor is relative
/// to a project's own working copy, and this refuses to guess where that is.
pub fn decay_line(db: &Path, checkouts: Option<&Path>, full: bool) -> String {
    match &*decay_check(db, checkouts) {
        DecayCheck::StoreUnreadable => "decay: store unreadable, not checked".to_string(),
        DecayCheck::NoCheckouts => {
            "decay: pass --checkouts <dir> to check anchors and proofs against real working copies".to_string()
        }
        DecayCheck::Counted { judged: 0, .. } => {
            "decay: no project under --checkouts answers to any item's key, nothing checked".to_string()
        }
        // Both live arms say WHOSE rot this is. The session-start notice
        // counts the repository you are standing in and this counts every
        // project under --checkouts, so the two numbers legitimately differ -
        // and neither line said which it was, which read as
        // the tool contradicting itself.
        DecayCheck::Counted { dead, failing, judged } if dead.is_empty() && failing.is_empty() => {
            format!("decay: none - across every project under --checkouts, every anchor of {judged} project-scoped item(s) resolves and every proof holds")
        }
        DecayCheck::Counted { dead, failing, judged } => {
            let mut out = vec![format!(
                "decay: {} anchor(s) point at nothing (those facts fire NOWHERE) and {} proof(s) now come out FALSE, across {judged} project-scoped item(s) in every project under --checkouts - each one named below; repair with revise (the file moved) or retract (the fact went with it)",
                dead.len(),
                failing.len()
            )];
            out.extend(name_rot("dead anchor", dead, full));
            out.extend(name_rot("false proof", failing, full));
            out.join("\n")
        }
    }
}
