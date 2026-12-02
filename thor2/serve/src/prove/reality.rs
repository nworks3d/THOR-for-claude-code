use super::*;

/// What the log says one item's check has met in the real world - see this
/// section's own comment. Built by `reality`; `Reality::default()` is an item
/// the log knows nothing about (a brand-new write), which can never be proven.
#[derive(Debug, Clone, Default)]
pub struct Reality {
    /// Every attested refusal of this item after its current check was set
    /// (`serve::attest::is_attested_refusal`): (seq, the refused target).
    pub refusals: Vec<(i64, String)>,
    /// The seq from which the check being judged has stood unchanged in the
    /// log - `i64::MAX` when that check is not the one the log holds (a revise
    /// that is about to change it, or a fresh write).
    pub check_since: i64,
}

/// Read `id`'s real record from the log, judged for `check` - the check about
/// to be stored, which may differ from the one the log holds. Only refusals
/// that pass the attested half of the one predicate count
/// (`serve::attest::is_attested_refusal`); `bitten` tries each against the
/// check itself. Fails open to "nothing on record", never to evidence: an
/// unreadable log proves nothing.
pub fn reality(store: &EventStore, id: &str, check: Option<&Check>) -> Reality {
    let Ok(events) = store.get_events_by_entity(id) else {
        return Reality { check_since: i64::MAX, ..Default::default() };
    };
    let check_since = crate::attest::check_since(&events, check);
    let verdicts = model::store::recorded_refusal_verdicts(&events);
    let refusals = events
        .iter()
        .filter(|e| e.kind == EventKind::GateRefused)
        .filter(|e| crate::attest::is_attested_refusal(store, e, check_since, &verdicts))
        .filter_map(|e| {
            let target = serde_json::from_str::<serde_json::Value>(&e.body)
                .ok()
                .and_then(|v| v.get("target").and_then(|t| t.as_str()).map(str::to_string))?;
            (!target.trim().is_empty()).then_some((e.seq, target))
        })
        .collect();
    Reality { refusals, check_since }
}

/// A folder no trial depends on: a command check is tried here when this
/// module has no checkout to try it in, never in the process's own working
/// folder.
pub(crate) fn neutral_root() -> PathBuf {
    std::env::temp_dir()
}

/// Whether `item`'s CURRENT check would refuse the real call `text` - through
/// the hook's own pipeline (`teeth::refuses_call`), never a second matcher.
/// `None` when the check does not read a call at all (a file check), so a
/// caller knows the question could not be asked rather than reading it as
/// "let through".
pub(crate) fn refuses_real_call(id: &str, item: &Item, text: &str) -> Option<bool> {
    match (&item.check, forbidden_reach(item)) {
        (Some(Check::Forbidden { .. }), ForbiddenReach::Command(_)) | (Some(Check::Requires { .. }), _) => {
            Some(teeth::refuses_call(id, item, text, &neutral_root()))
        }
        _ => None,
    }
}

/// The real-world evidence that `item`'s current check bites, or `None` - see
/// this section's own comment for the one kind that counts and why nothing
/// else does. The returned sentence names the exact call and its log seq, so
/// a reader can disagree with it.
pub fn bitten(id: &str, item: &Item, reality: &Reality) -> Option<String> {
    item.check.as_ref()?;
    for (seq, target) in &reality.refusals {
        match refuses_real_call(id, item, target) {
            Some(true) => {
                return Some(format!("the real hook refused `{target}` (log seq {seq}), and this check still refuses it"));
            }
            Some(false) => {}
            None if *seq > reality.check_since => {
                return Some(format!("the real hook refused a write to {target} (log seq {seq}) under this same check"));
            }
            None => {}
        }
    }
    None
}

/// Whether a rule the trial stored as "wired, not proven" has MEANWHILE been proven by the real
/// hook refusing a real call under its current check. The label is written when the rule is
/// written, not when the hook refuses, so it goes stale (49 rules on one real store): readers
/// (`get`, doctor) ask the refusals on record instead of trusting the stored label.
pub fn proven_by_refusals_since(store: &EventStore, id: &str, item: &Item) -> bool {
    item.check.is_some() && bitten(id, item, &reality(store, id, item.check.as_ref())).is_some()
}

/// `item` as a reader should show it: the wired label becomes the proven one when
/// `proven_by_refusals_since`.
pub fn with_current_teeth_label(store: &EventStore, id: &str, item: &mut Item) {
    if item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG) && proven_by_refusals_since(store, id, item) {
        item.tags.retain(|t| t != model::store::TEETH_WIRED_TAG);
        item.tags.push(model::store::TEETH_PROVEN_TAG.to_string());
    }
}

/// The commit where `literal` last entered or left `path` in the checkout at
/// `root` (`git log -S<literal> --format=%h -1 -- <path>`): the literal really
/// lived in that file, so an absent check naming it is about a real mistake.
/// Sets the proven label only, never settlement (Q4). `None` when git finds
/// nothing, or cannot run.
pub fn lived_in_history(root: &Path, path: &str, literal: &str) -> Option<String> {
    if literal.is_empty() {
        return None;
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["log", &format!("-S{literal}"), "--format=%h", "-1", "--", path])
        .output()
        .ok()?;
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !commit.is_empty()).then_some(commit)
}
