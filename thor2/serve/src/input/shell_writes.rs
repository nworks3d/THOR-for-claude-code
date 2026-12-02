// ------------------------------------------------------- the shell write hole
//
// MEASURED: a rule anchored at a file with a `contains` or `absent` check
// refuses an Edit/Write of that file, but `rm file`, `truncate -s 0 file`,
// `sed -i ... file`, `echo x > file`, `tee file`, `mv other file` and
// `cp other file` from Bash walk straight past it - a shell write is a
// write, and until now only Edit/Write ever counted as one.
// `shell_write_targets` below is what `serve::absent_guard`'s command guard
// (`serve::guard_verdict::command`) feeds through the SAME
// file-based checks a real Edit/Write already goes through, so the same
// rule refuses both.
//
// THE SAME SEGMENTS AS EVERY COMMAND TOOTH (the door). The call
// is read with `serve::shell::segments`, the one tokenizer: a write on its
// own line after a `cd` (`cd x<NL>rm f`), inside `$(...)`, or inside a
// `bash -lc '...'` that is not at the head of the line is found, where the
// old whitespace-and-operator tokenizer missed all three. A heredoc body fed
// to `cat` is data, never a write; a command sent over `ssh` runs on another
// machine, so a file it names is never a local file.

/// A candidate argument names a real path, never a flag or a glob - the two
/// filters every verb-specific reader below shares. GLOBS ARE IGNORED
/// deliberately: a glob names nothing until the shell expands it, and this
/// function never runs a shell, so there is no way to know which real files
/// a pattern like `*.log` would touch - guessing and refusing on that guess
/// would refuse honest work the glob may not even reach the guarded file at
/// all.
pub(crate) fn is_path_arg(w: &str) -> bool {
    !w.starts_with('-') && !w.contains('*') && !w.contains('?')
}

/// What actually happens to the file a shell write touches - never a bare
/// "written", because a rule anchored there needs to know WHICH proof still
/// applies: a `Contains` check has nothing left to hold once the file is
/// gone or emptied, while a location prohibition cares only that the path
/// was touched at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellWriteEffect {
    /// `rm`/`git rm`: the file stops existing.
    Removed,
    /// `truncate -s 0`, or a bare `> f` / `: > f` with nothing feeding it:
    /// the file still exists, but every byte it held is gone.
    Emptied,
    /// `sed -i`, `tee`, a `>`/`>>` redirection with a real producer in front
    /// of it, or a `mv`/`cp` destination: the file's content changes, but
    /// it is not necessarily reduced to nothing.
    Rewritten,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellWrite {
    pub path: String,
    pub effect: ShellWriteEffect,
}

/// A shell write together with a directory of the segment that makes it
/// (`shell::Segment::dir`, or `shell::Segment::any_cd_dir` when an earlier
/// `cd` may not have run): a relative path in it is relative to that folder,
/// not to the session's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellWriteAt {
    pub write: ShellWrite,
    pub dir: Option<std::sync::Arc<str>>,
}

/// Every real WRITE a shell command performs directly, bypassing the
/// Edit/Write tool entirely, paired with what actually happens to the file -
/// see this module's own "the shell write hole" section above for the
/// measurement this closes, and `ShellWriteEffect`'s own doc comment for why
/// the effect is never collapsed to a bare "written". Read in the sh dialect;
/// the hook reads the call's own segments with [`shell_writes_in`].
///
/// FLAGS ARE SKIPPED (a token starting with `-` is never read as a path -
/// `rm -rf` names one flag and zero files on its own). GLOBS ARE IGNORED
/// (see `is_path_arg`'s own doc comment for why guessing would cost more
/// than it catches). A QUOTED PATH WITH A SPACE is read whole.
///
/// `sh -c "..."`, `bash -lc "..."`, `powershell -Command "..."` and every
/// other wrapper `serve::shell` descends are read as the command they run,
/// never as the wrapper's own words - a Bash tool call routed through one of
/// these would otherwise name no file at all.
pub fn shell_write_targets(command: &str) -> Vec<ShellWrite> {
    shell_writes_in(&crate::shell::segments(command, crate::shell::Dialect::Sh)).into_iter().map(|w| w.write).collect()
}

/// [`shell_write_targets`] over a call already cut into `segments`, each
/// write paired with its segment's directory - twice when an earlier `cd`
/// that may not have run would put it elsewhere (`Segment::any_cd_dir`), so
/// it is judged in both folders. A segment reached through `ssh` is skipped:
/// the file it names is on another machine. So is the whole call read flat
/// (`Segment::flat`), whose words are not one command.
pub fn shell_writes_in(segments: &[crate::shell::Segment]) -> Vec<ShellWriteAt> {
    let mut out = Vec::new();
    for segment in segments {
        if segment.remote || segment.flat {
            continue;
        }
        let mut writes = Vec::new();
        collect_segment_writes(&segment.head, &mut writes);
        for redirect in &segment.redirects {
            collect_redirect(redirect, &mut writes);
        }
        for write in writes {
            out.push(ShellWriteAt { write: write.clone(), dir: segment.dir.clone() });
            if segment.any_cd_dir != segment.dir {
                out.push(ShellWriteAt { write, dir: segment.any_cd_dir.clone() });
            }
        }
    }
    out
}

