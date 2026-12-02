use super::*;

/// Which optional fields a caller explicitly asked `revise` to clear, so a
/// deliberate clear can be told apart from a caller that simply forgot to
/// carry a field forward. `revise` above stays exactly as written - it
/// compares two `Item`s and nothing else, on purpose, so its own tests keep
/// proving the unconditional protection unchanged - because it cannot be
/// the one to see intent: intent lives in how a CALLER built `updated`
/// (did it copy `existing.field` forward, or was it told to blank it?),
/// never in the two finished items themselves. `ClearedFields::baseline`
/// (below) is the one place that turns "the caller asked to clear field X"
/// into something `revise`'s existing comparison already knows how to
/// honour, without changing that comparison at all.
///
/// Exactly the six fields the MCP/CLI convention documents as clearable via
/// an empty-string argument: severity, project, expires, key, falsifier,
/// check. `bindings` and `tags` are deliberately absent - neither carries an
/// "omit keeps, empty clears" convention (an empty list is always refused
/// for both; see their call sites), so there is no legitimate clear for this
/// type to ever encode for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearedFields {
    pub severity: bool,
    pub project: bool,
    pub expires: bool,
    pub key: bool,
    pub falsifier: bool,
    pub check: bool,
}

impl ClearedFields {
    /// `existing`, with exactly the fields marked `true` above already
    /// blanked out - the comparison baseline a caller should hand `revise`
    /// (in place of the real `existing`) once it knows which fields were
    /// deliberately cleared. Sound because `existing` has exactly one job in
    /// `store::revise`: the ground-9 comparison against `updated` (the
    /// persisted body always comes from `updated`, never from `existing` -
    /// see `store::revise`'s own body). Blanking a field HERE, before that
    /// comparison ever runs, means its absence from `updated` no longer
    /// reads as a silent loss for exactly the fields named `true`; every
    /// field left `false` keeps its real value, so a field that vanishes
    /// WITHOUT this signal is still refused exactly as before - see this
    /// module's own `cleared_fields` tests below, and `ClearedFields::
    /// default` (all `false`) is a no-op that returns `existing` itself
    /// unchanged.
    pub fn baseline(self, existing: &Item) -> Item {
        let mut baseline = existing.clone();
        if self.severity {
            baseline.severity = None;
        }
        if self.project {
            baseline.project = None;
        }
        if self.expires {
            baseline.expires = None;
        }
        if self.key {
            baseline.key = None;
        }
        if self.falsifier {
            baseline.falsifier = None;
        }
        if self.check {
            baseline.check = None;
        }
        baseline
    }
}

/// One of the five ways a revise can WEAKEN a Rule/Orientation that carries a
/// check - see `weakenings` below for the exhaustive definition. `label` is
/// the short name a successful revise's own reply echoes back ("check
/// cleared"); `problem` is the full sentence GROUND 28 names it with when
/// `because` is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weakening {
    pub label: &'static str,
    pub problem: String,
}

