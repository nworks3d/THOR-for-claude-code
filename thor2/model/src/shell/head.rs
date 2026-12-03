use super::*;

pub(crate) const RESERVED: &[&str] = &["!", "{", "}", "then", "else", "elif", "do", "if", "while", "until"];
pub(crate) const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

pub(crate) fn is_assignment(w: &str) -> bool {
    let Some(eq) = w.find('=') else { return false };
    let name = &w[..eq];
    let mut cs = name.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A PowerShell variable assignment typed without spaces: `$name='...'`,
/// `$env:NAME=...`, `$name+=...` (`${name}=` is cut into three words by the
/// scanner before it gets here, and is not handled). The word is the assignment,
/// never the program - `$src='C:\tools\install.exe'` runs nothing
/// 14, H2). A spaced `$name = ...` needs no help: its first word is `$name`.
pub(crate) fn is_ps_assignment(w: &str) -> bool {
    let Some(rest) = w.strip_prefix('$') else { return false };
    let Some(eq) = rest.find('=') else { return false };
    let name = rest[..eq].trim_end_matches(['+', '-', '*', '/', '%']);
    let mut cs = name.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
}

/// The words of a PowerShell statement `$name = command args` (also
/// `$name=command args`, `$env:NAME += command args`) with the assignment
/// taken off the front: the command on its right runs, so it is the program
/// (`$p = Start-Process cmd.exe` starts a process). `None` when the statement
/// is no assignment, or when the right side is a string, a variable, a number,
/// a group, a type or a block - `$src = 'C:\bin\install.exe'` runs nothing.
fn ps_assigned_command(words: &[String], text: &str) -> Option<Vec<String>> {
    let first = words.first()?;
    let name = first.strip_prefix('$')?;
    let value_is_bare_word = || {
        let after = text.get(text.find('=')? + 1..)?.trim_start();
        let c = after.chars().next()?;
        Some(c.is_alphabetic() || matches!(c, '.' | '\\' | '/'))
    };
    if words.len() >= 3 && matches!(words[1].as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':');
        if !name.is_empty() && name.chars().all(plain) && value_is_bare_word()? {
            return Some(words[2..].to_vec());
        }
        return None;
    }
    if is_ps_assignment(first) && value_is_bare_word() == Some(true) {
        let value = &first[first.find('=')? + 1..];
        if !value.is_empty() {
            let mut rest = vec![value.to_string()];
            rest.extend(words[1..].iter().cloned());
            return Some(rest);
        }
    }
    None
}

/// THE ONE LIST OF PROGRAMS THAT ONLY CARRY ANOTHER PROGRAM ALONG (`timeout 5 deploy`, `sudo -u bob
/// deploy`, `env -i FOO=1 deploy`, `echo x | xargs deploy`). A segment that starts with one runs the
/// program after it and its own options: `head_and_program` takes them off the front, so every rule
/// binds to the wrapped command exactly as if it ran bare. `serve`'s hook-forge check reads the same
/// list (`serve::hook_forge`); there is no second copy.
pub const WRAPPER_PROGRAMS: &[&str] = &[
    "timeout", "env", "nice", "ionice", "stdbuf", "time", "sudo", "doas", "nohup", "exec", "command", "builtin", "call", "setsid", "xargs",
    // Each runs the wrapped command, so it is looked through to reach every rule bound to it.
    "watch", "unbuffer", "taskset", "runuser", "flock", "chrt",
    // They carry the command along as well (`wsl -- git push`, `parallel git push ::: a b`).
    "wsl", "parallel",
];

