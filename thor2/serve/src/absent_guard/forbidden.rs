use super::*;

// ------------------------------------------------- the self-contained form

/// The literals a `Check::Forbidden` carries, or `None` for every other
/// form. Deliberately NOT folded into `absent_literals`: that one returns a
/// path because its callers must first prove the anchor is still there, and
/// this one has no path to return because there is nothing to prove. A rule
/// forbidding a character names nothing outside itself, so no file can move
/// out from under it and no value can change behind its back.
pub(crate) fn forbidden_literals(check: &Check) -> Option<&[String]> {
    match check {
        Check::Forbidden { literals } => Some(literals.as_slice()),
        Check::PathExists { .. }
        | Check::Contains { .. }
        | Check::Absent { .. }
        | Check::AbsentAll { .. }
        | Check::Requires { .. } => None,
    }
}

/// The variables that name a user's profile folder.
pub(crate) const PROFILE_VARIABLES: &[&str] = &["USERPROFILE", "HOME"];

/// Spellings that point a profile variable at the profile it already is.
pub(crate) const PROFILE_REFERENCES: &[&str] = &["$userprofile", "${userprofile}", "$home", "${home}", "%userprofile%", "$env:userprofile", "$env:home", "~"];

/// A path in one comparable spelling: forward slashes, lowercase, no quotes or
/// trailing slash, and the MSYS drive form `/c/Users/me` as `c:/users/me`.
pub(crate) fn comparable_path(path: &str) -> String {
    let path = path.trim().trim_matches(['"', '\'']).replace('\\', "/").to_lowercase();
    let path = path.trim_end_matches('/').to_string();
    let mut chars = path.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some('/'), Some(drive), Some('/')) if drive.is_ascii_alphabetic() => format!("{drive}:{}", &path[2..]),
        _ => path,
    }
}

/// Whether the call sets the profile variable `name` to the REAL profile of the
/// process that judges it (its own `USERPROFILE` or `HOME`), or to a reference
/// that resolves there. `export USERPROFILE=<real profile>` is not a sandbox, so
/// it must not answer the rule that asks for one. The value the call itself
/// carries on the segment wins over an earlier export; no value that can be
/// read (it sits inside a quoted script, say) is never a finding.
pub(crate) fn sets_the_real_profile(name: &str, segment: &crate::shell::Segment, env: &std::collections::HashMap<String, String>) -> bool {
    if !PROFILE_VARIABLES.contains(&name) {
        return false;
    }
    let inline = segment.words.iter().find_map(|w| w.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')));
    let Some(value) = inline.or_else(|| env.get(name).map(String::as_str)) else { return false };
    let value = value.trim().trim_matches(['"', '\'']);
    if PROFILE_REFERENCES.contains(&value.to_lowercase().as_str()) {
        return true;
    }
    let theirs = comparable_path(value);
    !theirs.is_empty()
        && PROFILE_VARIABLES.iter().filter_map(|real| std::env::var(real).ok()).any(|real| comparable_path(&real) == theirs)
}

/// The text of every shell comment in `content` (a `#` that starts a word,
/// outside quotes, to the end of its line). The segments drop a comment, but a
/// marker written there ("# go-owner") is part of the call's own line and keeps
/// answering a requirement, as it always did.
pub(crate) fn shell_comments(content: &str) -> String {
    let mut out = String::new();
    for line in content.lines() {
        let mut quote: Option<char> = None;
        let mut previous = ' ';
        for (at, c) in line.char_indices() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (None, '\'' | '"') => quote = Some(c),
                (None, '#') if previous.is_whitespace() => {
                    out.push_str(&line[at..]);
                    out.push('\n');
                    break;
                }
                _ => {}
            }
            previous = c;
        }
    }
    out
}

/// Every rule one call trips, in ONE refusal. Field case an
/// Agent call was refused three times in 35 seconds, one failing rule per
/// refusal, each fix revealing the next. A single reason is returned as it
/// always was; several come with a line saying there are several, so one
/// rewrite answers them all.
pub(crate) fn all_reasons(reasons: Vec<String>) -> Option<String> {
    match reasons.len() {
        0 => None,
        1 => reasons.into_iter().next(),
        n => Some(format!(
            "[THOR] this call trips {n} rules at once - answer ALL of them in one go, then run it again.\n\n{}",
            reasons.join("\n\n")
        )),
    }
}

/// Whether segment `i` of a call is `item`'s business: `scope` names the
/// project each segment runs in, and an item scoped to another project is
/// not (`project::applies_to`). No `scope`: every item applies everywhere.
pub(crate) fn in_scope(item: &Item, scope: Option<&[Option<String>]>, i: usize) -> bool {
    match scope {
        None => true,
        Some(projects) => crate::project::applies_to(item.project.as_deref(), projects.get(i).and_then(|p| p.as_deref())),
    }
}

/// The block reason for the first live item among `items` carrying a
/// self-contained `Forbidden` check one of whose literals appears in the
/// proposed `content` - `None` when none does.
///
/// Takes no `root` and runs no currency proof, and that is the point rather
/// than an omission: there is nothing to resolve. Every other arm here must
/// first show its anchor still exists, because a rule naming a file or a
/// value can rot. This form names neither, so making it point at something
/// would be a formality - and a formality that quietly narrows a universal
/// rule down to whichever single directory was picked to satisfy it.
///
/// `items` is expected to be the ALWAYS-bound pool
/// (`live::always_candidates`). That is what gives this form its reach: the
/// check carries no anchor, so the BINDING carries the scope, and `Always`
/// means every write to every file. A `Forbidden` check on an item bound to
/// a path or a directory is not reached here and blocks nothing - deciding
/// containment is what the two anchored arms are for, and repeating it here
/// would put one decision in two places.
pub fn find_forbidden_violation(items: &[LiveItem], content: &str) -> Option<String> {
    for candidate in items {
        if !candidate.item.kind.can_fire() {
            continue;
        }
        // The Always requirement lives HERE, not in the caller's choice of
        // pool, and that is the whole point of this line. A `Forbidden` check
        // carries no path, so its reach is its BINDING: Always means every
        // write to every file, and anything narrower means the rule was
        // written about a place this arm cannot honour.
        //
        // It does not rest on the caller passing `live::always_candidates`.
        // That function falls back to `live_items` - the entire store - on
        // three separate paths (a stale binding projection, or either
        // projected read failing), so in that state a target-bound
        // `Forbidden` check would refuse EVERY write, while `doctor` filed it
        // under "blocks nothing at all". A guarantee that holds only while an
        // unrelated projection is warm is not a guarantee; found by a review
        // reading this function instead of the comment that described it.
        if !candidate.item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)) {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some(literals) = forbidden_literals(check) else { continue };
        if let Some(literal) = first_present_literal(literals, content) {
            return Some(block_message(&candidate.id, &candidate.item.text, content, literal));
        }
    }
    None
}