/// Every way `updated` weakens `before` - a Rule or Orientation that CARRIES
/// A CHECK, i.e. `before.check.is_some()`, or one marked irreversible or
/// costly. A LIGHT item with no check has nothing this function protects: it
/// returns empty for one regardless of what else changes. A HEAVY one with no
/// check is protected on two of the five shapes - lowering
/// or clearing its severity, and removing a binding (see the branch below for
/// why); narrowing its scope stays free.
///
/// Five shapes, decided by task report and not re-opened here:
/// clearing the check; changing its kind, path or literal(s); lowering or
/// clearing severity (`item::severity_rank`'s own order: irreversible >
/// costly > house_style > none, so a rank that GROWS is a severity that
/// weakened); removing any binding, whichever kind (Target, Moment or
/// Always); narrowing scope from global to a project. Everything else - a
/// text, tag or falsifier edit, ADDING a binding, RAISING severity, adding a
/// check where none stood, or simply keeping one - is deliberately absent:
/// this list is exhaustive, not illustrative, so a shape not named here is a
/// shape `because` is never demanded for.
///
/// `before` must be the item exactly as `store::show` returns it, NEVER the
/// `ClearedFields`-blanked baseline `revise` above compares `updated` against
/// for its own, unrelated ground 9 - a baseline blanked for a legitimate
/// clear already reads, to that comparison, as "this field was never there",
/// which is exactly how a `check_kind ""` (or a `severity ""`) could disarm a
/// proof-backed rule with nothing but silence. THE HOLE this function exists
/// to close.
pub fn weakenings(before: &Item, updated: &Item) -> Vec<Weakening> {
    let mut found = Vec::new();
    if before.check.is_none() {
        // A HEAVY RULE IS NOT FREE TO WEAKEN JUST BECAUSE IT HAS NO CHECK
        // The grandfather above let a rule marked irreversible
        // or costly be lowered to house style, have its severity cleared, or
        // be moved off the one anchor it fires on, with no word of why -
        // measured on a copy of a real store, all three went straight
        // through. The severity IS the owner's statement that being wrong
        // here is expensive; dropping it, or the place the rule fires, is
        // the same act as dropping a check, and it owes the same one
        // sentence.
        let heavy = before.kind.can_fire()
            && matches!(before.severity, Some(Severity::Irreversible) | Some(Severity::Costly));
        if heavy {
            if severity_rank(before.severity) < severity_rank(updated.severity) {
                found.push(Weakening {
                    label: if updated.severity.is_none() { "severity cleared" } else { "severity lowered" },
                    problem: "this lowers the severity of a rule marked irreversible or costly".to_string(),
                });
            }
            if binding_removed(&before.bindings, &updated.bindings) {
                found.push(Weakening {
                    label: "binding removed",
                    problem: "this removes a binding from a rule marked irreversible or costly, narrowing where it \
                              can ever fire"
                        .to_string(),
                });
            }
        }
        return found;
    }
    match (&before.check, &updated.check) {
        (Some(_), None) => found.push(Weakening {
            label: "check cleared",
            problem: "this clears the check of a rule that can refuse a write".to_string(),
        }),
        (Some(old), Some(new)) if old != new => found.push(Weakening {
            label: "check changed",
            problem: "this changes the check of a rule that can refuse a write".to_string(),
        }),
        _ => {}
    }
    if severity_rank(before.severity) < severity_rank(updated.severity) {
        found.push(Weakening {
            label: if updated.severity.is_none() { "severity cleared" } else { "severity lowered" },
            problem: "this lowers the severity of a rule that can refuse a write".to_string(),
        });
    }
    if binding_removed(&before.bindings, &updated.bindings) {
        found.push(Weakening {
            label: "binding removed",
            problem: "this removes a binding from a rule that can refuse a write, narrowing where it can ever fire"
                .to_string(),
        });
    }
    // Taking the owner's go off a requires check lets an agent
    // answer it by typing the marker in its own call again.
    if crate::store::is_owner_approval(before) && !crate::store::is_owner_approval(updated) {
        found.push(Weakening {
            label: "owner approval dropped",
            problem: "this takes the owner's go off a requires check, so a marker an agent types in its own call would answer it again"
                .to_string(),
        });
    }
    if before.project.is_none() && updated.project.is_some() {
        found.push(Weakening {
            label: "scope narrowed",
            problem: "this narrows a rule that can refuse a write from global to one project".to_string(),
        });
    }
    found
}

/// Whether `updated` has lost at least one binding `before` carried.
/// Multiset-safe - a binding repeated twice in `before` needs two surviving
/// copies in `updated`, not merely one - because `Binding` derives neither
/// `Ord` nor `Hash` to sort or bucket by; order-independent, since only
/// whether every prior binding still has a match matters, never which
/// position it holds.
fn binding_removed(before: &[Binding], updated: &[Binding]) -> bool {
    let mut remaining: Vec<&Binding> = updated.iter().collect();
    for binding in before {
        match remaining.iter().position(|b| *b == binding) {
            Some(pos) => {
                remaining.remove(pos);
            }
            None => return true,
        }
    }
    false
}

