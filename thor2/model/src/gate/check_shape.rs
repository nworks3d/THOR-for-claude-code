use super::*;

/// GROUND 13 (CONTINUED): `Contains`/`Absent`'s own single literal, checked
/// for emptiness WITHOUT trimming - unlike a path, a literal is content to
/// search for verbatim, and a literal of pure whitespace (a trailing-space
/// check, an exact indent) can be a deliberate, meaningful thing to look
/// for. Trimming it here would silently change what the check searches for,
/// which is exactly the kind of silent rot this whole mechanism exists to
/// catch, not commit.
pub(crate) fn check_single_literal(literal: &str) -> Result<(), Refusal> {
    if literal.is_empty() {
        return Err(Refusal::new(
            "a check has an empty literal",
            "give the exact string this check must find (or must not find), or drop the check entirely",
        ));
    }
    proves_something(literal)
}

/// GROUND 18 - a literal that cannot prove anything is refused.
///
/// A check is what earns a rule the right to block, which makes a WEAK check
/// worse than none at all: with no check you know you have nothing, while a
/// literal that appears in every file always holds, never reports, and looks
/// exactly like protection.
///
/// This refuses only what the literal's own SHAPE settles, without opening a
/// file - `declare` is pure and has no filesystem root to resolve against.
/// How often a literal really occurs is a measurement, and it belongs where
/// a file can actually be read (`serve/examples/check_census.rs` reports it).
///
/// THE ONE RULE: shorter than three characters AND entirely ASCII
/// alphanumeric. A fragment like "fn", "if" or "x" is in nearly every source
/// file, so a check built on one could never fail.
///
/// Deliberately NOT a plain length rule, and this is the whole reason the
/// condition is written the way it is. A SINGLE PUNCTUATION CHARACTER is one
/// of the most valuable literals this system has - an em dash, a curly
/// quote, an ellipsis - and a typography rule is exactly a set of
/// one-character literals. A naive "too short to be distinctive" test would
/// refuse the clearest real use there is. Pure whitespace is left alone for
/// the same kind of reason, spelled out in `check_single_literal`'s own doc
/// comment above: a trailing space or an exact indent is a deliberate thing
/// to search for.
///
/// Still allowed through, knowingly: a three-character keyword like "let" or
/// "pub", and any longer common word. Those are weak too, but the line has
/// to fall somewhere, and a missed weak check costs far less than a wrongly
/// refused good one.
pub(crate) fn proves_something(literal: &str) -> Result<(), Refusal> {
    if literal.chars().count() < 3 && literal.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Refusal::new(
            format!("a check's literal '{literal}' is too short and too ordinary to prove anything - a fragment like that is in nearly every file, so the check would always hold and never report"),
            "name something distinctive instead: a symbol, a constant, a whole phrase. A single punctuation character IS distinctive and is not refused here",
        ));
    }
    Ok(())
}

/// The literal-LIST rule shared by `AbsentAll` (GROUND 15) and `Forbidden`
/// (GROUND 17) - the two SET forms, each with its own ground because each
/// refuses a shape no single-literal form can: an empty list forbids
/// nothing, so the check could never fail, which makes it dead weight
/// dressed up as a rule - the same reasoning `declare`'s ground 1 applies to
/// a Rule with no binding at all. Checks the list itself is non-empty and
/// that every entry in it is non-empty; a list of one is not refused for
/// either form - the SET form used with exactly one literal is an ordinary,
/// if unusual, way to write what the single-literal form (where one exists)
/// already says, not a malformed request. `label` names the check form in
/// the refusal text (e.g. "an absent_all check", "a forbidden check"), so
/// the message still says which one fired.
pub(crate) fn check_literal_list(literals: &[String], label: &str) -> Result<(), Refusal> {
    if literals.is_empty() {
        return Err(Refusal::new(
            format!("{label} has an empty literal list"),
            "name at least one exact string this check must find none of, or drop the check entirely",
        ));
    }
    if let Some(empty_at) = literals.iter().position(|literal| literal.is_empty()) {
        return Err(Refusal::new(
            format!("{label}'s literal list has an empty entry at position {empty_at}"),
            "give every entry in the literal list an exact, non-empty string to find, or remove the empty one",
        ));
    }
    // GROUND 18 applies to every entry, not just to a single-literal check:
    // one useless member is enough to make a set-carrying rule hold forever.
    for literal in literals {
        proves_something(literal)?;
    }
    Ok(())
}

/// The content-validation half of the write-time rules for a `Check` (see
/// `declare`, which calls this only once an item's kind has already been
/// confirmed eligible to carry one at all - ground 12). Each of the five
/// forms gets exactly the rule its own shape needs: the four that carry a
/// path share `check_path` unconditionally - `Contains`/`Absent` add a
/// single-literal rule on top, `AbsentAll` a literal-LIST rule instead - and
/// `Forbidden` (GROUND 17), the one form with no path at all (see its own
/// doc comment on `Check`), skips `check_path` entirely and gets only the
/// literal-list rule, shared with `AbsentAll` via `check_literal_list`
/// above rather than a second copy of the same two refusals.
pub(crate) fn check_check(check: &Check) -> Result<(), Refusal> {
    match check {
        Check::PathExists { path } => check_path(path),
        Check::Contains { path, literal } | Check::Absent { path, literal } => {
            check_path(path)?;
            check_single_literal(literal)
        }
        Check::AbsentAll { path, literals } => {
            check_path(path)?;
            check_literal_list(literals, "an absent_all check")
        }
        Check::Forbidden { literals } => check_literal_list(literals, "a forbidden check"),
        Check::Requires { when, required, .. } => check_requires(when, required),
    }
}