/// The index of the word after a wrapper's own options. `at` is the index of the wrapper word.
pub fn skip_wrapper(name: &str, words: &[String], at: usize) -> usize {
    let mut i = at + 1;
    let flag = |i: usize| words.get(i).is_some_and(|w| w.starts_with('-') && w.len() > 1);
    // `-x value`: the option itself is the whole word and takes the next as its value; `-xvalue` and
    // `--long=value` are one word.
    let takes = |i: usize, with_value: &[&str]| words.get(i).is_some_and(|w| with_value.contains(&w.as_str()));
    match name {
        "sudo" => {
            while flag(i) {
                i += if takes(i, &["-u", "-g", "-h", "-p", "-C", "-D", "-r", "-t", "-U"]) { 2 } else { 1 };
            }
        }
        "doas" => {
            while flag(i) {
                i += if takes(i, &["-u", "-C"]) { 2 } else { 1 };
            }
        }
        "env" => {
            while i < words.len() && (words[i].starts_with('-') || is_assignment(&words[i])) {
                i += if words[i] == "-u" { 2 } else { 1 };
            }
        }
        "nohup" | "exec" | "builtin" | "call" | "setsid" => {}
        // `time -p git push` and `command -p git push`: the flags are the wrapper's own.
        "time" | "command" => {
            while flag(i) {
                i += 1;
            }
        }
        "nice" => {
            if takes(i, &["-n"]) {
                i += 2;
            } else if flag(i) {
                i += 1;
            }
        }
        "ionice" => {
            while flag(i) {
                i += if takes(i, &["-c", "-n", "-p", "-P", "-t", "-u"]) { 2 } else { 1 };
            }
        }
        "stdbuf" => {
            while flag(i) {
                i += if takes(i, &["-i", "-o", "-e"]) { 2 } else { 1 };
            }
        }
        "timeout" => {
            while flag(i) {
                i += if takes(i, &["-s", "-k"]) { 2 } else { 1 };
            }
            i += 1; // the duration
        }
        "xargs" => {
            while flag(i) {
                i += if takes(i, &["-n", "-I", "-L", "-P", "-s", "-E", "-d", "-a"]) { 2 } else { 1 };
            }
        }
        "watch" => {
            while flag(i) {
                i += if takes(i, &["-n", "--interval"]) { 2 } else { 1 };
            }
        }
        "unbuffer" => {
            while flag(i) {
                i += 1;
            }
        }
        "runuser" => {
            while flag(i) {
                i += if takes(i, &["-u", "-g", "-G", "-s", "-w"]) { 2 } else { 1 };
            }
        }
        // `taskset -c 0-3 deploy` names its processors with a flag, `taskset 0x3 deploy` as a word.
        "taskset" => {
            let mut listed = false;
            while flag(i) {
                listed |= takes(i, &["-c", "--cpu-list"]);
                i += if takes(i, &["-c", "--cpu-list"]) { 2 } else { 1 };
            }
            if !listed {
                i += 1;
            }
        }
        // `flock [options] <lock file> deploy`, `chrt [options] <priority> deploy`: one word of
        // their own after the options.
        "flock" => {
            while flag(i) {
                i += if takes(i, &["-w", "--timeout", "-E", "--conflict-exit-code"]) { 2 } else { 1 };
            }
            i += 1;
        }
        "chrt" => {
            while flag(i) {
                i += 1;
            }
            i += 1;
        }
        // `wsl [-d X] [-u X] [--cd X] [--] cmd`: `--` ends the options.
        "wsl" => {
            while flag(i) {
                if words[i] == "--" {
                    i += 1;
                    break;
                }
                i += if takes(i, &["-d", "--distribution", "-u", "--user", "--cd", "--shell-type"]) { 2 } else { 1 };
            }
        }
        // `parallel [options] cmd ::: args`: the command is the first word after the options; the
        // arguments after `:::` are only its input.
        "parallel" => {
            while flag(i) {
                i += if takes(i, &["-j", "--jobs", "-a", "--arg-file", "-S", "--sshlogin", "-n", "-N", "-L", "-I", "--colsep", "-d", "--delimiter"]) {
                    2
                } else {
                    1
                };
            }
        }
        _ => {}
    }
    i
}

/// A word's last path part, lowercased, without a `.exe` suffix.
pub(crate) fn base_lower(w: &str) -> String {
    let base = w.rsplit(['/', '\\']).next().unwrap_or(w).to_lowercase();
    base.strip_suffix(".exe").map(str::to_string).unwrap_or(base)
}

/// The words with shell syntax taken off the front - see `Segment::head` -
/// and the program they run (see `Segment::program`). `text` is the
/// segment's own text as typed (quotes kept): the words alone cannot tell
/// `$p = 'cmd'` (a string) from `$p = cmd` (a command).
pub(crate) fn head_and_program(words: &[String], d: Dialect, text: &str) -> (Vec<String>, String) {
    let assigned;
    let words = match (d == Dialect::PowerShell).then(|| ps_assigned_command(words, text)).flatten() {
        Some(rest) => {
            assigned = rest;
            &assigned[..]
        }
        None => words,
    };
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if RESERVED.contains(&w) || is_assignment(w) || (d == Dialect::PowerShell && is_ps_assignment(w)) {
            i += 1;
            continue;
        }
        let name = base_lower(w);
        if !WRAPPER_PROGRAMS.contains(&name.as_str()) {
            break;
        }
        i = skip_wrapper(&name, words, i);
    }
    let mut out: Vec<String> = words[i.min(words.len())..].to_vec();
    let mut program = String::new();
    if let Some(first) = out.first_mut() {
        let base = first.rsplit(['/', '\\']).next().unwrap_or(first).to_string();
        program = base.to_lowercase();
        let lower = base.to_lowercase();
        *first = if lower.ends_with(".exe") { base[..base.len() - 4].to_string() } else { base };
    }
    // git's own global options sit between `git` and its subcommand
    // (`git -C repo push`, `git -c k=v commit`, `git --no-pager log`): an
    // anchor names the subcommand, so they come out of the head.
    if out.first().is_some_and(|w| w.eq_ignore_ascii_case("git")) {
        let mut j = 1;
        while j < out.len() {
            let w = out[j].as_str();
            if matches!(w, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path") {
                j += 2;
            } else if w.starts_with("--git-dir=")
                || w.starts_with("--work-tree=")
                || w.starts_with("--namespace=")
                || w.starts_with("--exec-path=")
                || matches!(w, "--no-pager" | "-P" | "--paginate" | "-p" | "--bare" | "--no-replace-objects" | "--literal-pathspecs" | "--no-optional-locks")
            {
                j += 1;
            } else {
                break;
            }
        }
        if j > 1 {
            out.drain(1..j.min(out.len()));
        }
    }
    (out, program)
}
