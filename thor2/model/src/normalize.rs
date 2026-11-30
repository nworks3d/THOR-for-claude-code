//! Path comparison, case handling and target-value normalisation - exactly
//! ONE function, used everywhere a target value must be compared against
//! something else (the item's own text, a bare-role-name check).
//!
//! On 2026-07-30 two places in 1.0 built the same key differently and two
//! checks disagreed about what "the same target" meant. `model/tests/
//! single_normalization.rs` greps the whole workspace for a second
//! definition of this function and fails if one appears.

use std::path::Path;

/// Normalise a target value for comparison: trim surrounding whitespace,
/// unify path separators to `/`, and lowercase. Idempotent - normalising an
/// already-normalised value returns it unchanged.
pub fn normalize_target(value: &str) -> String {
    let mut flat = value.trim().replace('\\', "/").to_lowercase();
    // "./main.py" and "main.py" are the same file, however a call spells it.
    while let Some(rest) = flat.strip_prefix("./") {
        flat = rest.to_string();
    }
    // The same inside a path: "work/./main.py" is "work/main.py".
    while flat.contains("/./") {
        flat = flat.replace("/./", "/");
    }
    flat
}

/// Words that NAME the absence of a project rather than naming a project. An
/// item carrying one of these belongs to the global tier, which this model
/// spells `None` - never a project that happens to be called "global".
const NOT_A_PROJECT: &[&str] = &["global", "none", "null", "-"];

/// Normalise an item's project: the global tier is `None`, and every spelling
/// that MEANS the global tier collapses onto it. Trims, and treats an empty
/// or whitespace-only value as absent.
///
/// THE DEFECT THIS CLOSES, caught before it shipped (2026-08-03). Target
/// identity had a normalisation from the start; project identity had none, so
/// whatever a source happened to write became the value. 1.0 spells the
/// global tier as the literal word `global` in its footer, and the migration
/// carried that word through as though it were a project name: 74 of the
/// owner's global rules ended up owned by a project called "global", and two
/// more by "null".
///
/// While no surface scoped by project this stayed invisible - those rules
/// fired everywhere, which happened to be right. The moment the moment
/// surface started scoping (`serve::project::applies_to`) they would have
/// fired NOWHERE, and they are the cross-project rules: the ones that matter
/// most and that belong to no single project by definition. A silent, total
/// loss of the global tier, produced by adding a correct filter on top of an
/// unnormalised value.
///
/// R6, not a patch: identity is data, normalised in exactly one place. The
/// write gate calls this, so the value cannot enter the store again.
pub fn normalize_project(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || NOT_A_PROJECT.contains(&trimmed.to_lowercase().as_str()) {
        return None;
    }
    Some(trimmed.to_string())
}

/// The last segment of an already-normalised target value: the part a sentence
/// realistically names. People write "swap-binary.ps1", never
/// "c:/users/x/thor-sync/swap-binary.ps1". Comparison lives in this module so
/// there is still exactly one place that decides what "the same target" means.
pub fn last_segment(normalized_value: &str) -> &str {
    normalized_value
        .rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(normalized_value)
}

// ---- the files and hosts a command NAMES (moved here from `serve::input` so
// the model's place counting and `serve why` read one implementation)

