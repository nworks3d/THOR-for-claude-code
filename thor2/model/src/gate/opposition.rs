use super::*;

/// The literal(s) `check` requires PRESENT in its named file - `None` for a
/// check whose predicate is not "requires a literal present" (`PathExists`,
/// `Absent`, `AbsentAll`, `Forbidden`), or for `Requires`, whose own literals
/// are required in a CALL, never a file. Kept as its own real match arm for
/// `Requires` rather than folded into the catch-all `None` - see
/// `opposing_literals`'s own doc comment for why, exhaustive by
/// construction, the same reason `crate::check::run`'s own `Forbidden`/
/// `Requires` arms stay real code rather than `unreachable!()`.
fn positive_literals(check: &Check) -> Option<Vec<&str>> {
    match check {
        Check::Contains { literal, .. } => Some(vec![literal.as_str()]),
        Check::Requires { required, .. } => Some(required.iter().map(String::as_str).collect()),
        Check::PathExists { .. } | Check::Absent { .. } | Check::AbsentAll { .. } | Check::Forbidden { .. } => None,
    }
}

/// The mirror of `positive_literals`: the literal(s) `check` requires ABSENT
/// from its named file.
fn negative_literals(check: &Check) -> Option<Vec<&str>> {
    match check {
        Check::Absent { literal, .. } => Some(vec![literal.as_str()]),
        Check::AbsentAll { literals, .. } => Some(literals.iter().map(String::as_str).collect()),
        Check::PathExists { .. } | Check::Contains { .. } | Check::Forbidden { .. } | Check::Requires { .. } => None,
    }
}

/// The literal(s) on which `a` and `b` are in DIRECT OPPOSITION - empty when
/// they are not. See `check_opposition`'s own doc comment (GROUND 29) for
/// what that means and why. Kept as its own pure function, free of any
/// rival's id or text, so `serve/examples/check_contradictions.rs` - the
/// read-only census this ground's own numbers came from - measures the
/// IDENTICAL rule the gate enforces, rather than keeping a second,
/// driftable copy of it (the same reason `duplicate_pairs.rs` calls
/// `store::normalize_for_comparison`/`word_set`/`jaccard_similarity` instead
/// of re-deriving near-duplicate detection on its own).
///
/// Checked both ways round (`a` positive against `b` negative, and `b`
/// positive against `a` negative) since a pair is unordered - either side
/// may be the one written as the positive check. Comparison is byte-for-byte
/// exact, never a substring or a case-fold - exactly how `crate::check::run`
/// itself compares a literal against a file's content (`str::contains`). A
/// looser match would refuse two checks anchored to literals that merely
/// look alike, never the same literal at all.
pub fn opposing_literals(a: &Check, b: &Check) -> Vec<String> {
    fn shared<'a>(positive: &[&'a str], negative: &[&'a str]) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        for literal in positive {
            if negative.contains(literal) && !out.contains(literal) {
                out.push(literal);
            }
        }
        out
    }
    let mut out: Vec<String> =
        shared(&positive_literals(a).unwrap_or_default(), &negative_literals(b).unwrap_or_default())
            .into_iter()
            .map(String::from)
            .collect();
    for literal in shared(&positive_literals(b).unwrap_or_default(), &negative_literals(a).unwrap_or_default()) {
        if !out.iter().any(|l| l == literal) {
            out.push(literal.to_string());
        }
    }
    out
}

/// GROUND 29: a NEW item's check may not be in DIRECT OPPOSITION with a live
/// item's own check, on the same file - one side requires an exact literal
/// PRESENT (`Contains`; `Requires` in principle, though it carries no path
/// at all and so can never actually reach this ground through `store::
/// declare`'s own same-file search - see `positive_literals`'s own doc
/// comment) while the other requires the exact SAME literal ABSENT
/// (`Absent`, `AbsentAll`). These two conditions can never both be true, for
/// any content the named file could ever hold - a structural guarantee,
/// decided entirely by the two checks' own shape (`opposing_literals`
/// above), never by reading the file. Unlike the neighbourhood toll
/// (`store::declare_in`'s own `unsettled_neighbours`), this needs no
/// filesystem and no root at all to know the two cannot coexist, so it fires
/// unconditionally on every `declare`, not only when a checkout root happens
/// to be available.
///
/// "The same file" is decided entirely by the caller (`store::
/// find_opposing_check`): the same normalised check path (`crate::normalize::
/// normalize_target`) AND the same project, compared by strict equality
/// (`None` matching only `None`) - the identical rule `unsettled_neighbours`
/// already established, for the identical reason: "a path is only unique
/// WITHIN a project" (see that function's own doc comment). This is
/// deliberately NOT `find_near_duplicate`'s own looser rule (which also
/// compares a global item against every project-scoped one): a check's path
/// names a real FILE on disk, and a global item's own path has no single
/// real file to be compared against, so there is nothing safe to conclude by
/// relating it to one specific project's copy.
///
/// MEASURED before this ground existed on the owner's real
/// store (`serve/examples/check_contradictions.rs`, phase 1 of this work):
/// of 357 live Rule/Orientation items carrying a check, 323 name a file (the
/// other 34 are `Forbidden`/`Requires`, which name no file and can never
/// pair with anything here); those 323 formed 265 same-file pairs (same
/// normalised path, same project); zero of the 265 were in direct
/// opposition. THIS GROUND CURRENTLY REFUSES NOTHING ALREADY IN THE STORE -
/// it is entirely prospective, guarding against the FIRST such contradiction
/// rather than cleaning up an existing one. The false-alarm rate the
/// decision to build this ground rests on is therefore 0 of 0 real flagged
/// pairs, not 0 of some N greater than zero - stated plainly rather than
/// dressed up as more evidence than it is. What DOES back the rule itself:
/// "one check requires literal L present, another requires the exact same L
/// absent, on the same file" is a logical contradiction by construction (P
/// and not-P), so its only possible failure mode is misjudging "the same
/// file" or "the same literal" - both of which are exact, reused comparisons
/// (`normalize_target`, `normalize_project`, byte-for-byte string equality),
/// never a fuzzy or invented one, and both were exercised against the real
/// 265 pairs with zero false positives of that kind either.
///
/// Deliberately narrow, the same three ways `declare_in`'s own toll is:
/// - Structural only, as above - never dependent on which checkout the
///   writer happens to be standing in, or on being able to reach one at all.
/// - Fires on a NEW write only. `revise` corrects an item already allowed to
///   exist - and may be the very fix an opposition here asks for - so it is
///   never blocked by this ground, the same reasoning `find_near_duplicate`
///   already applies to itself.
/// - Refuses only an EXACT opposition on the SAME literal. Two checks that
///   merely share a file, or share a topic but not a literal, are ground
///   18's business (a weak check) or nobody's, never this one's.
pub fn check_opposition(item_check: &Check, rival_id: &str, rival_text: &str, rival_check: &Check) -> Result<(), Refusal> {
    let shared = opposing_literals(item_check, rival_check);
    if shared.is_empty() {
        return Ok(());
    }
    let quoted = shared.iter().map(|l| format!("\"{l}\"")).collect::<Vec<_>>().join(", ");
    Err(Refusal::new(
        format!(
            "this item's check is in DIRECT OPPOSITION to a live item's own check on the same file: \
             one requires {quoted} present, the other requires it absent - both can never hold at the \
             same time, on any content the file could ever carry. The rival is '{rival_id}': {rival_text}"
        ),
        format!("correct one of the two - this item, or '{rival_id}' - rather than store both"),
    ))
}
