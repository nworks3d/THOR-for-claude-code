use super::*;

/// `dir` with a leading `~` (the home folder, as a shell reads it) replaced by the
/// home folder of the process that judges it; `dir` unchanged when it does not start
/// with one, or no home folder is known (`effective_dir` then leaves it unresolved).
pub(crate) fn home_expanded(dir: &str) -> String {
    let rest = match dir.strip_prefix('~') {
        Some("") => "",
        Some(rest) if rest.starts_with('/') || rest.starts_with('\\') => rest,
        _ => return dir.to_string(),
    };
    match model::claude_dirs::home_dir() {
        Some(home) => format!("{}{rest}", home.to_string_lossy().trim_end_matches(['/', '\\'])),
        None => dir.to_string(),
    }
}

/// Whether `dir` is a bare git repository itself: a `HEAD` file beside an `objects` and
/// a `refs` folder, with no `.git` above it to tell so.
pub(crate) fn is_bare_repository(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// The folder a segment's own directory text names, made absolute against
/// the session's working folder `cwd` and with its `.`/`..` taken by text -
/// `None` when the segment names no folder, or one no reader can resolve: a
/// `$` in it, a `~` or `-` (the home folder, the previous folder), or a
/// network path (`//host/share`, `\\host\share`), which a hook never walks.
/// On Windows a Git Bash drive path (`/c/work`) reads as `C:/work`.
pub(crate) fn effective_dir(dir: Option<&str>, cwd: Option<&Path>) -> Option<PathBuf> {
    let dir = dir?;
    let unresolvable = dir.contains('$')
        || dir.starts_with('~')
        || dir.starts_with("//")
        || dir.starts_with("\\\\")
        || dir.split(['/', '\\']).any(|part| part == "-");
    if unresolvable {
        return None;
    }
    let native = drive_form(dir);
    let path = Path::new(&native);
    let joined = if path.has_root() { path.to_path_buf() } else { cwd?.join(path) };
    Some(without_dots(&joined))
}

/// A Git Bash drive path (`/c/x`) in the form Windows reads (`C:/x`). Only on
/// Windows: elsewhere `/c/x` is a real path of its own.
pub(crate) fn drive_form(dir: &str) -> String {
    let b = dir.as_bytes();
    let drive = cfg!(windows) && b.len() >= 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 2 || b[2] == b'/');
    if drive {
        format!("{}:/{}", (b[1] as char).to_ascii_uppercase(), dir[2..].trim_start_matches('/'))
    } else {
        dir.to_string()
    }
}

/// `path` resolved on disk (links followed), without the `\\?\` prefix
/// Windows puts in front of a resolved path; `path` itself when it cannot be
/// resolved.
pub(crate) fn canonical(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(resolved) => {
            let text = resolved.to_string_lossy().to_string();
            match text.strip_prefix(r"\\?\") {
                Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
                _ => resolved,
            }
        }
        Err(_) => path.to_path_buf(),
    }
}

/// Only the items that apply to a session in `session_project` - its own
/// project's, and the global ones (`project::applies_to`). Used by the one
/// hard guard whose match reads only the TEXT of content with no path of its
/// own (the always-forbidden arm of `file_write`): nothing about that text
/// says which checkout it belongs to, so without this a rule from one project
/// refuses an ordinary write in another. The command and requires arms scope
/// each segment of a call on its own instead (`segment_projects`). A
/// path-anchored arm needs no such filter - its own anchor is resolved
/// against the session's root already (see
/// `absent_guard::scoped_target_matches`), and that root follows the
/// session's project too: after a drift into a folder of no project it is the
/// project's registered checkout (`project::guard_root`), so the project's
/// own files keep their path guards there.
pub(crate) fn in_session_project(items: Vec<LiveItem>, session_project: Option<&str>) -> Vec<LiveItem> {
    items.into_iter().filter(|li| project::applies_to(li.item.project.as_deref(), session_project)).collect()
}