/// The size `truncate -s <n>` was given, and the file it names, if any -
/// `-s 0` and `-s0` both spell the same flag. `-s 0` (and only `-s 0`)
/// empties the file; any other size still rewrites it (it may grow, or
/// shrink to something other than nothing), so only the zero case is ever
/// reported as `Emptied`.
pub(crate) fn collect_truncate(rest: &[&str], out: &mut Vec<ShellWrite>) {
    let mut size: Option<&str> = None;
    let mut file: Option<&str> = None;
    let mut i = 0;
    while i < rest.len() {
        let w = rest[i];
        if w == "-s" {
            size = rest.get(i + 1).copied();
            i += 2;
            continue;
        }
        if let Some(v) = w.strip_prefix("-s") {
            if !v.is_empty() {
                size = Some(v);
            }
            i += 1;
            continue;
        }
        if is_path_arg(w) {
            file = Some(w);
        }
        i += 1;
    }
    if let Some(f) = file {
        let effect = if size == Some("0") { ShellWriteEffect::Emptied } else { ShellWriteEffect::Rewritten };
        out.push(ShellWrite { path: f.to_string(), effect });
    }
}

/// `sed -i`'s own target files: the first non-flag argument is the SCRIPT
/// ('s/a/b/'), never a file - a glob character there is the script's own
/// regex syntax, not a filesystem glob, so only the arguments AFTER it are
/// ever read as paths. With fewer than two non-flag arguments (a script with
/// no file named, reading stdin, or a shape this cannot tell apart from
/// that), nothing is reported rather than guessed at.
pub(crate) fn collect_sed_i(rest: &[&str], out: &mut Vec<ShellWrite>) {
    let non_flags: Vec<&str> = rest.iter().copied().filter(|w| !w.starts_with('-')).collect();
    if non_flags.len() < 2 {
        return;
    }
    for w in &non_flags[1..] {
        if is_path_arg(w) {
            out.push(ShellWrite { path: (*w).to_string(), effect: ShellWriteEffect::Rewritten });
        }
    }
}

/// One `>`/`>>` redirection (`shell::Redirect`, recorded by the scanner with
/// whether a real producer runs in its segment). A bare `:` is the shell
/// no-op idiom for "truncate this file, run nothing", so it counts as no
/// producer at all - `: > f` and a bare `> f` both EMPTY the file, while any
/// real command in the segment (`echo x`, `printf ...`) REWRITES it, and `>>`
/// always rewrites regardless, since append can never simply empty a file.
pub(crate) fn collect_redirect(redirect: &crate::shell::Redirect, out: &mut Vec<ShellWrite>) {
    if !is_path_arg(&redirect.target) {
        return;
    }
    let effect =
        if redirect.append || redirect.producer { ShellWriteEffect::Rewritten } else { ShellWriteEffect::Emptied };
    out.push(ShellWrite { path: redirect.target.clone(), effect });
}

/// One segment's own verb-shaped writes (`rm`, `git rm`, `truncate -s 0`,
/// `sed -i`, `tee`, `mv`/`cp`'s own destination), read from its HEAD - so
/// `sudo rm f` and `/bin/rm f` are the same write as `rm f`. Its redirections
/// are read separately (`collect_redirect`), never `else`, so a segment like
/// `tee f > log` reports BOTH targets rather than one silently winning.
pub(crate) fn collect_segment_writes(head: &[String], out: &mut Vec<ShellWrite>) {
    let words: Vec<&str> = head.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["rm", rest @ ..] => {
            for w in rest {
                if is_path_arg(w) {
                    out.push(ShellWrite { path: (*w).to_string(), effect: ShellWriteEffect::Removed });
                }
            }
        }
        ["git", "rm", rest @ ..] => {
            for w in rest {
                if is_path_arg(w) {
                    out.push(ShellWrite { path: (*w).to_string(), effect: ShellWriteEffect::Removed });
                }
            }
        }
        ["truncate", rest @ ..] => collect_truncate(rest, out),
        ["sed", rest @ ..] if rest.iter().any(|w| w.starts_with("-i") || w.starts_with("--in-place")) => {
            collect_sed_i(rest, out)
        }
        ["tee", rest @ ..] => {
            for w in rest {
                if is_path_arg(w) {
                    out.push(ShellWrite { path: (*w).to_string(), effect: ShellWriteEffect::Rewritten });
                }
            }
        }
        ["mv", rest @ ..] | ["cp", rest @ ..] => {
            if let Some(dest) = rest.iter().rev().find(|w| is_path_arg(w)) {
                out.push(ShellWrite { path: (*dest).to_string(), effect: ShellWriteEffect::Rewritten });
            }
        }
        _ => {}
    }
}
