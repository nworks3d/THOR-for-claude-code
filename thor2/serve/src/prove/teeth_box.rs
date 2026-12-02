use super::*;

/// The box a fact falls into once `teeth_box` has actually tried its teeth -
/// see `model::store::TEETH_TAG_PREFIX`'s own doc comment for the label this
/// becomes on the stored item, and for why the writer can never set it.
///
/// FIVE BOXES, not six, whatever the variant count below reads: `KeepRefusing`
/// is not a box at all, it is the one write-time refusal this task's own
/// brief keeps exactly as it was (a `Forbidden` check with neither an
/// `Always` binding nor a `Command` target - see `prove_forbidden`'s own
/// "neither reach exists" arm); `NotApplicable` means Change 2 simply does
/// not apply (light, and no refusing-kind check) - nothing is tried, nothing
/// is labelled, nothing is refused. `ProvenGuard` is the one box that means
/// what it says: BOTH sides held (see this file's own top-of-file doc
/// comment, "TWO SIDES, NOT ONE"). `RefusesLegitimateUse` and
/// `AnchorCollapsed` are the two ways a check that DOES reach can still fail
/// to earn that box - refused the clean form too, or had no clean form to
/// try at all. `Informing` is the last one, reached several different ways
/// `note` tells apart in prose - tried and toothless on the forbidden side
/// alone, or nothing to try at all - because the write gate must never
/// refuse ANY of the last four: "the knowledge always gets in" holds for
/// every box but `KeepRefusing`, unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeethBox {
    /// Not heavy, and carries no refusing-kind check - this fact does not
    /// owe a proof at all.
    NotApplicable,
    /// The one shape still refused outright, unchanged from before this
    /// module also decided the other three: a `Forbidden` check that can
    /// never reach anything, whatever it looks like.
    KeepRefusing(String),
    /// PROVEN AGAINST REALITY: the check has bitten a real call
    /// on record - `evidence` names it (see `bitten`) - and, where a
    /// synthesised two-sided test can be built at all, that test held too
    /// (`forbidden_tried`/`clean_tried`, `None` for a file check that only a
    /// real write can try). The only box a counter of real teeth may count.
    ProvenGuard { evidence: String, forbidden_tried: Option<String>, clean_tried: Option<String> },
    /// WIRED, NOT PROVEN: BOTH synthesised sides held - the
    /// forbidden form was refused and the clean one let through - but nothing
    /// in the log shows this check ever meeting a real call. It is reach,
    /// never a tooth: the attempt was built from the rule's own literal, so a
    /// literal no command will ever carry lands here exactly as a good one
    /// does. Never counted as proven; `note` says what would prove it.
    Wired { forbidden_tried: String, clean_tried: String, note: String },
    /// THE THIRD OUTCOME: the guard refused the forbidden form
    /// AND the clean, legitimate one - it cannot tell a genuine violation of
    /// this fact apart from ordinary, authorised use of the very same
    /// anchor. Never filed as `ProvenGuard` (it is not one) and never filed
    /// quietly as `Informing` either: a rule that refuses legitimate work is
    /// the most expensive failure this system has (see this file's own
    /// top-of-file doc comment) and earns its own plain label, never a
    /// footnote. The write still goes through - only the label says what was
    /// found.
    RefusesLegitimateUse { forbidden_tried: String, clean_tried: String, note: String },
    /// THE COLLAPSED CASE: the fact's own anchor already
    /// contains one of the check's own literals, so no clean form free of
    /// that literal could ever be built from the anchor at all - the
    /// two-sided test never even ran (`anchor_and_literals_for_collapse`/
    /// `collapsed_literal`, tried BEFORE either side of `prove`). Exactly as
    /// indistinguishable from an over-blocking rule as `RefusesLegitimateUse`
    /// is, for a structural reason rather than a tested one - never dressed
    /// up as `ProvenGuard`.
    AnchorCollapsed { anchor: String, literal: String, note: String },
    /// Tried and let straight through on the forbidden side alone (the
    /// clean side is never even reached in that case - see `teeth_box`'s own
    /// body), or nothing to try at all - `tried` tells the two apart (`Some`
    /// for the former, `None` for the latter); `note` is the full,
    /// human-readable explanation either way, including the concrete
    /// correction a reader can act on without opening a source file.
    Informing { tried: Option<String>, note: String },
}

/// Whether `severity` alone is heavy enough that Change 2 applies regardless
/// of what the check looks like.
pub(crate) fn is_heavy(severity: Option<Severity>) -> bool {
    matches!(severity, Some(Severity::Irreversible) | Some(Severity::Costly))
}

