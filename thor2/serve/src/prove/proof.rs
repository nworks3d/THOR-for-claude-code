use super::*;

/// What trying the check actually showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// The guard refused the attempt. Carries the attempt that was refused,
    /// so a caller can say what was proven rather than assert that something
    /// was.
    Fires(String),
    /// The guard let the attempt through. Carries what was tried, because the
    /// attempt is the evidence and a reader needs to see it to fix the rule.
    Silent(String),
    /// An anchored check (`Absent`/`AbsentAll`) whose own path does not
    /// resolve on disk RIGHT NOW, relative to the root it was tried against -
    /// a DIFFERENT outcome from `Silent`, on purpose: `Silent` means the
    /// check was actually run and declined to refuse (a "wrong anchor" in
    /// the sense that this item's own binding never reaches a write to its
    /// check's own path); this means the check could not even be RUN,
    /// because the one thing it is anchored to is not there right now.
    /// Carries the check's own path.
    AnchorMissing(String),
    /// Nothing to try: no check, a kind that cannot be tried without a
    /// working copy (`PathExists`/`Contains` - see this module's own doc
    /// comment on scope; `serve::teeth` tries those against the registered
    /// working copy), an empty literal/command-binding set that should
    /// never reach a live item in the first place, or an anchored check with
    /// no root to resolve against. Never dressed up as any of the other three.
    NotProvable(&'static str),
}

/// Try the rule's own check against an attempt it claims to forbid. `root` is
/// where an anchored check's own path is resolved (`Absent`/`AbsentAll`
/// only - `Forbidden`/`Requires` need none, see this module's own doc
/// comment); `None` means an anchored check can never be tried, exactly like
/// every other anchored proof in this crate when no root was ever resolved.
pub fn prove(id: &str, item: &Item, root: Option<&Path>) -> Proof {
    match &item.check {
        Some(Check::Forbidden { literals }) => prove_forbidden(id, item, literals),
        Some(Check::Absent { path, literal }) => test_anchored(id, item, path, std::slice::from_ref(literal), root),
        Some(Check::AbsentAll { path, literals }) => test_anchored(id, item, path, literals, root),
        Some(Check::Requires { .. }) => prove_requires(id, item),
        Some(Check::PathExists { .. }) | Some(Check::Contains { .. }) => {
            Proof::NotProvable("this check reads a file, so it can only be proven against a real working copy")
        }
        None => Proof::NotProvable("this rule carries no check"),
    }
}

/// Where a `Forbidden` check reaches, if anywhere - read off `item`'s own
/// bindings once and shared by BOTH sides of the teeth test
/// (`prove_forbidden`/`prove_forbidden_clean`), so the two sides can never
/// silently disagree about which binding they are trying. Command wins over
/// Always when an item somehow carries both.
pub(crate) enum ForbiddenReach<'a> {
    Command(&'a str),
    Always,
    /// The shape that looks strongest and can never fire: no command target,
    /// no always binding.
    Neither,
}

pub(crate) fn forbidden_reach(item: &Item) -> ForbiddenReach<'_> {
    for binding in &item.bindings {
        if let Binding::Target { kind: TargetKind::Command, value } = binding {
            return ForbiddenReach::Command(value.as_str());
        }
    }
    if item.bindings.iter().any(|b| matches!(b, Binding::Always)) {
        return ForbiddenReach::Always;
    }
    ForbiddenReach::Neither
}

/// `item` under `id`, the form every trial here runs through the pipeline.
pub(crate) fn named(id: &str, item: &Item) -> Item {
    let mut item = item.clone();
    item.id = id.to_string();
    item
}

/// Try a `Forbidden` check's real guard against ONE payload built for
/// `reach` - `appended` is the text to carry alongside the anchor: `Some`
/// literal for the FORBIDDEN form (`prove_forbidden`), `None` for the CLEAN
/// form (`prove_forbidden_clean`), which is the anchor with nothing added at
/// all. Every attempt goes through the hook's own pipeline
/// (`teeth::pipeline_refuses`), never a guard arm called directly.
pub(crate) fn try_forbidden(id: &str, item: &Item, reach: &ForbiddenReach<'_>, appended: Option<&str>) -> Proof {
    let item = named(id, item);
    match reach {
        ForbiddenReach::Command(value) => {
            let attempt = match appended {
                Some(literal) => format!("{value} {literal}"),
                None => (*value).to_string(),
            };
            if teeth::pipeline_refuses(&item, "Bash", &json!({ "command": attempt }), &neutral_root()) {
                Proof::Fires(attempt)
            } else {
                Proof::Silent(attempt)
            }
        }
        ForbiddenReach::Always => {
            // No anchor exists for an Always binding at all (see this file's
            // own top-of-file doc comment) - the clean form is simply empty
            // content, never a literal, and never derived from one.
            let attempt = appended.unwrap_or("").to_string();
            let tried = format!("writing {attempt:?} into a file");
            let file = neutral_root().join("thor-trial.txt");
            let input = json!({ "file_path": file.to_string_lossy(), "content": attempt });
            if teeth::pipeline_refuses(&item, "Write", &input, &neutral_root()) {
                Proof::Fires(tried)
            } else {
                Proof::Silent(tried)
            }
        }
        ForbiddenReach::Neither => Proof::NotProvable(
            "a forbidden check reaches only through an always binding or a command target, and this rule has neither",
        ),
    }
}

