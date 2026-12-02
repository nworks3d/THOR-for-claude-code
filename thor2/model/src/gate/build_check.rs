use super::*;

/// Turn the four flat `check_kind`/`check_path`/`check_literal`/
/// `check_literals` MCP/CLI arguments into `model::item::Check`. The one
/// shared home both `mcp`'s `revise`/`remember` tools and `model`'s own
/// `model` CLI binary call, rather than each keeping its own
/// independently-maintained copy of the same decision - `mcp` depends on
/// `model` and a `src/bin` binary cannot export code for another crate to
/// import either way, so this is the one legitimate shared home, right
/// beside `check_check` above (which validates an already-built `Check`'s
/// CONTENT; this validates whether the four flat arguments even describe one
/// coherent `Check` at all - a different job).
///
/// `(None, None, None, [])` means "no check at all". Deliberately does NOT
/// re-validate an empty path, a glob character, or an empty single literal -
/// those are `check_check`'s own job (grounds 13/14), already enforced once
/// the resulting item reaches `declare`/`revise`. This function only
/// resolves the ARGUMENT SHAPE: do these four flat values even describe one
/// coherent check? The "omit everything keeps the existing check" and
/// "check_kind '' clears it" conventions on a revise are a layer above this
/// function, decided by the caller (see `mcp::revise`), not by it.
///
/// `check_literal` (singular, one string) and `check_literals` (plural, a
/// repeatable list) are two SEPARATE parameters, never one field carrying an
/// internal delimiter: `path_exists`/`contains`/`absent` take the singular;
/// `absent_all` (the SET form of `absent` - see `Check::AbsentAll`'s own doc
/// comment) takes the plural. A delimited single string was rejected on
/// purpose: the literals this exists for are punctuation characters (an em
/// dash, curly quotes, an ellipsis, ...), so any delimiter chosen could
/// itself be one of the literals being listed, and an agent would then have
/// to get escaping right to name its own forbidden character - exactly the
/// syntax burden this shape avoids. A repeatable field needs no syntax at
/// all: each entry travels whole and verbatim, the same way `--moment` and
/// `--target` already repeat on the CLI side, and the same way a plain JSON
/// array already works as an MCP tool argument.
///
/// Refuses, by name, exactly the eight ways the four fields can disagree
/// with each other (plus a ninth, for completeness: an unrecognised
/// check_kind name):
/// - a `check_path`/`check_literal`/`check_literals` given with no
///   `check_kind`.
/// - `check_kind` given with no `check_path` - every kind EXCEPT
///   `forbidden`, which takes no path at all (see the next two grounds).
/// - both `check_literal` and `check_literals` given together - a check is
///   either a single literal or a set of them, never both at once.
/// - `path_exists` given together with a `check_literal` or `check_literals`.
/// - `contains`/`absent` given `check_literals` (the set form) instead of a
///   single `check_literal`.
/// - `contains`/`absent` given with no `check_literal`.
/// - `absent_all` given a single `check_literal` instead of `check_literals`,
///   or given an empty `check_literals` list. Caught HERE, at this
///   argument-shape layer, rather than left solely to `check_check`'s own
///   (content-level) empty-list refusal: a `Vec` has no way to distinguish
///   "never mentioned" from "mentioned, empty" the way `Option<String>`
///   distinguishes `None` from `Some("")`, so both shapes read as "no
///   literals were named" here and get the same argument-shape refusal a
///   missing singular `check_literal` gets above - never silently building
///   an `AbsentAll` with zero literals and letting it fail later for a
///   less specific reason. `check_check`'s own empty-list refusal (ground
///   15) still exists unconditionally underneath this, for any `Check::
///   AbsentAll` built another way (directly, bypassing this translator).
/// - `forbidden` given a `check_path` - unlike every other kind, `forbidden`
///   carries no path at all (see `Check::Forbidden`'s own doc comment), so a
///   supplied one is refused by name rather than silently accepted and
///   dropped, or silently accepted and misread as an anchor it will never
///   actually be.
/// - `forbidden` given a single `check_literal` instead of `check_literals`,
///   or given an empty `check_literals` list - the same shape `absent_all`
///   refuses just above, for the same reason: `forbidden` is a SET form
///   too, never a singular one.
pub fn build_check(
    kind: Option<&str>,
    path: Option<String>,
    literal: Option<String>,
    literals: Vec<String>,
) -> Result<Option<Check>, String> {
    build_check_exempt(kind, path, literal, literals, Vec::new())
}

