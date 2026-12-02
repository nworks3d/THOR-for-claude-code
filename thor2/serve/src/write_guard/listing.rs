//! Commands that feed a shell or a listing into a remover, and copies that land on a protected path.

use super::*;

/// Whether a command that prints text is piped into a shell that reads it as a script: `printf
/// 'rm x' | sh`, `echo... | bash`, `Write-Output... | iex`.
pub(crate) fn feeds_a_shell(words: &[String], next: Option<&[String]>) -> bool {
    let (Some((printer, _)), Some(next)) = (leader_of(words), next) else { return false };
    // A string in a pipeline (`'Remove-Item x' | powershell`) prints itself.
    let a_string = words.len() == 1 && words[0].contains(' ');
    if !a_string && !matches!(printer.as_str(), "printf" | "echo" | "write-output" | "write-host" | "cat") {
        return false;
    }
    let Some((reader, rest)) = leader_of(next) else { return false };
    if matches!(reader.as_str(), "iex" | "invoke-expression") {
        return rest.is_empty();
    }
    SHELLS.contains(&reader.as_str()) && !rest.iter().any(|w| matches!(w.to_ascii_lowercase().as_str(), "-c" | "-command" | "/c" | "-file"))
}

pub(crate) const REMOVERS: [&str; 9] = ["rm", "del", "erase", "rmdir", "rd", "remove-item", "ri", "unlink", "shred"];
/// Commands that list files and print their names, so what follows the pipe can act on them.
const LISTERS: [&str; 8] = ["gci", "dir", "ls", "get-childitem", "get-item", "gi", "find", "fd"];

/// Whether a command in a pipeline, or a command followed by `(` and a listing, removes or writes
/// the files whose names it is fed: `Remove-Item` or `rm` with no path of its own, `xargs rm`,
/// `ForEach-Object { Remove-Item $_ }`, `Set-Content` or `Out-File` with no path.
pub(crate) fn consumes_a_listing(words: &[String]) -> bool {
    let Some((name, rest)) = leader_of(words) else { return false };
    let no_path = |skip_values: bool| {
        let mut skip = false;
        !rest.iter().any(|w| {
            if skip {
                skip = false;
                return false;
            }
            if skip_values && matches!(w.to_ascii_lowercase().as_str(), "-value" | "-inputobject") {
                skip = true;
                return false;
            }
            !w.starts_with('-') && !(w.starts_with('/') && w.len() <= 3)
        })
    };
    if REMOVERS.contains(&name.as_str()) {
        return no_path(false);
    }
    if matches!(name.as_str(), "set-content" | "sc" | "add-content" | "ac" | "clear-content" | "clc" | "out-file") {
        return no_path(true);
    }
    matches!(name.as_str(), "xargs" | "foreach-object" | "foreach" | "%") && rest.iter().any(|w| REMOVERS.contains(&command_name(w).as_str()))
}

/// Whether the command that feeds the removal at `at` lists a protected folder. Whatever stands
/// between the listing and the removal (`Where-Object`, `Select-Object`, a `-Filter`) does not make
/// it safe: the filter is not read.
pub(crate) fn lists_protected(p: &Protected, segments: &[(Vec<String>, Vec<String>, bool)], at: usize, cwd: Option<&str>) -> bool {
    let mut j = at;
    while j > 0 && segments[j - 1].2 {
        j -= 1;
        let words = &segments[j].0;
        let Some((name, _)) = leader_of(words) else { continue };
        if LISTERS.contains(&name.as_str()) && lister_reaches_protected(p, words, cwd) {
            return true;
        }
    }
    false
}

/// A `Get-ChildItem <store>`, `ls <store>/*`, `find <store>`: the folder (or a wildcard that could
/// cover its state files) named, with no `-Filter`, `-Include` or `-name` that rules them out.
pub(crate) fn lister_reaches_protected(p: &Protected, words: &[String], cwd: Option<&str>) -> bool {
    let words = forms::split_colon_params(words);
    let Some((name, rest)) = leader_of(&words) else { return false };
    let recursive = matches!(name.as_str(), "find" | "fd") || rest.iter().any(|w| w.to_ascii_lowercase().starts_with("-rec") || w.eq_ignore_ascii_case("-r"));
    rest.iter().any(|w| {
        if w.starts_with('-') {
            return false;
        }
        let path = p.resolve(w, cwd);
        // A folder that holds a protected one is reached too, when the listing goes down into it.
        let above = recursive && !path.is_empty() && is_absolute(&path) && p.protected_dirs().iter().any(|d| d.starts_with(&format!("{path}/")));
        !path.is_empty() && (p.touches_dir(w, cwd) || p.protects(w, cwd) || p.wildcard_removes_protected(&path) || above)
    })
}

/// The command word of a segment (after `sudo`, `env`, assignments and the like) and what follows it.
pub(crate) fn leader_of(words: &[String]) -> Option<(String, &[String])> {
    let mut at = 0;
    while at < words.len() {
        let name = command_name(&words[at]);
        let is_assignment = words[at].contains('=') && !words[at].starts_with('-') && !words[at].contains('/') && !words[at].contains('\\');
        if SKIPPED_LEADERS.contains(&name.as_str()) || is_assignment {
            at += 1;
        } else {
            break;
        }
    }
    let leader = words.get(at)?;
    Some((command_name(leader), &words[at + 1..]))
}

fn base_name(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// Whether copying or moving `sources` to `dest` writes a protected file: either `dest` is one, or
/// it is a folder that would receive a file with the name of one.
pub(crate) fn dest_receives(p: &Protected, dest: &str, sources: &[&String], cwd: Option<&str>) -> bool {
    if p.protects(dest, cwd) {
        return true;
    }
    let folder = dest.trim_end_matches(['/', '\\']);
    // A file copied INTO a folder takes the name of its source; only the folder's place matters here,
    // a locked file name does not (copying the record file somewhere else is a read).
    sources.iter().any(|s| p.protects_by_place(&format!("{folder}/{}", base_name(s)), cwd))
}
