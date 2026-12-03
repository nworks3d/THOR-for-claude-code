use super::*;

/// The unit, unit words and head of the segment at `k` with the patterns of every read-only
/// search in `range` left out - `None` when none of them has a pattern, so nothing differs.
// Each argument is a different input of one operation, passed as they are by its one call site; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn masked_reading(
    command: &str,
    raws: &[Raw],
    range: std::ops::RangeInclusive<usize>,
    d: Dialect,
    unit: &str,
    command_len: usize,
    k: usize,
    head: &[String],
) -> Option<Box<Masked>> {
    let mut any = false;
    let mut pieces: Vec<String> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut own_head: Option<Vec<String>> = None;
    for i in range {
        let raw = &raws[i];
        let text = command.get(raw.start..raw.end.max(raw.start)).unwrap_or("").trim();
        let masks = if raw.subs.is_empty() { search_patterns(&raw.words, d, text) } else { None };
        match masks {
            Some(masks) if !masks.is_empty() => {
                any = true;
                let kept: Vec<String> = raw
                    .words
                    .iter()
                    .enumerate()
                    .filter_map(|(j, w)| match masks.iter().find(|(m, _)| *m == j) {
                        Some((_, keep)) => (!keep.is_empty()).then(|| keep.clone()),
                        None => Some(w.clone()),
                    })
                    .collect();
                if i == k {
                    let mut h = head.to_vec();
                    for (m, keep) in &masks {
                        if let Some(at) = h.iter().skip(1).position(|w| *w == raw.words[*m]) {
                            if keep.is_empty() {
                                h.remove(at + 1);
                            } else {
                                h[at + 1] = keep.clone();
                            }
                        }
                    }
                    own_head = Some(h);
                }
                pieces.push(kept.join(" "));
                words.extend(kept);
            }
            _ => {
                pieces.push(text.to_string());
                words.extend(raw.words.iter().cloned());
            }
        }
    }
    if !any {
        return None;
    }
    let mut masked_unit = pieces.join("\n");
    let masked_len = masked_unit.len();
    masked_unit.push_str(unit.get(command_len..).unwrap_or(""));
    Some(Box::new(Masked {
        unit: masked_unit,
        command_len: masked_len,
        unit_words: words.join(" "),
        head: own_head.unwrap_or_else(|| head.to_vec()),
    }))
}

/// Command strings a segment runs by way of a wrapper, with their dialect and
/// whether they run on another machine: `sh|bash|zsh|dash|ksh -c STR` (any
/// single-dash flag cluster carrying c), a shell reading a heredoc script,
/// `powershell|pwsh -Command ...`, `cmd /c|/k ...`, `eval ...`,
/// `Invoke-Expression|iex ...`, and `ssh [opts] dest cmd...` (argv joined with
/// spaces, as OpenSSH does), plus a heredoc fed to a bare ssh or to
/// `ssh dest bash -s`.
pub(crate) fn wrapped_commands(head: &[String], heredoc: &str, d: Dialect) -> Vec<(String, Dialect, bool)> {
    let Some(first) = head.first() else { return Vec::new() };
    let name = base_lower(first);
    let rest = &head[1..];
    let mut out = Vec::new();
    if SHELLS.contains(&name.as_str()) {
        let is_c = |w: &String| {
            w.starts_with('-') && !w.starts_with("--") && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_alphabetic()) && w.contains('c')
        };
        if let Some(pos) = rest.iter().position(is_c) {
            if let Some(inner) = rest.get(pos + 1) {
                out.push((inner.clone(), Dialect::Sh, false));
            }
        } else if !heredoc.is_empty() && rest.iter().all(|w| w.starts_with('-')) {
            out.push((heredoc.to_string(), Dialect::Sh, false));
        }
    } else if name == "su" || name == "script" {
        // `su -c 'cmd' [user]`, `script -qc 'cmd' /dev/null`: the string after the c flag runs in a
        // shell of its own, exactly as after `bash -c`.
        let is_c = |w: &String| {
            w == "--command"
                || (w.starts_with('-') && !w.starts_with("--") && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_alphabetic()) && w.contains('c'))
        };
        if let Some(inner) = rest.iter().position(is_c).and_then(|pos| rest.get(pos + 1)) {
            out.push((inner.clone(), Dialect::Sh, false));
        }
    } else if name == "docker" {
        // `docker exec [opts] <container> <cmd>`: the command runs in another place, as after ssh.
        let remote = docker_exec_words(rest);
        if !remote.is_empty() {
            out.push((shell_quoted_join(&remote), Dialect::Sh, true));
        }
    } else if name == "powershell" || name == "pwsh" {
        if let Some(pos) = rest.iter().position(|w| w.eq_ignore_ascii_case("-command") || w.eq_ignore_ascii_case("-c")) {
            let inner = rest[pos + 1..].join(" ");
            if !inner.is_empty() {
                out.push((inner, Dialect::PowerShell, false));
            }
        }
    } else if name == "cmd" {
        if let Some(pos) = rest.iter().position(|w| w.eq_ignore_ascii_case("/c") || w.eq_ignore_ascii_case("/k")) {
            let inner = rest[pos + 1..].join(" ");
            if !inner.is_empty() {
                // cmd has no backslash escapes: read as the dialect that
                // keeps a backslash literal.
                out.push((inner, Dialect::PowerShell, false));
            }
        }
    } else if name == "find" {
        // `find . -exec deploy {} \;`: what runs after -exec, -execdir, -ok or -okdir, up to the
        // terminating `;` or `+`, is a command of its own.
        let mut j = 0;
        while j < rest.len() {
            if matches!(rest[j].as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
                let mut k = j + 1;
                while k < rest.len() && !matches!(rest[k].as_str(), ";" | "\\;" | "+") {
                    k += 1;
                }
                if k > j + 1 {
                    out.push((rest[j + 1..k].join(" "), d, false));
                }
                j = k;
            }
            j += 1;
        }
    } else if name == "eval" && d == Dialect::Sh {
        let inner = rest.join(" ");
        if !inner.is_empty() {
            out.push((inner, Dialect::Sh, false));
        }
    } else if name == "invoke-expression" || name == "iex" {
        let words: Vec<&String> =
            rest.iter().filter(|w| !w.eq_ignore_ascii_case("-command") && !w.eq_ignore_ascii_case("-c")).collect();
        let inner = words.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(" ");
        if !inner.is_empty() {
            out.push((inner, Dialect::PowerShell, false));
        }
    } else if name == "ssh" {
        let remote = ssh_remote_words(rest);
        let remote_shell = remote.first().is_some_and(|w| SHELLS.contains(&base_lower(w).as_str()));
        if !remote.is_empty() {
            out.push((remote.join(" "), Dialect::Sh, true));
        }
        if !heredoc.is_empty() && (remote.is_empty() || remote_shell) {
            out.push((heredoc.to_string(), Dialect::Sh, true));
        }
    }
    out
}