/// Whether `check` is one of the four REFUSING kinds this task names -
/// `Forbidden`, `Absent`, `AbsentAll`, `Requires` - the second, independent
/// reason Change 2 applies, regardless of severity. `PathExists`/`Contains`
/// are deliberately excluded: neither refuses an INTRODUCTION the way these
/// four do (see this file's own top-of-file doc comment on scope).
pub(crate) fn is_refusing_kind(check: Option<&Check>) -> bool {
    matches!(
        check,
        Some(Check::Forbidden { .. }) | Some(Check::Absent { .. }) | Some(Check::AbsentAll { .. }) | Some(Check::Requires { .. })
    )
}

/// A short, concrete correction for a `Silent` (tried, toothless) outcome -
/// which anchor or which literal a reader would change, named by the check's
/// own shape, so the receipt names a fix without sending anyone to open a
/// source file. Never a claim that this IS the fix (see `prove`'s own doc
/// comment on the limit of what reach alone can prove: a typo in the literal
/// itself is invisible to this whole module) - only the one place left to
/// look.
pub(crate) fn correction_hint(item: &Item) -> String {
    match &item.check {
        Some(Check::Forbidden { .. }) => {
            let has_command =
                item.bindings.iter().any(|b| matches!(b, Binding::Target { kind: TargetKind::Command, .. }));
            if has_command {
                "check the command binding's own text against how the command is really typed, or the literal's own spelling".to_string()
            } else {
                "check the literal's own spelling - it does not appear in what actually gets written".to_string()
            }
        }
        Some(Check::Absent { path, .. }) | Some(Check::AbsentAll { path, .. }) => format!(
            "bind a path target equal to '{path}', or a dir target containing it - as stored, none of this item's own bindings reach a write to its own check_path"
        ),
        Some(Check::Requires { when, .. }) => {
            format!("check the command binding's own text against how '{when}' is really typed")
        }
        _ => "give this fact a binding that actually reaches what it claims to guard".to_string(),
    }
}

/// A short, concrete correction for a `RefusesLegitimateUse` outcome - a
/// DIFFERENT fix from `correction_hint` above, and deliberately its own
/// function rather than a shared one: `correction_hint` is for a check that
/// reaches the WRONG place (a wrong anchor, or nothing at all); this one is
/// for a check that reaches the RIGHT place and then refuses too much once
/// there - the anchor is fine, the match itself is too broad to tell a
/// violation apart from ordinary use.
pub(crate) fn over_blocking_hint(item: &Item) -> String {
    match &item.check {
        Some(Check::Forbidden { .. }) => {
            "the literal itself may be too short or too common - check whether it also appears in ordinary, \
             legitimate use of this same command or file, and narrow it to the exact dangerous fragment"
                .to_string()
        }
        Some(Check::Absent { .. }) | Some(Check::AbsentAll { .. }) => {
            "the guard refused content that never carried any of this check's own literals - check the anchored \
             file's own real content and bindings against what this rule actually forbids, the reach may be \
             broader than intended"
                .to_string()
        }
        Some(Check::Requires { required, .. }) => format!(
            "the guard still refused a call that carried {required:?} - check the requirement is spelled exactly \
             the way it really appears in a call that satisfies it"
        ),
        _ => "narrow this check so it stops refusing ordinary, legitimate use of its own anchor".to_string(),
    }
}