/// The file a path in a call really names, in the form the file guards read.
///
/// WHY. Check paths resolve against `root`, the top of the checkout, so a
/// session in a subfolder still has its rules (a required line in the
/// checkout's NOTES.md is guarded from `<checkout>/sub` too). A relative path
/// in a call, though, is relative to where the session stands: `rm NOTES.md`
/// from `<checkout>/sub` names `sub/NOTES.md`, never the top-level file. So a
/// relative path is joined onto `cwd` first, and a `.` or `..` in it is taken
/// by its text (`rm ../NOTES.md` from `sub` names the top-level file; no
/// comparison further on ever resolves a `..`, so leaving one in would let
/// that file go unguarded).
///
/// THE FORM. The joined path goes on relative to `root` when it lies inside
/// it - the form every arm resolves with `root.join`, and the only form the
/// directory-anchored must-remain arm can try: it builds a check from the path
/// itself, and `model::check::run` refuses an absolute check path. Outside
/// `root` it goes on absolute. An absolute path, or one with no `cwd` or no
/// `root` to place it by, is returned exactly as it came, so a session
/// standing at the top of its checkout judges every plain relative path as it
/// always did.
pub(crate) fn judged_path(path: &str, root: Option<&Path>, cwd: Option<&Path>) -> String {
    let relative = Path::new(path);
    let dotted = relative.components().any(|c| matches!(c, Component::CurDir | Component::ParentDir));
    let (Some(root), Some(cwd)) = (root, cwd) else {
        return if dotted { fold_dots(relative) } else { path.to_string() };
    };
    if relative.has_root() {
        return if dotted { fold_dots(relative) } else { path.to_string() };
    }
    let joined = if dotted { without_dots(&cwd.join(relative)) } else { cwd.join(relative) };
    match joined.strip_prefix(root) {
        Ok(inside) => inside.to_string_lossy().to_string(),
        Err(_) => joined.to_string_lossy().to_string(),
    }
}

/// `path` with `.` dropped and every `..` that has a folder before it taking
/// that folder back (`firmware/../.gitignore` is `.gitignore`). A `..` with
/// nothing before it stays, so a path that leaves its start is not changed
/// into another one.
pub(crate) fn fold_dots(path: &Path) -> String {
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    let out: PathBuf = parts.iter().map(|c| c.as_os_str()).collect();
    out.to_string_lossy().to_string()
}

/// `path` with every `.` dropped and every `..` taking back the folder before
/// it, by its text alone (a `..` at the top of a drive stays at the top).
pub(crate) fn without_dots(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// How deep `tool_input_values` will recurse into a nested array/object
/// before it gives up and stops descending. `input` is the model's own tool
/// call, not something this project controls the shape of, so an unbounded
/// walk over one nested deep enough (deliberately or not) is a stack
/// overflow waiting to happen - the same "never trust a payload's own shape
/// to stay reasonable" stance `model::check::run`'s own file-size limit
/// takes for an unbounded read.
pub(crate) const MAX_TOOL_INPUT_WALK_DEPTH: usize = 32;

/// Every string VALUE inside a tool input, joined with newlines. Field names
/// are deliberately left out: a rule must match what the caller wrote, not
/// the shape of the payload it travelled in. Recursion is capped at
/// `MAX_TOOL_INPUT_WALK_DEPTH`: anything nested deeper is silently left out
/// of the flattened text rather than walked - the same "a missed case is
/// acceptable, a crash is not" stance this whole guard takes throughout.
pub(crate) fn tool_input_values(input: &Value) -> String {
    fn walk(v: &Value, out: &mut Vec<String>, depth: usize) {
        if depth > MAX_TOOL_INPUT_WALK_DEPTH {
            return;
        }
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Number(n) => out.push(n.to_string()),
            Value::Bool(b) => out.push(b.to_string()),
            Value::Array(items) => items.iter().for_each(|i| walk(i, out, depth + 1)),
            Value::Object(map) => map.values().for_each(|i| walk(i, out, depth + 1)),
            Value::Null => {}
        }
    }
    let mut out = Vec::new();
    walk(input, &mut out, 0);
    out.join("\n")
}

/// How long a string field's value may be and still get a `key=value` token.
pub(crate) const MAX_FIELD_TOKEN_VALUE: usize = 64;

/// The field tokens of a tool call that carries no command: one `key=value`
/// line per TOP-LEVEL scalar field, so a rule can address one field
/// (`model=fable`) apart from the same word in a brief. They are kept apart
/// from the flattened values (`tool_input_values`, unchanged) in the segment's
/// `fields`, and only a literal of that same `key=value` shape reads them -
/// so a field NAME never answers or trips a plain literal. A string value gets
/// a token only when it is short (at most `MAX_FIELD_TOKEN_VALUE` characters)
/// and has no whitespace - an identifier or a flag, never prose; a number or
/// a boolean always gets one. The key must be a plain name (`shell::field_token`).
pub(crate) fn tool_call_fields(input: &Value) -> String {
    let Value::Object(map) = input else { return String::new() };
    let mut tokens = Vec::new();
    for (key, value) in map {
        let value = match value {
            Value::String(s) if s.chars().count() <= MAX_FIELD_TOKEN_VALUE => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        let token = format!("{key}={value}");
        if shell::field_token(&token).is_some_and(|(k, _)| k == key) {
            tokens.push(token);
        }
    }
    tokens.join("
")
}