/// The words after `docker exec`'s container: options (the ones that take a value skip it), then the
/// container, then the command. Empty when the call is no `exec` or names no command.
fn docker_exec_words(rest: &[String]) -> Vec<String> {
    if rest.first().map(String::as_str) != Some("exec") {
        return Vec::new();
    }
    const WITH_VALUE: &[&str] = &["-e", "--env", "--env-file", "-u", "--user", "-w", "--workdir", "--detach-keys"];
    let mut i = 1;
    while i < rest.len() && rest[i].starts_with('-') && rest[i].len() > 1 {
        i += if WITH_VALUE.contains(&rest[i].as_str()) { 2 } else { 1 };
    }
    // `i` is the container; the command follows it.
    rest.get(i + 1..).map(<[String]>::to_vec).unwrap_or_default()
}

/// The words after ssh's destination: options (with the ones that take an
/// argument skipping it, glued or not), `--`, the destination, then the rest.
fn ssh_remote_words(rest: &[String]) -> Vec<String> {
    const WITH_ARG: &str = "BbcDEeFIiJLlmOoPpQRSWw";
    let mut i = 0;
    while i < rest.len() {
        let w = &rest[i];
        if w == "--" {
            i += 1;
            break;
        }
        if !w.starts_with('-') || w.len() < 2 {
            break;
        }
        let flags: Vec<char> = w[1..].chars().collect();
        let mut consumed_next = false;
        for (k, c) in flags.iter().enumerate() {
            if WITH_ARG.contains(*c) {
                if k + 1 == flags.len() {
                    consumed_next = true;
                }
                break;
            }
        }
        i += if consumed_next { 2 } else { 1 };
    }
    if i >= rest.len() {
        return Vec::new();
    }
    rest[i + 1..].to_vec()
}

/// The argv words as one shell text that reads back as the same words: a word with anything but
/// plain characters in it is single-quoted, so `sh -c 'git push'` stays an `sh` with a script
/// instead of falling apart into `sh -c git push`. `docker exec` passes its words on without a
/// shell, so the words and nothing else are what its program gets. (`ssh` joins with plain spaces
/// because the remote shell re-reads that text.)
fn shell_quoted_join(words: &[String]) -> String {
    let plain = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "_-./=:@%+,".contains(c));
    let quoted: Vec<String> = words.iter().map(|w| if plain(w) { w.clone() } else { format!("'{}'", w.replace('\'', "'\''")) }).collect();
    quoted.join(" ")
}