/// GROUND 28: a revise that WEAKENS a Rule/Orientation requires `because` -
/// one sentence saying why - because a `revise` this powerful was the one
/// write left with no reason at all. the
/// shapes are `weakenings_widened`'s, for EVERY Rule/Orientation, light and
/// checkless included (A6): choosing no severity and no check is no way out,
/// and a rule moved to a kind that never fires (a Report) is taken off the
/// rule track exactly like a retract (D16).
///
/// Why: `retract` has always
/// demanded a reason (`store::retract`); `revise` never did, and ground 9
/// above (the unconditional field-preservation check) is exactly the wrong
/// tool to demand one with, because `ClearedFields` has to be able to blank a
/// field ON PURPOSE for an ordinary, honest clear - severity, project,
/// expires, key, falsifier and check all document "pass an empty string to
/// clear it", and ground 9 must keep honouring that unconditionally. The same
/// assistant a proof-backed rule just refused could revise that very rule
/// with `check_kind ""` and no reason at all, or lower its severity, or drop
/// the one binding that reaches the file it protects - and ground 9 would
/// never notice, because the baseline it compares against is blanked before
/// the comparison ever runs (see `ClearedFields::baseline`'s own doc
/// comment). History would show WHAT changed and never WHY.
///
/// Refuses only when `weakenings` finds something AND `because` is blank or
/// missing; a revise for which `weakenings` finds nothing never reaches this
/// function's own refusal, whatever `because` says or does not say. When
/// weakening IS found, `because` is returned right back in the `Ok` alongside
/// every shape found, so a caller can both name the weakening and echo the
/// reason - see `store::revise_because` for where it is then stored, and
/// `history` for where it is read back.
pub fn revise_weakening(before: &Item, updated: &Item, because: Option<&str>) -> Result<Vec<Weakening>, Refusal> {
    let found = weakenings_widened(before, updated);
    if found.is_empty() {
        return Ok(found);
    }
    if because.map(str::trim).unwrap_or("").is_empty() {
        let problems: Vec<&str> = found.iter().map(|w| w.problem.as_str()).collect();
        return Err(Refusal::new(
            format!("{}, with no `because`", problems.join("; ")),
            "give `because`: one sentence saying why this weakening is right - `because` is written into \
             this item's own history, same as retract's reason, so the owner can read why a rule that could \
             refuse a write lost its teeth",
        ));
    }
    Ok(found)
}

/// Every write-time refusal of one revise, in ONE answer. Field case
/// A revise was refused for its length, then for a weakening, then
/// (had it got that far) for A4 - one problem per round trip, each hiding the
/// next. This runs the grounds `revise` checks (the length and the rest), the
/// weakening ground and A4 together and joins whatever they found.
///
/// `gate_before` is the baseline `revise` judges field loss against,
/// `weak_before` the true head the weakenings and A4 compare with. A4 is
/// added to the answer only when `a4_always` or when another ground already
/// refuses: a caller whose trial decides A4 itself (a check that turns out to
/// have no tooth never reaches it) must not gain a refusal of its own here.
pub fn revise_refusals(
    gate_before: &Item,
    weak_before: &Item,
    updated: &Item,
    because: Option<&str>,
    a4_always: bool,
) -> Result<(), Refusal> {
    let mut found: Vec<Refusal> = Vec::new();
    found.extend(revise(gate_before, updated).err());
    found.extend(revise_weakening(weak_before, updated, because).err());
    if a4_always || !found.is_empty() {
        found.extend(a4_ground(Some(weak_before), updated, None).err());
    }
    match found.len() {
        0 => Ok(()),
        1 => Err(found.remove(0)),
        n => Err(Refusal::new(
            format!(
                "this revise has {n} problems: {}",
                found.iter().enumerate().map(|(i, r)| format!("({}) {}", i + 1, r.problem)).collect::<Vec<_>>().join("; ")
            ),
            format!(
                "fix all {n} in one revise: {}",
                found.iter().enumerate().map(|(i, r)| format!("({}) {}", i + 1, r.fix)).collect::<Vec<_>>().join("; ")
            ),
        )),
    }
}

/// Whether two path fragments name the same file with different amounts of
/// directory in front: one is the other with a leading part dropped (or added),
/// compared with `/` and case folded. `server/test/a.js` and `test/a.js` are
/// the same file seen from two folders; `a.js` alone and `x/a.js` are not
/// compared (a bare name has no directory to drop).
pub(crate) fn same_path_by_suffix(a: &str, b: &str) -> bool {
    if !path_token(a) || !path_token(b) {
        return false;
    }
    let norm = |p: &str| p.replace('\\', "/").to_lowercase();
    let (a, b) = (norm(a), norm(b));
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.contains('/') && long.ends_with(&format!("/{short}")))
}

/// Whether `updated` lost at least one Command, Path or Dir anchor `before`
/// carried (removed, or replaced by another value). Multiset-safe, like
/// `binding_removed`.
fn anchor_removed(before: &[Binding], updated: &[Binding]) -> bool {
    let is_anchor =
        |b: &&Binding| matches!(b, Binding::Target { kind: TargetKind::Command | TargetKind::Path | TargetKind::Dir, .. });
    let before: Vec<Binding> = before.iter().filter(is_anchor).cloned().collect();
    let updated: Vec<Binding> = updated.iter().filter(is_anchor).cloned().collect();
    binding_removed(&before, &updated)
}