/// [`build_check`] with a `requires` exemption (`check_exempt`): `field=value`
/// tokens naming what a TOOL call may hold to pass without an answer. Refused
/// with any other kind, and for a token that is not `field=value`.
pub fn build_check_exempt(
    kind: Option<&str>,
    path: Option<String>,
    literal: Option<String>,
    literals: Vec<String>,
    exempt: Vec<String>,
) -> Result<Option<Check>, String> {
    if !exempt.is_empty() && kind != Some("requires") {
        return Err(
            "check_exempt was given, but only check_kind 'requires' takes one: it names what a tool call may hold to pass without the rule's answer"
                .to_string(),
        );
    }
    if literal.is_some() && !literals.is_empty() {
        return Err(
            "both check_literal and check_literals were given - check_literal names a single \
             literal, check_literals names a set of them; use exactly one, never both"
                .to_string(),
        );
    }
    let Some(kind) = kind else {
        if path.is_some() || literal.is_some() || !literals.is_empty() {
            return Err(
                "check_path, check_literal or check_literals was given with no check_kind - name \
                 check_kind (one of path_exists, contains, absent, absent_all, forbidden), or drop \
                 the check fields entirely"
                    .to_string(),
            );
        }
        return Ok(None);
    };
    // `forbidden` is the one check_kind that takes no check_path at all - it
    // names a standing prohibition with nothing external to anchor (see
    // `Check::Forbidden`'s own doc comment), so it is handled here, before
    // the "check_path is required" rule just below that exists only for the
    // four path-carrying kinds.
    if kind == "requires" {
        if let Some(path) = path {
            return Err(format!(
                "check_kind 'requires' was given a check_path ('{path}'), but it carries no path: it \
                 reads what a call is about to write or run, not a file on disk - drop check_path"
            ));
        }
        if literal.is_some() {
            return Err(
                "check_kind 'requires' was given check_literal, but it takes check_literals with \
                 at least two entries: the trigger first, then every answer that satisfies it"
                    .to_string(),
            );
        }
        if literals.len() < 2 {
            return Err(format!(
                "check_kind 'requires' needs at least two literals and was given {} - the first is \
                 the trigger, which names one of this item's own Command bindings (the exact \
                 command/subcommand or tool this rule is about, never Always) or a specific literal \
                 that only the calls meant carry inside that command (see ground 24), and every one \
                 after it is an answer that satisfies it",
                literals.len()
            ));
        }
        let when = literals[0].trim().to_string();
        let required: Vec<String> =
            literals[1..].iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        if when.is_empty() || required.is_empty() {
            return Err("check_kind 'requires' was given an empty literal".to_string());
        }
        if required.contains(&when) {
            return Err(
                "check_kind 'requires' was given the trigger as one of its own answers, which can \
                 never refuse anything - a call that trips the trigger would satisfy it by doing so"
                    .to_string(),
            );
        }
        let mut tokens: Vec<String> = Vec::new();
        for token in &exempt {
            let Some((field, value)) = crate::shell::exempt_token(token) else {
                return Err(format!(
                    "check_exempt entry {token:?} is not 'field=value': name a top-level input field of the tool, an equals sign and the value that is allowed (for example \"to=me@example.test\"), or 'field=' alone for a field that must be absent or empty"
                ));
            };
            let token = format!("{field}={value}");
            if !tokens.contains(&token) {
                tokens.push(token);
            }
        }
        if !tokens.is_empty() && !tokens.iter().any(|t| !t.ends_with('=')) {
            return Err(
                "check_exempt names only empty values, so no call could ever be exempt: it needs at least one                  'field=value' with a value"
                    .to_string(),
            );
        }
        return Ok(Some(Check::Requires { when, required, exempt: tokens }));
    }
    if kind == "forbidden" {
        if let Some(path) = path {
            return Err(format!(
                "check_kind 'forbidden' was given a check_path ('{path}'), but forbidden carries \
                 no path at all - it is a standing prohibition with nothing to anchor; drop \
                 check_path, or use 'absent_all' instead if you meant to forbid these literals in \
                 one specific file"
            ));
        }
        if literal.is_some() {
            return Err(
                "check_kind 'forbidden' was given check_literal (a single literal), but \
                 'forbidden' takes check_literals (a set), even for a single one - use \
                 check_literals instead"
                    .to_string(),
            );
        }
        if literals.is_empty() {
            return Err(
                "check_kind 'forbidden' was given with no check_literals - name at least one \
                 exact string this rule forbids (repeat check_literals for each one), or drop \
                 check_kind entirely"
                    .to_string(),
            );
        }
        return Ok(Some(Check::Forbidden { literals }));
    }
    let Some(path) = path else {
        return Err(format!(
            "check_kind '{kind}' was given with no check_path - name the exact file this check \
             must look at, or drop check_kind entirely"
        ));
    };
    match kind {
        "path_exists" => {
            if literal.is_some() || !literals.is_empty() {
                return Err(format!(
                    "check_kind 'path_exists' was given together with check_literal or \
                     check_literals - path_exists only tests whether '{path}' exists, so a \
                     literal makes no sense here; drop check_literal/check_literals, or use \
                     'contains'/'absent'/'absent_all' to look for text inside the file instead"
                ));
            }
            Ok(Some(Check::PathExists { path }))
        }
        "contains" | "absent" => {
            if !literals.is_empty() {
                return Err(format!(
                    "check_kind '{kind}' was given check_literals (a set), but '{kind}' takes a \
                     single check_literal, not a set - use check_literal, or switch check_kind to \
                     'absent_all' if you meant to forbid a whole set of literals at once"
                ));
            }
            let Some(literal) = literal else {
                return Err(format!(
                    "check_kind '{kind}' was given with no check_literal - name the exact string \
                     this check must find (or must not find), or drop check_kind entirely"
                ));
            };
            if kind == "contains" {
                Ok(Some(Check::Contains { path, literal }))
            } else {
                Ok(Some(Check::Absent { path, literal }))
            }
        }
        "absent_all" => {
            if literal.is_some() {
                return Err(
                    "check_kind 'absent_all' was given check_literal (a single literal), but \
                     'absent_all' takes check_literals (a set) - use check_literals, or switch \
                     check_kind to 'absent' if you meant a single literal"
                        .to_string(),
                );
            }
            if literals.is_empty() {
                return Err(
                    "check_kind 'absent_all' was given with no check_literals - name at least one \
                     exact string this check must find none of (repeat check_literals for each \
                     one), or drop check_kind entirely"
                        .to_string(),
                );
            }
            Ok(Some(Check::AbsentAll { path, literals }))
        }
        other => Err(format!(
            "'{other}' is not a known check_kind; valid: path_exists, contains, absent, absent_all, forbidden"
        )),
    }
}