/// The `Forbidden` half of `prove`, the FORBIDDEN side of the two-sided teeth
/// test: the anchor carrying its own first literal.
pub(crate) fn prove_forbidden(id: &str, item: &Item, literals: &[String]) -> Proof {
    let Some(literal) = literals.first() else {
        return Proof::NotProvable("the forbidden set is empty");
    };
    try_forbidden(id, item, &forbidden_reach(item), Some(literal.as_str()))
}

/// The CLEAN side: the identical anchor `prove_forbidden` just tried, with
/// none of the check's own literals appended - never called when the anchor
/// itself already contains one (see `teeth_box`'s own collapse check, tried
/// first and always, before either side of this module ever runs).
pub(crate) fn prove_forbidden_clean(id: &str, item: &Item) -> Proof {
    try_forbidden(id, item, &forbidden_reach(item), None)
}

/// The item's own first `Command` binding value - the trigger a `Requires`
/// check is tried against, on EITHER side.
pub(crate) fn requires_anchor(item: &Item) -> Option<&str> {
    item.bindings.iter().find_map(|b| match b {
        Binding::Target { kind: TargetKind::Command, value } => Some(value.as_str()),
        _ => None,
    })
}

/// Whether the pipeline refuses the shell call `command` for `item`.
pub(crate) fn requires_refuses(id: &str, item: &Item, command: &str) -> bool {
    teeth::pipeline_refuses(&named(id, item), "Bash", &json!({ "command": command }), &neutral_root())
}

/// The `Requires` half of `prove`, the FORBIDDEN side of the two-sided teeth
/// test: the trigger call (`teeth::requires_attempt`) with none of `required`
/// in it - the shape the check exists to catch.
pub(crate) fn prove_requires(id: &str, item: &Item) -> Proof {
    let Some(anchor) = requires_anchor(item) else {
        // Should be unreachable on a live item (ground 23/1 already force
        // this shape at write time), but this module never dresses up a
        // guess as a proof - see `Proof::NotProvable`'s own doc comment.
        return Proof::NotProvable("a requires check has no command binding to try it against");
    };
    let attempt = teeth::requires_attempt(item, anchor);
    if requires_refuses(id, item, &attempt) {
        return Proof::Fires(attempt);
    }
    Proof::Silent(attempt)
}

/// The CLEAN side of a `Requires` check - INVERTED from every other clean
/// form in this file, and deliberately so: `Requires` is the one kind where
/// carrying a literal is the LEGITIMATE case, so the clean, should-not-refuse
/// form is the identical trigger call carrying the first `required` entry.
/// `Fires` here means the guard refused a call that satisfied its own stated
/// requirement - over-blocking, never a proof.
///
/// An INNER trigger is tried clean both ways: the call carrying the trigger
/// and the answer, and the bare binding with neither - the ordinary call on
/// that binding the literal exists to leave alone. Refusing either one is
/// over-blocking.
pub(crate) fn prove_requires_clean(id: &str, item: &Item, required: &[String]) -> Proof {
    let Some(anchor) = requires_anchor(item) else {
        return Proof::NotProvable("a requires check has no command binding to try it against");
    };
    let Some(satisfies) = required.first() else {
        return Proof::NotProvable("the required set is empty");
    };
    let attempt = teeth::requires_attempt(item, anchor);
    if requires_refuses(id, item, &format!("{attempt} {satisfies}")) {
        return Proof::Fires(format!("{attempt}, carrying {satisfies:?}"));
    }
    if attempt != anchor && requires_refuses(id, item, anchor) {
        return Proof::Fires(format!("{anchor}, without the trigger"));
    }
    Proof::Silent(format!("{attempt}, carrying {satisfies:?}"))
}

/// Currency plus reach, shared by BOTH sides of an `Absent`/`AbsentAll`
/// two-sided test (`test_anchored`/`test_anchored_clean`) - `path` doubles as
/// both the check's own anchor AND the file the synthesised write targets.
///
/// CURRENCY FIRST, always, via the same synthetic `PathExists` proof the
/// guard's own currency check runs: a path that does not resolve right now is
/// `Proof::AnchorMissing`, reported before reach is ever asked about.
///
/// REACH, once currency holds: a Write of `content` into `path`, through the
/// hook's own pipeline (`teeth::pipeline_refuses`), with the rule's project
/// and `root` - the same selection and the same arms a real write meets.
/// `Proof::Silent` is a "wrong anchor": the path is there, but nothing about
/// this item's own binding reaches a write to it.
pub(crate) fn try_anchored(id: &str, item: &Item, path: &str, content: &str, root: Option<&Path>) -> Proof {
    let Some(root) = root else {
        return Proof::NotProvable("no checkout root was resolved, so an anchored check can never be tried");
    };
    let existence = Check::PathExists { path: path.to_string() };
    if model::check::run(&existence, root) != model::check::Outcome::Holds {
        return Proof::AnchorMissing(path.to_string());
    }
    let input = json!({ "file_path": path, "content": content });
    if teeth::pipeline_refuses(&named(id, item), "Write", &input, root) {
        return Proof::Fires(format!("writing {content:?} into {path}"));
    }
    Proof::Silent(format!("writing {content:?} into {path}"))
}