/// A6: every way `updated` weakens `before`, widened to EVERY Rule and
/// Orientation - light and checkless included, because choosing no severity
/// and no check must not be a way out.
///
/// Everything `weakenings` finds, plus, for any `before` that can fire:
/// - a teeth candidate of the text (`teeth_candidates`, text sources only)
///   that the new text no longer holds - THOR builds teeth from the text, so
///   dropping a fragment from it is dropping a tooth it could build;
/// - a Command, Path or Dir anchor removed or replaced;
/// - the check changed or cleared (`weakenings` already names this for every
///   item that carries a check, so nothing is added for it here);
/// - severity lowered or cleared;
/// - the kind changed to one that can never fire (a Report above all): it is
///   never tried and never fires, so this takes the rule off the rule track
///   exactly like a retract (D16).
///
/// A shape `weakenings` already names is listed once, in its words. The
/// ground of the two tracks: `revise_weakening` reads this.
pub fn weakenings_widened(before: &Item, updated: &Item) -> Vec<Weakening> {
    let mut found = weakenings(before, updated);
    if !before.kind.can_fire() {
        return found;
    }
    let mut add = |w: Weakening| {
        if !found.iter().any(|f| f.label == w.label) {
            found.push(w);
        }
    };
    if !updated.kind.can_fire() {
        let kind = serde_json::to_string(&updated.kind).unwrap_or_default().trim_matches('"').to_string();
        add(Weakening {
            label: "taken off the rule track",
            problem: format!(
                "this changes a rule into a {kind}, which is never tried and never fires - it takes the rule off the \
                 rule track exactly like a retract"
            ),
        });
    }
    let text_values = |item: &Item| -> Vec<String> {
        teeth_candidates(item).into_iter().filter(|c| c.source.is_text()).map(|c| c.value).collect()
    };
    let kept = text_values(updated);
    let gone: Vec<String> =
        text_values(before).into_iter().filter(|v| !kept.iter().any(|k| k == v || same_path_by_suffix(v, k))).collect();
    // A rule that never had a tooth (the trial's own `teeth:note` label, which
    // only THOR writes, and no check) loses nothing when a fragment leaves its
    // text: there was nothing built from it to take away. Field case
    // A path only shortened, on a note, was refused for a missing
    // `because`.
    let had_no_tooth = before.check.is_none() && before.tags.iter().any(|t| t == crate::store::TEETH_NOTE_TAG);
    if !gone.is_empty() && !had_no_tooth {
        add(Weakening {
            label: "text candidate removed",
            problem: format!(
                "this revise removes {} from the text, and THOR builds teeth from it",
                quoted_list(&gone)
            ),
        });
    }
    if anchor_removed(&before.bindings, &updated.bindings) {
        add(Weakening {
            label: "binding removed",
            problem: "this removes or replaces a command, path or dir anchor, narrowing where the rule can ever fire"
                .to_string(),
        });
    }
    if severity_rank(before.severity) < severity_rank(updated.severity) {
        add(Weakening {
            label: if updated.severity.is_none() { "severity cleared" } else { "severity lowered" },
            problem: "this lowers the severity of a rule".to_string(),
        });
    }
    found
}

/// What a revise of a rule that needs THE OWNER'S GO (`store::is_owner_approval`)
/// loosens, in plain words - empty for any other rule, and empty when the
/// revise only narrows or strengthens it. These are the changes that need the
/// owner's own whole message quoted (`serve::unpin_gate`): everything
/// `weakenings_widened` finds, except a check change that keeps the same
/// trigger and neither adds an answer nor widens the exemption, plus an
/// exemption that is new or wider. A retract of such a rule is judged by the
/// caller (it has no `updated`).
pub fn owner_rule_loosened(before: &Item, updated: &Item) -> Vec<String> {
    if !crate::store::is_owner_approval(before) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for w in weakenings_widened(before, updated) {
        if w.label == "check changed" {
            continue;
        }
        out.push(w.problem);
    }
    if let (Some(old), Some(new)) = (&before.check, &updated.check) {
        if old != new {
            let narrower = match (old, new) {
                (
                    Check::Requires { when: wa, required: ra, exempt: ea },
                    Check::Requires { when: wb, required: rb, exempt: eb },
                ) => wa == wb && rb.iter().all(|r| ra.contains(r)) && eb.iter().all(|e| ea.contains(e)),
                _ => false,
            };
            if !narrower {
                out.push(match (old, new) {
                    (Check::Requires { exempt: ea, .. }, Check::Requires { exempt: eb, .. }) if eb.iter().any(|e| !ea.contains(e)) => {
                        "this adds or widens what a call may hold to pass the rule without the owner's go".to_string()
                    }
                    _ => "this changes the check of a rule that needs the owner's go".to_string(),
                });
            }
        }
    }
    out
}
