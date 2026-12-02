use super::*;

// ------------------------------------------------------------------ segments

/// What a `cd`-like command does to the folder the commands after it run in
/// (see this module's doc comment, "THE FOLDER"). Read the way the shell
/// itself reads the command: a form the shell refuses moves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CdEffect {
    /// Not the shell's own `cd`, `pushd` or `popd` at all: `sudo cd x`,
    /// `env cd x` or `/usr/bin/cd x` run a program, which moves nothing here,
    /// and bash has no `chdir`, `sl` or `Set-Location`.
    None,
    /// The shell refuses it - an operand too many, an option it does not
    /// know, an empty folder name - and the folder stays where it was.
    Refused,
    /// `cd dir`, `pushd dir`: the folder becomes `target` (`~` for a bare
    /// `cd`, the home folder no reader resolves); a `pushd` saves the folder
    /// it leaves on the stack first.
    To { target: String, save: bool },
    /// PowerShell's bare `pushd`: the folder itself is saved on the stack,
    /// and stays.
    SaveHere,
    /// sh's `pushd -n dir`: the stack grows and the folder stays. What was
    /// saved is typed text bash resolves only when it is popped, so it is a
    /// folder no reader resolves.
    SaveUnknown,
    /// `popd`: back to the folder on top of the stack.
    Back,
    /// sh's `popd -n`: the stack loses its top, and the folder stays.
    Drop,
    /// sh's bare `pushd`: the folder and the top of the stack change places.
    Swap,
    /// A stack rotation (`pushd +1`, `popd -0`) or a named PowerShell stack:
    /// the folder, and the stack, can no longer be told.
    Lost,
}

/// A folder no reader resolves (`guard_verdict::effective_dir` reads `-` as
/// the previous folder): where a popped, rotated or unknown stack leaves the
/// folder.
pub const UNKNOWN_DIR: &str = "-";

/// What `words` (a simple command as typed; `head` is the same with shell
/// syntax taken off the front) does to the folder in dialect `d`. Only a
/// command the shell runs itself moves it: the words taken off in front of
/// the head may only be reserved words, assignments, `time`, `command` and
/// `builtin`, and the name must be typed as the shell's own - never with a
/// folder in front of it.
pub(crate) fn cd_effect(words: &[String], head: &[String], d: Dialect) -> CdEffect {
    let Some(skipped) = words.len().checked_sub(head.len()) else { return CdEffect::None };
    let (prefix, typed) = words.split_at(skipped);
    let Some(name) = typed.first() else { return CdEffect::None };
    let in_this_shell =
        |w: &String| RESERVED.contains(&w.as_str()) || is_assignment(w) || matches!(w.as_str(), "time" | "command" | "builtin");
    if !prefix.iter().all(in_this_shell) {
        return CdEffect::None;
    }
    let name = name.to_lowercase();
    let args = &typed[1..];
    match d {
        Dialect::Sh => match name.as_str() {
            "cd" => sh_cd(args),
            "pushd" => sh_pushd(args),
            "popd" => sh_popd(args),
            _ => CdEffect::None,
        },
        Dialect::PowerShell => {
            let name = name.strip_prefix("microsoft.powershell.management\\").unwrap_or(&name);
            match name {
                "cd" | "chdir" | "sl" | "set-location" => ps_location(args, PsLocation::Set),
                "pushd" => ps_location(args, PsLocation::Push),
                "popd" | "pop-location" => ps_location(args, PsLocation::Pop),
                _ => CdEffect::None,
            }
        }
    }
}

/// bash's `cd [-L|[-P [-e]]] [dir]`
/// `-@` is refused): options only from `L`, `P` and `e`, then `--` or one
/// folder at most.
fn sh_cd(args: &[String]) -> CdEffect {
    let mut i = 0;
    while let Some(w) = args.get(i) {
        if w == "--" {
            i += 1;
            break;
        }
        if w.len() < 2 || !w.starts_with('-') {
            break;
        }
        if !w[1..].chars().all(|c| matches!(c, 'L' | 'P' | 'e')) {
            return CdEffect::Refused;
        }
        i += 1;
    }
    match &args[i..] {
        [] => CdEffect::To { target: "~".to_string(), save: false },
        [dir] if !dir.is_empty() => CdEffect::To { target: dir.clone(), save: false },
        _ => CdEffect::Refused,
    }
}