/// One whitespace-separated argument, stripped of the shell punctuation that
/// wraps or follows it, and of a leading `--flag=`.
///
/// Deliberately not a shell parser. It never resolves a variable, a glob or a
/// pipeline; it only recovers the literal words a person typed, which is all
/// an anchor match needs.
pub fn shell_tokens(command: &str) -> Vec<String> {
    command
        .split_whitespace()
        .map(|raw| {
            let t = raw.trim_matches(|c| matches!(c, '"' | '\'' | '(' | ')' | ';' | ',' | '`' | '|' | '<' | '>'));
            match t.split_once('=') {
                // `--db=path` and `FOO=path` both hand over the right half.
                Some((_, rhs)) if !rhs.is_empty() && t.starts_with(|c: char| c == '-' || c.is_ascii_uppercase()) => rhs,
                _ => t,
            }
            .trim_end_matches(['.', ':', ';'])
            .to_string()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// The last dot-suffix of a token, when it looks like a file extension:
/// 1 to 8 characters, letters and digits only.
pub fn extension_of(token: &str) -> Option<&str> {
    let (_, ext) = token.rsplit_once('.')?;
    let ok = !ext.is_empty()
        && ext.len() <= 8
        && ext.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then_some(ext)
}

/// Every file the command NAMES, as an anchor value.
///
/// THE DEFECT THIS CLOSES, measured on 2026-08-07 in two places. A fact
/// anchored at a file fired when that file was opened with a file tool, and
/// stayed silent when a shell command read the very same file. Reproduced
/// here: three facts fired for `thor2/model/src/gate.rs` as a file and zero
/// for `grep -n Refusal thor2/model/src/gate.rs`. Shell is how deploy and
/// infrastructure work happens, so that is exactly where those facts were
/// needed and exactly where they said nothing. A warning about a grep trap in
/// a log file stayed quiet during that grep, and the mistake it named was
/// made.
///
/// Not a widened trigger: the anchor is unchanged, and it still matches only
/// the file it always named. What changes is that the file is now recognised
/// through a second, equally real route.
pub fn paths_in_command(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in shell_tokens(command) {
        if token.contains("://") || token.starts_with('-') || token.contains('*') || token.contains('?') {
            continue;
        }
        let normalised = token.replace('\\', "/");
        let has_separator = normalised.contains('/');
        if !has_separator && extension_of(&normalised).is_none() {
            continue;
        }
        if !out.contains(&normalised) {
            out.push(normalised);
        }
    }
    out
}

/// Every host the command NAMES, as an anchor value: the authority half of a
/// URL, or a bare dotted name.
///
/// A filename is the hard case, because `gate.rs` has exactly the shape of a
/// hostname. A bare token is therefore only read as a host when its last
/// label is NOT a known source extension (`crate::gate::FILE_EXTENSIONS`, the
/// same list the write gate uses to tell `guard.rs:610` from `host:8080`).
/// That trades a miss for a false fire on purpose: a real TLD that is also a
/// source extension (`.md`, `.cc`) is skipped, which costs a hint, while the
/// opposite error would put a fact about a server in front of somebody
/// editing a file.
pub fn hosts_in_command(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |host: String| {
        if !host.is_empty() && host.contains('.') && !out.contains(&host) {
            out.push(host);
        }
    };
    for token in shell_tokens(command) {
        // A host with its PORT (`http://127.0.0.1:27182/x`, `nc 127.0.0.1:27182`)
        // is offered twice: as the bare host, which a binding without a port
        // matches as it always did, and as `host:port`, which only a binding
        // that names exactly that port can equal. Another port never matches.
        match token.split_once("://") {
            // Strip scheme, then userinfo, then path, then port.
            Some((_, rest)) => {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
                let authority = authority.rsplit('@').next().unwrap_or(authority);
                let host = authority.split(':').next().unwrap_or(authority).to_string();
                if let Some(port) = authority.split_once(':').map(|(_, p)| p).filter(|p| is_port(p)) {
                    add(host.clone());
                    add(format!("{host}:{port}"));
                } else {
                    add(host);
                }
            }
            None => {
                if token.contains('/') || token.starts_with('-') {
                    continue;
                }
                // `ssh admin@host` names a host as plainly as a URL does.
                let token = token.rsplit('@').next().unwrap_or(&token).to_string();
                // A bare `host:port` token. A bare address with no port is not
                // read as a host (it never was).
                if let Some((host, port)) = token.rsplit_once(':').filter(|(_, p)| is_port(p)) {
                    if looks_like_host(host) {
                        add(host.to_string());
                        add(format!("{host}:{port}"));
                    }
                    continue;
                }
                match extension_of(&token) {
                    // A dotted name whose tail is a source extension is a
                    // file, not a host.
                    Some(ext) if crate::gate::FILE_EXTENSIONS.contains(&ext.to_lowercase().as_str()) => continue,
                    Some(ext) if ext.chars().all(|c| c.is_ascii_alphabetic()) && ext.len() >= 2 => {
                        add(token.split(':').next().unwrap_or(&token).to_string());
                    }
                    _ => continue,
                }
            }
        }
    }
    out
}

fn is_port(text: &str) -> bool {
    (1..=5).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit())
}

/// A dotted IPv4 address, or a dotted name whose tail is letters and not a
/// source extension - the shapes `hosts_in_command` accepts as a host.
fn looks_like_host(host: &str) -> bool {
    let ipv4 = host.split('.').count() == 4 && host.split('.').all(|part| (1..=3).contains(&part.len()) && part.chars().all(|c| c.is_ascii_digit()));
    ipv4 || match extension_of(host) {
        Some(ext) => {
            ext.chars().all(|c| c.is_ascii_alphabetic())
                && ext.len() >= 2
                && !crate::gate::FILE_EXTENSIONS.contains(&ext.to_lowercase().as_str())
        }
        None => false,
    }
}

#[cfg(test)]
mod dir_anchor_tests {
    use super::*;
    use crate::item::TargetKind;

    /// THE DEFECT THIS CLOSES, from a real session 2026-08-19: a rule anchored
    /// at `/tmp` stayed silent while a file was written to `/tmp/data.json`,
    /// and spoke only for the bare word `/tmp`. A directory anchor that
    /// reaches nothing inside it is a rule nobody can ever receive.
    #[test]
    fn a_directory_anchor_reaches_a_file_inside_it() {
        assert!(target_matches(TargetKind::Dir, "/tmp", TargetKind::Path, "/tmp/data.json"));
        assert!(target_matches(TargetKind::Dir, "src/api", TargetKind::Path, "src/api/orders.js"));
        assert!(target_matches(TargetKind::Dir, "/tmp", TargetKind::Dir, "/tmp"));
    }

    /// The separator is the whole safety of it: a rule about /tmp may not
    /// claim /tmpfiles, exactly as the suffix rule refuses my-orders.js for
    /// orders.js.
    #[test]
    fn a_directory_anchor_stops_at_the_segment_boundary() {
        assert!(!target_matches(TargetKind::Dir, "/tmp", TargetKind::Path, "/tmpfiles/data.json"));
        assert!(!target_matches(TargetKind::Dir, "src/api", TargetKind::Path, "src/apiary/bees.js"));
    }

    /// A file anchor stays a file anchor: it never swallows a whole tree.
    #[test]
    fn a_file_anchor_does_not_reach_its_neighbours() {
        assert!(!target_matches(TargetKind::Path, "src/api", TargetKind::Path, "src/api/orders.js"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_slash_in_front_or_inside_a_path_is_the_same_file() {
        assert_eq!(normalize_target("./main.py"), "main.py");
        assert_eq!(normalize_target(".\\.\\main.py"), "main.py");
        assert_eq!(normalize_target("C:\\work\\.\\main.py"), "c:/work/main.py");
        assert_eq!(normalize_target("../main.py"), "../main.py", "a parent folder is a different place");
        assert_eq!(normalize_target(&normalize_target("./a/./b")), "a/b", "idempotent");
    }

    #[test]
    fn unifies_separators_and_case() {
        assert_eq!(normalize_target(r"Src\Main.rs"), "src/main.rs");
        assert_eq!(normalize_target("src/Main.RS"), "src/main.rs");
    }

    /// THE DEFECT THIS PREVENTS, measured on the owner's real store: a fact
    /// describing an offline backup folder had fired 51 times against the
    /// local git checkout that happened to end in the same directory name.
    /// Comparing only the final segment collapsed every path to its filename.
    #[test]
    fn a_backup_folder_does_not_match_a_checkout_of_the_same_name() {
        use crate::item::TargetKind::Path;
        assert!(!target_matches(
            Path,
            r"\server\homes\owner\projects\Some-Repo",
            Path,
            "C:/Users/someone/dev/Some-Repo"
        ));
        // Two different files that merely share a filename: also no longer a
        // match, which is the same collapse one level down.
        assert!(!target_matches(Path, "a/orders.js", Path, "b/orders.js"));
        assert!(!target_matches(Path, "server/lib/orders.js", Path, "worker/lib/orders.js"));
    }

    /// THE LIMIT, pinned rather than hidden. A repo-relative anchor means
    /// "<root>/server/lib/orders.js", but this function never sees the root,
    /// so it cannot tell that apart from a nested copy at
    /// "<root>/worker/server/lib/orders.js" - the nested one genuinely ends
    /// with the anchor. Deciding it would mean threading the project root into
    /// every comparison, which is a real change and not a tidy-up.
    ///
    /// It is strictly better than what it replaced, which matched on the
    /// filename alone. If this ever starts returning false, someone taught the
    /// matcher about roots - update this test on purpose.
    #[test]
    fn a_nested_copy_of_the_same_relative_path_still_matches() {
        use crate::item::TargetKind::Path;
        assert!(target_matches(Path, "server/lib/orders.js", Path, "worker/server/lib/orders.js"));
    }

    /// What must keep working, and why the comparison cannot simply be
    /// equality: an item is anchored at a repo-relative path while the input
    /// carries the absolute one.
    #[test]
    fn a_relative_anchor_still_matches_the_absolute_path_it_names() {
        use crate::item::TargetKind::Path;
        assert!(target_matches(Path, "server/lib/orders.js", Path, "C:/Users/x/dev/repo/server/lib/orders.js"));
        assert!(target_matches(Path, r"server\lib\orders.js", Path, "C:/USERS/x/Server/Lib/Orders.js"));
        // Either direction, since which side is longer is not fixed.
        assert!(target_matches(Path, "C:/x/y/server/lib/orders.js", Path, "server/lib/orders.js"));
        // A single-segment anchor keeps its old reach; the write gate is what
        // refuses new items anchored on a bare role name.
        assert!(target_matches(Path, "orders.js", Path, "C:/x/server/lib/orders.js"));
    }

    /// The separator requirement, which is what stops "ends with this path"
    /// from quietly becoming "shares these last letters".
    #[test]
    fn a_shared_filename_ending_is_not_a_path_suffix() {
        use crate::item::TargetKind::Path;
        assert!(!target_matches(Path, "orders.js", Path, "C:/x/my-orders.js"));
        assert!(!target_matches(Path, "lib/orders.js", Path, "C:/x/sublib/orders.js"));
    }

    #[test]
    fn is_idempotent() {
        let once = normalize_target(r"  C:\Repo\Foo.rs  ");
        let twice = normalize_target(&once);
        assert_eq!(once, twice);
    }
}

/// Same target, decided in the ONE place normalisation lives
/// (`model::normalize`): equal once normalised, or one is a SUFFIX of the
/// other on a path-segment boundary.
///
/// WHY A SUFFIX AND NOT THE LAST SEGMENT ALONE. An item is normally anchored
/// at a repo-relative path while the input carries the absolute one, so the
/// comparison has to survive a prefix it has never seen. Comparing only the
/// final segment did that, and far more besides: it collapsed every path to
/// its filename, so `a/orders.js` matched `b/orders.js`, and an anchor on a
/// backup folder matched any checkout ending in the same directory name.
///
/// Measured on the owner's store, 2026-08-09: a fact describing an offline
/// backup folder had fired 51 times against the local git checkout of the same
/// name. The fact was true, the anchor looked reasonable, and the matcher put
/// it somewhere it had no business being. Nothing reported it - it took a
/// person reading one judgement request.
///
/// This is a NARROWING, which is the safe direction for a rule that decides
/// where a fact appears: everything it still matches, it matched before. A
/// single-segment anchor keeps matching any path ending in it; that looseness
/// is real, and the write gate already refuses new items anchored on a bare
/// role name.
pub fn target_matches(item_kind: crate::item::TargetKind, item_value: &str, in_kind: crate::item::TargetKind, in_value: &str) -> bool {
    use crate::item::TargetKind;
    // A DIRECTORY ANCHOR REACHES WHAT IS INSIDE IT, which is the only reading
    // of a directory that means anything.
    //
    // THE DEFECT THIS CLOSES, reported from a real session 2026-08-19: a rule
    // anchored at `/tmp` - do not write intermediate files there - stayed
    // silent while a file was written to `/tmp/data.json`, and spoke only for
    // the bare word `/tmp`. Every comparison here was equality or a SUFFIX,
    // so a directory matched its own name and nothing under it, and a file
    // touch offers a Path where the item declares a Dir. Both halves are
    // fixed here: the kinds may differ when the item's is a directory, and
    // the comparison is then a prefix on a segment boundary.
    if item_kind == TargetKind::Dir && matches!(in_kind, TargetKind::Path | TargetKind::Dir) {
        let dir = normalize_target(item_value);
        let touched = normalize_target(in_value);
        return dir == touched || starts_on_segment_boundary(&touched, &dir);
    }
    if item_kind != in_kind {
        return false;
    }
    let a = normalize_target(item_value);
    let b = normalize_target(in_value);
    a == b || ends_on_segment_boundary(&a, &b) || ends_on_segment_boundary(&b, &a)
}

/// Does `longer` begin with `shorter`, with a path separator immediately
/// after it? The separator is what stops a rule about `/tmp` from claiming
/// `/tmpfiles/notes.md`, the mirror of the suffix rule below.
fn starts_on_segment_boundary(longer: &str, shorter: &str) -> bool {
    if shorter.is_empty() || longer.len() <= shorter.len() {
        return false;
    }
    longer.starts_with(shorter) && longer.as_bytes()[shorter.len()] == b'/'
}

/// Does `longer` end with `shorter`, with a path separator immediately before
/// it? The separator requirement is what stops `.../my-orders.js` from reading
/// as though it ended with `orders.js`: a bare `ends_with` on the two strings
/// would silently turn "ends with this path" into "shares these last letters".
fn ends_on_segment_boundary(longer: &str, shorter: &str) -> bool {
    if shorter.is_empty() || longer.len() <= shorter.len() {
        return false;
    }
    longer.ends_with(shorter) && longer.as_bytes()[longer.len() - shorter.len() - 1] == b'/'
}

// ---- root- and scope-aware matching (moved here from serve::absent_guard, so the crowding count of
// the model and the route probe use the very rule delivery uses)

/// Whether `file_abs` names exactly `anchor_abs`, or names something inside
/// it - requirement 1's two cases ("the file being written, or is a
/// directory containing it") collapse into this one comparison. Compared as
/// `model::normalize::normalize_target` strings (unifies `\`/`/` and case -
/// the ONE place this workspace normalises a path for comparison), never as
/// raw `Path` components, so a Windows separator or case difference between
/// the two can never produce a false miss. The trailing `/` appended to the
/// anchor before the prefix check is what keeps "foo/ba" from wrongly
/// containing "foo/bar/x.txt" - a bare `starts_with` on the two strings
/// alone would match that, silently widening "contains" into "shares a text
/// prefix with".
pub fn path_is_or_contains(anchor_abs: &Path, file_abs: &Path) -> bool {
    let anchor = normalize_target(&anchor_abs.to_string_lossy());
    let file = normalize_target(&file_abs.to_string_lossy());
    file == anchor || file.starts_with(&format!("{anchor}/"))
}

// ------------------------------------------- root- and scope-aware matching

/// Root- and project-scope-aware replacement for
/// `target_matches`, for every site that decides whether
/// an item's `Path`/`Dir` anchor reaches a REAL touched file - this module's
/// own `first_violation` (`reached_by_path`) and `rank::select`'s own
/// `binding_matches`. `target_matches` itself is left
/// exactly as it was: it has no notion of a root, and its one caller that
/// compares one item's binding against ANOTHER item's binding at write time
/// (`model::store::pool_rivals`) has no touched file to have a root FOR - it
/// is comparing two anchors to each other, not an anchor to a place someone
/// is about to write.
///
/// THE DEFECT THIS CLOSES, measured in a real session (2026-09-08). A Rule
/// scoped to project "The-AI-memory-bible", bound to `Target{Path,
/// "README.md"}` with a forbidden-literal check, refused an `Edit` of a
/// cloned FOREIGN repository's own `README.md`, sitting under a scratch
/// directory entirely outside the project. `target_matches` compares by
/// equality OR by SUFFIX on a segment boundary with no notion of a root at
/// all, so a bare, repo-relative anchor like "README.md" matches every path
/// on the machine that happens to end in "/readme.md" - the anchor was only
/// ever meant to reach the one file inside the one project it was written
/// for.
///
/// THE THREE RULES:
/// 1. The touched file is INSIDE `root`: a RELATIVE anchor is resolved
///    against that SAME root (`root.join(item_value)`) and compared EXACTLY
///    from there - a `Path` anchor must now equal the file, a `Dir` anchor
///    must contain it on a segment boundary (`path_is_or_contains`, the same
///    comparison the location guard above already uses) - never a suffix any
///    more. Consequence, stated rather than left to be rediscovered:
///    "README.md" no longer also matches "docs/README.md" - that is a
///    DIFFERENT file, and a suffix match could never tell the two apart.
/// 2. The touched file is OUTSIDE `root`: a relative anchor is relative to a
///    root the file is not even in. An item SCOPED to a project
///    (`item_project: Some(_)`) can therefore never reach it there; a GLOBAL
///    item (`item_project: None`) keeps today's suffix reach unchanged -
///    there is no root to resolve it against, and a global rule about
///    "README.md" is meant everywhere, not only inside one checkout.
/// 3. `root` is `None` (never resolved for this session): behaviour is
///    entirely unchanged - every comparison falls straight through to
///    `target_matches`.
///
/// An ABSOLUTE (root-anchored) anchor compares as today in every case,
/// inside or outside `root` alike: it already names one exact location, so
/// there is nothing a project root could sharpen. Detected via
/// `Path::has_root` rather than `Path::is_absolute` alone, for the same
/// Windows footgun `model::check::resolve_within_root` already documents: a
/// root-anchored path with no drive prefix (`\temp`, or `/tmp` once
/// separators are unified) is not "absolute" by that method alone, yet it is
/// still an exact, unambiguous location, never one this function should
/// re-root against a project.
///
/// Only a `Path`/`Dir` anchor names a filesystem location a root can say
/// anything about: a `Symbol`/`Host`/`Route`/`Project` anchor (or either side
/// paired with one of those - a kind mismatch `target_matches` already
/// refuses) keeps the plain, root-blind `target_matches` comparison
/// completely unchanged. `Command` never reaches here at all - `rank::
/// binding_matches` already gives it its own comparison
/// (`shell::reaches_any` over the call's segments), which has nothing to do
/// with a filesystem root.
pub fn scoped_target_matches(
    item_project: Option<&str>,
    item_kind: crate::item::TargetKind,
    item_value: &str,
    in_kind: crate::item::TargetKind,
    in_value: &str,
    root: Option<&Path>,
) -> bool {
    if !matches!(item_kind, crate::item::TargetKind::Path | crate::item::TargetKind::Dir) || !matches!(in_kind, crate::item::TargetKind::Path | crate::item::TargetKind::Dir)
    {
        return target_matches(item_kind, item_value, in_kind, in_value);
    }
    let Some(root) = root else {
        return target_matches(item_kind, item_value, in_kind, in_value);
    };
    if Path::new(item_value).has_root() {
        return target_matches(item_kind, item_value, in_kind, in_value);
    }
    let touched_abs = root.join(in_value);
    if path_is_or_contains(root, &touched_abs) {
        let anchor_abs = root.join(item_value);
        match item_kind {
            crate::item::TargetKind::Path => {
                normalize_target(&anchor_abs.to_string_lossy()) == normalize_target(&touched_abs.to_string_lossy())
            }
            crate::item::TargetKind::Dir => path_is_or_contains(&anchor_abs, &touched_abs),
            _ => unreachable!("guarded to Path/Dir above"),
        }
    } else {
        match item_project {
            Some(_) => false,
            None => target_matches(item_kind, item_value, in_kind, in_value),
        }
    }
}

// ---- the working copy the anchors of a count are read against

thread_local! {
    static MATCH_ROOT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Puts the previous working copy back when dropped (`scoped_match_root`).
pub struct MatchRoot {
    previous: Option<std::path::PathBuf>,
}

impl Drop for MatchRoot {
    fn drop(&mut self) {
        MATCH_ROOT.with(|root| *root.borrow_mut() = self.previous.take());
    }
}

/// For as long as the returned guard lives, the places counted on this thread (`store::pool_rivals`)
/// read a relative `Path`/`Dir` anchor against `root`, the project's registered working copy, the
/// way delivery does (`scoped_target_matches`); `None` reads them root-blind, as before. The count
/// that decides a refusal, doctor's crowded places and the route probe then agree with what is
/// really served: "README.md" and "docs/README.md" are two places, not one.
pub fn scoped_match_root(root: Option<std::path::PathBuf>) -> MatchRoot {
    MatchRoot { previous: MATCH_ROOT.with(|slot| slot.replace(root)) }
}

/// The working copy set by `scoped_match_root` on this thread, if any.
pub fn match_root() -> Option<std::path::PathBuf> {
    MATCH_ROOT.with(|root| root.borrow().clone())
}

/// Whether the anchor `item_value` of an item scoped to `item_project` and the target `in_value`
/// are one place: the delivery rule (`scoped_target_matches`) for two anchors of the same kind
/// (both `Path` or both `Dir`) when a working copy is known, the plain `target_matches` for
/// everything else (a directory is never counted against a file inside it).
pub fn same_place(
    item_project: Option<&str>,
    item_kind: crate::item::TargetKind,
    item_value: &str,
    in_kind: crate::item::TargetKind,
    in_value: &str,
    root: Option<&Path>,
) -> bool {
    if item_kind == in_kind {
        scoped_target_matches(item_project, item_kind, item_value, in_kind, in_value, root)
    } else {
        target_matches(item_kind, item_value, in_kind, in_value)
    }
}