/// The write-time decision Change 2 adds: whether `item` even owes a proof
/// (`is_heavy`/`is_refusing_kind`), and which box it falls into once `prove`
/// has actually tried it. Never refuses on its own account except the one
/// preserved shape (`TeethBox::KeepRefusing`) - see `TeethBox`'s own doc
/// comment. The caller (`mcp::remember`/`mcp::revise`) is what turns the
/// four write-through boxes into the stored tag and the write receipt;
/// nothing here writes anything.
///
/// ORDER: the collapsed case is checked FIRST and unconditionally, before
/// `prove` ever runs - see `anchor_and_literals_for_collapse`'s own doc
/// comment for why this can never be discovered any other way. Only once
/// that clears does the forbidden side run; the clean side (`prove_clean`)
/// runs ONLY when the forbidden side actually fired - if it did not, the
/// fact is already toothless from that one side alone, and testing legitimate
/// use of a check that catches nothing yet would add nothing but confusion.
pub fn teeth_box(id: &str, item: &Item, root: Option<&Path>, reality: &Reality) -> TeethBox {
    if !is_heavy(item.severity) && !is_refusing_kind(item.check.as_ref()) {
        return TeethBox::NotApplicable;
    }
    if let Some((anchor, literals)) = anchor_and_literals_for_collapse(item) {
        if let Some(literal) = collapsed_literal(anchor, literals) {
            // A collapsed anchor refuses every call on it, by construction. When
            // the log shows it doing exactly that to a real call, that is a
            // tooth that bit - the question of whether the anchor is meant to be
            // that specific is still named, but no longer a reason to count
            // this as unproven and push someone into swapping a working check
            // for an invented one
            // of the Stop hook, in a test on a copy of a real store).
            if let Some(evidence) = bitten(id, item, reality) {
                return TeethBox::ProvenGuard {
                    evidence: format!(
                        "{evidence}; its anchor '{anchor}' contains its own literal '{literal}', so it refuses every call \
                         on that anchor - which is what it did"
                    ),
                    forbidden_tried: None,
                    clean_tried: None,
                };
            }
            return TeethBox::AnchorCollapsed {
                anchor: anchor.to_string(),
                literal: literal.to_string(),
                note: format!(
                    "the anchor '{anchor}' already contains the check's own literal '{literal}' - there is no \
                     literal-free form of this anchor left to test as legitimate use, so no probe can ever tell \
                     this rule apart from one that blocks everything reaching that anchor. This needs a person to \
                     look: either the anchor is deliberately this specific and the check is fine as it stands, or \
                     the anchor should name less and let the literal alone do the forbidding."
                ),
            };
        }
    }
    match prove(id, item, root) {
        Proof::Fires(forbidden_tried) => match prove_clean(id, item, root) {
            Proof::Silent(clean_tried) => match bitten(id, item, reality) {
                Some(evidence) => TeethBox::ProvenGuard {
                    evidence,
                    forbidden_tried: Some(forbidden_tried),
                    clean_tried: Some(clean_tried),
                },
                None => TeethBox::Wired {
                    note: format!(
                        "tried forbidden: {forbidden_tried}; refused. Tried clean: {clean_tried}; let through. That is \
                         reach only: both attempts were built from this rule's own literal, so they prove the check is \
                         wired, never that the literal is the mistake. Nothing in the log shows it meeting a real call \
                         yet - it counts as proven the first time the real hook refuses a real call with it, or when a \
                         real call this rule already fired on carries the literal"
                    ),
                    forbidden_tried,
                    clean_tried,
                },
            },
            Proof::Fires(clean_tried) => {
                let note = format!(
                    "tried forbidden: {forbidden_tried}; the guard refused it, correctly. Tried clean: \
                     {clean_tried}; the guard refused this too, and it should not have - this is ordinary, \
                     legitimate use of the same anchor, carrying none of the check's own literals. {}",
                    over_blocking_hint(item)
                );
                TeethBox::RefusesLegitimateUse { forbidden_tried, clean_tried, note }
            }
            // Defensive, should be unreachable: the clean side reuses the
            // identical reach and currency the forbidden side just proved,
            // synchronously, with nothing in between that could change the
            // filesystem or the item. Never promoted to `ProvenGuard` on an
            // assumption if it somehow does happen - reported plainly
            // instead, exactly like every other defensive branch in this
            // file (see `Proof::NotProvable`'s own doc comment).
            other => TeethBox::Informing {
                tried: Some(forbidden_tried.clone()),
                note: format!(
                    "tried: {forbidden_tried}; the guard refused it, but the clean, literal-free form of the \
                     identical anchor could not be tried under the same conditions ({other:?}) - reported rather \
                     than assumed proven"
                ),
            },
        },
        Proof::Silent(tried) => {
            let note = format!("tried: {tried}; the guard let it straight through - {}", correction_hint(item));
            TeethBox::Informing { tried: Some(tried), note }
        }
        Proof::AnchorMissing(path) => TeethBox::Informing {
            tried: None,
            note: format!(
                "the check's own path '{path}' does not currently exist, so this could not be tried at all - a missing anchor, not a wrong one"
            ),
        },
        Proof::NotProvable(why) if why.starts_with("a forbidden check reaches only") => {
            TeethBox::KeepRefusing(format!("REFUSED: {why}. As written it can never fire, whatever it looks like."))
        }
        // No synthesised attempt is possible here (a check that reads a file,
        // with no working copy, or one that can only be proven against real
        // content) - but the log may still hold the real thing: the real hook
        // refusing a real write under this very check.
        Proof::NotProvable(why) => match bitten(id, item, reality) {
            Some(evidence) => TeethBox::ProvenGuard { evidence, forbidden_tried: None, clean_tried: None },
            None => TeethBox::Informing { tried: None, note: format!("nothing to try: {why}") },
        },
    }
}