/// GROUND 22 for a `Check::Requires` (see `declare`): the same structural
/// rules `gate::build_check` already enforces when the four flat MCP/CLI
/// arguments build one (see its own "conditional pair" tests) - re-proven
/// HERE, unconditionally, because `build_check` is a convenience for ONE
/// caller (the MCP/CLI translation layer), while `check_check` is what runs
/// for every `Item` that ever reaches `declare`/`revise`, however it was
/// built. Before this, an `Item` constructed directly - a test fixture, a
/// future caller that never goes through `build_check` - could carry a
/// `Requires` with an empty trigger, no requirements at all, or a
/// requirement identical to its own trigger, and the gate said nothing.
///
/// Deliberately NOT `check_literal_list`: that shared helper also applies
/// `proves_something` (ground 18's "too short and too ordinary" bar), which
/// is the right bar for a literal whose PRESENCE blocks a write - it is not
/// the right bar for one whose presence is what the CALLER must say to pass.
/// A short, plain word ("ok", "haiku") is a perfectly good answer to require;
/// refusing it here would be a false refusal ground 18 was never meant to
/// cause. So this checks only the three things that are actually broken
/// regardless of what the words look like: an empty `when` names no call to
/// watch; an empty `required` list, or an empty entry inside one, can never
/// be satisfied by omission - and an empty ENTRY is worse than merely unmet,
/// since it is trivially a substring of anything (`content.contains("")` is
/// always true), so the whole check would be satisfied by every call,
/// whatever it says; `required` naming its own trigger is refused for the
/// reason `build_check`'s own test names it - a call that trips the trigger
/// would satisfy such a requirement by tripping it, so the check could never
/// actually refuse anything.
pub(crate) fn check_requires(when: &str, required: &[String]) -> Result<(), Refusal> {
    if when.trim().is_empty() {
        return Err(Refusal::new(
            "a requires check has an empty or whitespace-only trigger",
            "name the command or tool this rule is about in when, or drop the check entirely",
        ));
    }
    if required.is_empty() {
        return Err(Refusal::new(
            "a requires check names nothing it requires",
            "name at least one thing the call must also say in required, or drop the check entirely",
        ));
    }
    if let Some(empty_at) = required.iter().position(|r| r.is_empty()) {
        return Err(Refusal::new(
            format!("a requires check's required list has an empty entry at position {empty_at}"),
            "give every entry in required a real, non-empty string, or remove the empty one",
        ));
    }
    if required.iter().any(|r| r == when) {
        return Err(Refusal::new(
            "a requires check names its own trigger as one of its required answers",
            "a call that trips the trigger would satisfy it by doing so, so this could never refuse \
             anything - name a different literal in required, or drop the check entirely",
        ));
    }
    Ok(())
}

/// Whether `when` and `binding` name the SAME command/tool trigger: split on
/// whitespace, compared case-insensitively, word for word - EXACT equality
/// of the whole sequence, never a prefix. Used only by GROUND 24 below, to
/// decide whether a `Requires` check's own stored trigger literally names
/// one of the item's own `Command` bindings. Deliberately not the same
/// question `serve::absent_guard::command_anchor_names` answers (whether an
/// anchor matches a real, argument-bearing invocation, which is a PREFIX
/// match) - see ground 24's own doc comment for why the two must not be
/// confused.
pub(crate) fn same_trigger_words(when: &str, binding: &str) -> bool {
    let when_words: Vec<String> = when.split_whitespace().map(str::to_lowercase).collect();
    if when_words.is_empty() {
        return false;
    }
    let binding_words: Vec<String> = binding.split_whitespace().map(str::to_lowercase).collect();
    when_words == binding_words
}

/// Whether a `requires` trigger names one of `bindings`' own Command targets
/// (`same_trigger_words`): then every call reaching a binding is the trigger.
/// When it names none, the trigger is a literal INSIDE the bound command, and
/// only a call that carries it is (see ground 24). The one definition both
/// the write gate and `serve::absent_guard::find_requires_violation_owned` read.
pub fn requires_trigger_names_a_binding(when: &str, bindings: &[Binding]) -> bool {
    bindings.iter().any(|b| matches!(b, Binding::Target { kind: TargetKind::Command, value } if same_trigger_words(when, value)))
}

/// Whether an inner `requires` trigger is specific enough to mean something
/// inside a command (a trailing `*` aside - a star trigger is judged by its
/// stem): at least four characters, and either two or more words
/// ("docker compose", "-p my-dev") or one word carrying a character a plain
/// word never has - a digit or punctuation, as a flag, a name or a path does
/// ("--force", "compose.dev.yml", "stack2"). One plain word ("dev", "push",
/// "production") is refused: inside a command it matches far more calls than
/// the ones meant, or none of them.
pub fn inner_trigger_is_specific(when: &str) -> bool {
    // A star trigger is judged by its stem (ground 24): "/thor*" is as
    // specific as "/thor".
    let trigger = when.trim();
    let trigger = trigger.strip_suffix('*').unwrap_or(trigger).trim();
    if trigger.chars().count() < 4 {
        return false;
    }
    let words = trigger.split_whitespace().count();
    let marked = trigger.chars().any(|c| !c.is_alphabetic() && !c.is_whitespace());
    words >= 2 || marked
}