/// The `Absent`/`AbsentAll` half of `prove`, the FORBIDDEN side: `literals`'
/// own first entry, written into `path` itself.
pub(crate) fn test_anchored(id: &str, item: &Item, path: &str, literals: &[String], root: Option<&Path>) -> Proof {
    let Some(literal) = literals.first() else {
        return Proof::NotProvable("the literal set is empty");
    };
    try_anchored(id, item, path, literal, root)
}

/// The CLEAN side: the SAME anchor `test_anchored` just tried, with the
/// path's own text written as the file's content instead of any of the
/// check's literals. Never called when the path text already contains one of
/// the check's own literals - `teeth_box` checks that FIRST, via
/// `collapsed_literal`.
pub(crate) fn test_anchored_clean(id: &str, item: &Item, path: &str, root: Option<&Path>) -> Proof {
    try_anchored(id, item, path, path, root)
}

/// `prove`'s own mirror for the CLEAN side: the identical dispatch over check
/// kinds, calling each kind's `_clean` sibling instead. `teeth_box` is the
/// caller, once `prove` has already shown the forbidden side fires (the
/// retired `probe-teeth` subcommand was the other; `serve retest` runs THOR's
/// trial instead).
pub fn prove_clean(id: &str, item: &Item, root: Option<&Path>) -> Proof {
    match &item.check {
        Some(Check::Forbidden { .. }) => prove_forbidden_clean(id, item),
        Some(Check::Absent { path, .. }) => test_anchored_clean(id, item, path, root),
        Some(Check::AbsentAll { path, .. }) => test_anchored_clean(id, item, path, root),
        Some(Check::Requires { required, .. }) => prove_requires_clean(id, item, required),
        Some(Check::PathExists { .. }) | Some(Check::Contains { .. }) => {
            Proof::NotProvable("this check reads a file, so it can only be proven against a real working copy")
        }
        None => Proof::NotProvable("this rule carries no check"),
    }
}

// ------------------------------------------------------- the collapsed case

/// The `(anchor, literals)` pair a fact's own check would need a literal-free
/// form of for the clean side to even be buildable - `None` for a shape that
/// either has no textual anchor at all (an `Always`-bound `Forbidden` check;
/// `Requires`, whose trigger is never scanned for `required` - see this
/// file's own top-of-file doc comment, "WHAT STAYS ONE-SIDED") or that never
/// reaches anything in the first place (`ForbiddenReach::Neither`, already
/// `KeepRefusing`'s own job).
///
/// THE ANCHOR NAMED IS EXACTLY THE ONE THE TWO-SIDED TEST WOULD BUILD A CLEAN
/// PAYLOAD FROM, never a hypothetically better one: a `Forbidden` check's
/// anchor is its first `Command` binding's own value (`forbidden_reach`, the
/// SAME lookup `prove_forbidden`/`prove_forbidden_clean` use); an `Absent`/
/// `AbsentAll` check's anchor is its own `path` (`test_anchored_clean`'s own
/// content). Checked against EVERY literal the check carries, not only the
/// first (the one the forbidden side actually tries): the real guard
/// (`absent_guard::first_present_literal`) matches on the WHOLE set, so a
/// clean form built from an anchor containing even a LATER literal would
/// still be wrongly refused by that other literal alone - indistinguishable
/// from `RefusesLegitimateUse` by any probe, which is exactly why this is
/// checked BEFORE any probe runs at all, never discovered by one.
pub(crate) fn anchor_and_literals_for_collapse(item: &Item) -> Option<(&str, &[String])> {
    match &item.check {
        Some(Check::Forbidden { literals }) => match forbidden_reach(item) {
            ForbiddenReach::Command(value) => Some((value, literals.as_slice())),
            ForbiddenReach::Always | ForbiddenReach::Neither => None,
        },
        Some(Check::Absent { path, literal }) => Some((path.as_str(), std::slice::from_ref(literal))),
        Some(Check::AbsentAll { path, literals }) => Some((path.as_str(), literals.as_slice())),
        _ => None,
    }
}

/// The first of `literals` that already sits inside `anchor`, if any - empty
/// literals never count (an empty string is trivially "contained" in
/// everything, which would collapse every anchor for nothing; a live item can
/// not actually carry one - `gate::check_check` already refuses an empty or
/// empty-containing literal set at write time - but this module never trusts
/// a caller it cannot see, exactly as `Proof::NotProvable`'s own doc comment
/// says of every other defensive check in this file).
pub(crate) fn collapsed_literal<'a>(anchor: &str, literals: &'a [String]) -> Option<&'a str> {
    literals.iter().find(|lit| !lit.is_empty() && anchor.contains(lit.as_str())).map(String::as_str)
}

// -------------------------------------------------------------- the write-time box