/// `+N` or `-N`: a place on bash's directory stack.
fn is_stack_offset(w: &str) -> bool {
    let Some(digits) = w.strip_prefix(['+', '-']) else { return false };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// bash's `pushd [-n] [+N | -N | dir]`, as its own option loop reads it.
fn sh_pushd(args: &[String]) -> CdEffect {
    let (mut no_cd, mut rotate) = (false, false);
    let mut i = 0;
    while let Some(w) = args.get(i) {
        if w == "-n" {
            no_cd = true;
        } else if w == "--" {
            i += 1;
            break;
        } else if w == "-" || !w.starts_with(['+', '-']) {
            break;
        } else if is_stack_offset(w) {
            rotate = true;
        } else {
            return CdEffect::Refused;
        }
        i += 1;
    }
    if rotate {
        return CdEffect::Lost;
    }
    match (no_cd, &args[i..]) {
        (true, []) => CdEffect::Refused,
        (true, _) => CdEffect::SaveUnknown,
        (false, []) => CdEffect::Swap,
        (false, [dir]) if !dir.is_empty() => CdEffect::To { target: dir.clone(), save: true },
        _ => CdEffect::Refused,
    }
}

/// bash's `popd [-n] [+N | -N]`: any other word is refused; after `--` the
/// rest is not read.
fn sh_popd(args: &[String]) -> CdEffect {
    let (mut no_cd, mut offset) = (false, false);
    for w in args {
        if w == "-n" {
            no_cd = true;
        } else if w == "--" || w.is_empty() {
            break;
        } else if is_stack_offset(w) {
            offset = true;
        } else {
            return CdEffect::Refused;
        }
    }
    if offset {
        CdEffect::Lost
    } else if no_cd {
        CdEffect::Drop
    } else {
        CdEffect::Back
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PsLocation {
    Set,
    Push,
    Pop,
}

/// The parameters of `Set-Location`, `Push-Location` and `Pop-Location` in
/// Windows PowerShell 5.1, as `Get-Command` lists them: name, aliases, and
/// whether it takes a value. `Pop-Location` has no `path` or `literalpath`.
const PS_LOCATION_PARAMS: &[(&str, &[&str], bool)] = &[
    ("path", &[], true),
    ("literalpath", &["pspath"], true),
    ("passthru", &[], false),
    ("stackname", &[], true),
    ("verbose", &["vb"], false),
    ("debug", &["db"], false),
    ("erroraction", &["ea"], true),
    ("warningaction", &["wa"], true),
    ("informationaction", &["infa"], true),
    ("errorvariable", &["ev"], true),
    ("warningvariable", &["wv"], true),
    ("informationvariable", &["iv"], true),
    ("outvariable", &["ov"], true),
    ("outbuffer", &["ob"], true),
    ("pipelinevariable", &["pv"], true),
    ("usetransaction", &["usetx"], false),
];

/// The parameter `-name` binds to, as PowerShell binds it: a name or alias
/// typed in full, else the ONE parameter whose name or an alias starts with
/// it. `None` when there is none, or more than one (PowerShell refuses the
/// call as ambiguous).
fn ps_param(name: &str, cmd: PsLocation) -> Option<(&'static str, bool)> {
    let name = name.to_lowercase();
    let known = || {
        PS_LOCATION_PARAMS.iter().filter(move |(p, _, _)| cmd != PsLocation::Pop || !matches!(*p, "path" | "literalpath"))
    };
    if let Some((p, _, value)) = known().find(|(p, aliases, _)| *p == name || aliases.contains(&name.as_str())) {
        return Some((p, *value));
    }
    let mut hits = known().filter(|(p, aliases, _)| p.starts_with(&name) || aliases.iter().any(|a| a.starts_with(&name)));
    let (p, _, value) = hits.next()?;
    hits.next().is_none().then_some((p, *value))
}

/// PowerShell's `Set-Location` (`cd`, `chdir`, `sl`), `Push-Location`
/// (`pushd`) and `Pop-Location` (`popd`), bound the way PowerShell binds
/// them (measured on 5.1): at most one folder, named or positional; a
/// parameter it does not know, an ambiguous one or `-UseTransaction` is
/// refused; `-StackName` names a stack this reader does not keep.
fn ps_location(args: &[String], cmd: PsLocation) -> CdEffect {
    let mut folders: Vec<&str> = Vec::new();
    let mut named_stack = false;
    let mut params_ended = false;
    let mut i = 0;
    while let Some(w) = args.get(i) {
        i += 1;
        if !params_ended && w == "--" {
            params_ended = true;
            continue;
        }
        let is_param = !params_ended && w.starts_with('-') && w[1..].starts_with(|c: char| c.is_ascii_alphabetic());
        if !is_param {
            folders.push(w);
            continue;
        }
        let (name, attached) = match w[1..].split_once(':') {
            Some((name, value)) => (name, Some(value)),
            None => (&w[1..], None),
        };
        let Some((param, takes_value)) = ps_param(name, cmd) else { return CdEffect::Refused };
        let value = match (takes_value, attached) {
            (true, None) => {
                let Some(next) = args.get(i) else { return CdEffect::Refused };
                i += 1;
                Some(next.as_str())
            }
            _ => attached,
        };
        match param {
            "path" | "literalpath" => folders.extend(value),
            "stackname" => named_stack = true,
            "usetransaction" => return CdEffect::Refused,
            _ => {}
        }
    }
    match (cmd, folders.as_slice(), named_stack) {
        (_, [_, _, ..], _) | (_, [""], _) => CdEffect::Refused,
        (PsLocation::Set, _, true) => CdEffect::Refused,
        (PsLocation::Set, [], false) => CdEffect::To { target: "~".to_string(), save: false },
        (PsLocation::Set, [dir], false) => CdEffect::To { target: dir.to_string(), save: false },
        (PsLocation::Push, [], true) => CdEffect::Refused,
        (PsLocation::Push, [], false) => CdEffect::SaveHere,
        (PsLocation::Push, [_], true) => CdEffect::Lost,
        (PsLocation::Push, [dir], false) => CdEffect::To { target: dir.to_string(), save: true },
        (PsLocation::Pop, [], true) => CdEffect::Lost,
        (PsLocation::Pop, [], false) => CdEffect::Back,
        (PsLocation::Pop, [_], _) => CdEffect::Refused,
    }
}

/// A directory text that starts from nowhere of its own: an absolute path
/// (`crate::checkout::is_absolute_path`), plus what a shell reads as one before
/// the folder is known: a leading backslash, `C:foo` (the drive's own folder),
/// the home folder or a variable.
fn is_absolute_text(p: &str) -> bool {
    let b = p.as_bytes();
    crate::checkout::is_absolute_path(p)
        || p.starts_with('\\')
        || p.starts_with('~')
        || p.starts_with('$')
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// `target` read from `base`: joined onto it by text when relative, as it
/// stands otherwise - and `TOO_LONG_DIR` when that text runs past
/// `MAX_DIR_TEXT` (a chain of a thousand `cd a` must not cost the hook a
/// thousand ever longer folder names).
pub(crate) fn join_dir(base: Option<&str>, target: &str) -> Arc<str> {
    let joined = match base {
        Some(TOO_LONG_DIR) if !is_absolute_text(target) => return Arc::from(TOO_LONG_DIR),
        Some(base) if !is_absolute_text(target) => format!("{}/{target}", base.trim_end_matches(['/', '\\'])),
        _ => target.to_string(),
    };
    if joined.len() > MAX_DIR_TEXT {
        Arc::from(TOO_LONG_DIR)
    } else {
        Arc::from(joined)
    }
}

/// The repository a git call's own options or environment point it at: `-C`
/// (chained when repeated), then `--git-dir`, else a `GIT_DIR=` written in
/// front of it, read from where `-C` put it. Read only when the head's
/// program is git; `None` when nothing names one, and git finds the
/// repository from the folder it runs in. A `--work-tree` or `GIT_WORK_TREE=`
/// chooses nothing: it names where the files are, never which repository git
/// acts on (`git --work-tree=../other push` pushes the repository of the
/// folder it runs in).
pub(crate) fn git_dir_override(words: &[String]) -> Option<Arc<str>> {
    let git_at = words.iter().position(|w| base_lower(w) == "git")?;
    let env_dir = words[..git_at].iter().rev().find_map(|w| w.strip_prefix("GIT_DIR="));
    let mut c_dir: Option<Arc<str>> = None;
    let mut git_dir = None;
    let mut j = git_at + 1;
    while j < words.len() {
        let w = words[j].as_str();
        if w == "-C" {
            if let Some(v) = words.get(j + 1) {
                c_dir = Some(join_dir(c_dir.as_deref(), v));
            }
            j += 2;
        } else if w == "--git-dir" {
            git_dir = words.get(j + 1).map(String::as_str);
            j += 2;
        } else if matches!(w, "-c" | "--work-tree" | "--namespace" | "--exec-path") {
            j += 2;
        } else if let Some(v) = w.strip_prefix("--git-dir=") {
            git_dir = Some(v);
            j += 1;
        } else if w.starts_with("--work-tree=")
            || w.starts_with("--namespace=")
            || w.starts_with("--exec-path=")
            || matches!(
                w,
                "--no-pager" | "-P" | "--paginate" | "-p" | "--bare" | "--no-replace-objects" | "--literal-pathspecs" | "--no-optional-locks"
            )
        {
            j += 1;
        } else {
            break;
        }
    }
    match (c_dir, git_dir.or(env_dir)) {
        (c, Some(named)) => Some(join_dir(c.as_deref(), named)),
        (c, None) => c,
    }
}
