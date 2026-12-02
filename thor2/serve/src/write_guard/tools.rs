//! The special forms: .NET and PowerShell method calls, sed scripts and git.

use super::*;

/// Whether every call of the.NET method `method` (one of `DOTNET_WRITES`, lower case) in `text`
/// only READS the protected file it names. Two do: `[IO.File]::OpenRead(...)` and `OpenText(...)`
/// open a file for reading, and `[IO.File]::Copy(<from>, <to>)` changes only `<to>`, so a copy
/// of the memory to another folder is a read. Neither is a write: copying a protected file elsewhere stays free.
pub(crate) fn dotnet_call_only_reads(p: &Protected, method: &str, text: &str, cwd: Option<&str>) -> bool {
    let lower = text.to_ascii_lowercase();
    match method {
        "io.file]::open" => lower.match_indices(method).all(|(at, m)| {
            let after = &lower[at + m.len()..];
            after.starts_with("read") || after.starts_with("text")
        }),
        "io.file]::copy" => lower.match_indices(method).all(|(at, m)| {
            let Some(open) = text[at + m.len()..].find('(') else { return false };
            let parts = call_arguments(&text[at + m.len() + open + 1..]);
            // Only a call whose destination is read and is no protected file is a read.
            parts.len() >= 2 && is_a_plain_path_elsewhere(p, &parts[1], cwd)
        }),
        _ => false,
    }
}

/// Whether a statement of `command` calls a writing METHOD on a protected file:
/// `(Get-Item <file>).Delete()`, `[IO.FileInfo]::new(<file>).MoveTo(<to>)`, and
/// `<object>.CopyTo(<to>)` when `<to>` is a protected file or, with a protected file as the
/// object, cannot be read. A copy of a protected file to another folder stays free.
/// An object kept in a variable or handed through a pipe is read as well (`$f = Get-Item <file>; $f.Delete()`,
/// `Get-Item <file> | ForEach-Object { $_.Delete() }`): the statement that names the file is paired with the call.
pub(crate) fn method_call_writes_protected(p: &Protected, command: &str, cwd: Option<&str>) -> bool {
    let lower = command.to_ascii_lowercase();
    if !lower.contains('.') || !lower.contains('(') {
        return false;
    }
    // What stands before the call in its own statement: the object the method is called on.
    let object_at = |at: usize| {
        let start = command[..at].rfind(['\n', ';', '|', '&']).map_or(0, |i| i + 1);
        &command[start..at]
    };
    let names_protected = |text: &str| {
        let folded = text.to_ascii_lowercase();
        p.names_any(text) || (p.mentions_a_locked_file(&folded) && p.mention_in_lock_folder(&folded, cwd))
    };
    for method in DOTNET_METHOD_WRITES {
        if lower.match_indices(method).any(|(at, _)| names_protected(object_at(at))) {
            return true;
        }
    }
    if lower.match_indices(".copyto(").any(|(at, m)| {
        let parts = call_arguments(&command[at + m.len()..]);
        let to = parts.first().map(|t| t.trim()).unwrap_or("");
        p.protects(to, cwd) || (names_protected(object_at(at)) && !is_a_plain_path_elsewhere(p, to, cwd))
    }) {
        return true;
    }
    // The object kept in a variable (`$f = Get-Item <file>; $f.Delete()`) or handed through a pipe
    // (`Get-Item <file> | ForEach-Object { $_.Delete() }`): its statement names the file, the call
    // that writes does not.
    let statements = split_statements(command);
    let held: Vec<String> = statements.iter().filter_map(|s| variable_holding_a_file(s, &names_protected)).collect();
    let calls_on = |holder: &str, text: &str| {
        let writes = DOTNET_METHOD_WRITES.iter().any(|m| text.contains(&format!("{holder}{m}")));
        let copies = text.match_indices(&format!("{holder}.copyto(")).any(|(at, m)| {
            let parts = call_arguments(&text[at + m.len()..]);
            !is_a_plain_path_elsewhere(p, parts.first().map(|t| t.trim()).unwrap_or(""), cwd)
        });
        writes || copies
    };
    if held.iter().any(|name| calls_on(&format!("${name}"), &lower)) {
        return true;
    }
    statements.iter().any(|s| {
        let low = s.to_ascii_lowercase();
        let Some((first, after)) = low.split_once('|') else { return false };
        let head = first.split_whitespace().next().unwrap_or("");
        matches!(head, "get-item" | "gi" | "get-childitem" | "gci" | "dir" | "ls")
            && names_protected(first)
            && (calls_on("$_", after) || calls_on("$psitem", after))
    })
}

/// The statements of a PowerShell text: cut at a newline or a `;` that stands outside every brace.
fn split_statements(command: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, c) in command.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '\n' | ';' if depth == 0 => {
                parts.push(&command[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&command[start..]);
    parts
}

/// The name (lower case, no `$`) of the variable a statement `$f = Get-Item <file>` (also `gi`,
/// `[IO.FileInfo]::new(<file>)`) fills with a protected file.
fn variable_holding_a_file(statement: &str, names_protected: &dyn Fn(&str) -> bool) -> Option<String> {
    let s = statement.trim().strip_prefix('$')?;
    let (name, value) = s.split_once('=')?;
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let value = value.trim().trim_start_matches('(').trim_start();
    let low = value.to_ascii_lowercase();
    let makes_a_file = ["get-item ", "gi ", "[io.fileinfo]::new(", "[system.io.fileinfo]::new(", "new-object io.fileinfo", "new-object system.io.fileinfo"]
        .iter()
        .any(|m| low.starts_with(m));
    (makes_a_file && names_protected(value)).then_some(name)
}

/// The arguments of a method call, from right after its opening bracket to its closing one, as
/// they were written, without their quotes.
fn call_arguments(after_the_bracket: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut part = String::new();
    let mut quote: Option<char> = None;
    for c in after_the_bracket.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => part.push(c),
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == ',' => parts.push(std::mem::take(&mut part)),
            None if c == ')' => break,
            None => part.push(c),
        }
    }
    parts.push(part);
    parts
}

/// Whether a written destination can be read (no variable in it) and is no protected file.
fn is_a_plain_path_elsewhere(p: &Protected, written: &str, cwd: Option<&str>) -> bool {
    let written = written.trim();
    !written.is_empty() && !written.contains('$') && !p.protects(written, cwd)
}

/// The `w` command of a `sed` script, which writes a file: `sed -n 'w <protected>'`,
/// `sed 's/a/b/w <protected>'`, `sed '1w <protected>'`.
pub(crate) fn sed_script_writes_protected(p: &Protected, script: &str, cwd: Option<&str>) -> bool {
    let chars: Vec<char> = script.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !matches!(c, 'w' | 'W') {
            continue;
        }
        let before_ok = i == 0 || matches!(chars[i - 1], '/' | ';' | '{' | '}' | ' ' | '\n' | '$' | '!' | ',') || chars[i - 1].is_ascii_digit();
        if !before_ok {
            continue;
        }
        let target: String = chars[i + 1..].iter().collect::<String>().lines().next().unwrap_or("").trim().to_string();
        if !target.is_empty() && p.protects(&target, cwd) {
            return true;
        }
    }
    false
}

/// A `git` command that writes a protected file: the older `checkout --` and `restore` forms, an
/// output file (`git archive -o`, `git diff --output`), a clone or a checkout-index into a
/// protected folder, and a command that rewrites the working tree of a protected folder
/// (`git -C <store> reset --hard`, `git -C <store> clean -fd`).
pub(crate) fn git_writes_protected(p: &Protected, rest: &[String], positionals: &[&String], cwd: Option<&str>) -> bool {
    // The subcommand is the first word that is not a global option or the value of one.
    let mut sub: Option<(usize, String)> = None;
    let mut dirs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let w = rest[i].as_str();
        match w {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" => {
                if matches!(w, "-C" | "--git-dir" | "--work-tree") {
                    if let Some(v) = rest.get(i + 1) {
                        dirs.push(v.clone());
                    }
                }
                i += 2;
            }
            _ if w.starts_with("--git-dir=") || w.starts_with("--work-tree=") => {
                dirs.push(w.split_once('=').map(|(_, v)| v.to_string()).unwrap_or_default());
                i += 1;
            }
            _ if w.starts_with('-') => i += 1,
            _ => {
                sub = Some((i, w.to_ascii_lowercase()));
                break;
            }
        }
    }
    let Some((at, sub)) = sub else { return false };
    let args = &rest[at + 1..];
    let value_of = |names: &[&str]| -> Vec<String> {
        let mut found = Vec::new();
        for (j, w) in args.iter().enumerate() {
            for n in names {
                if let Some(v) = w.strip_prefix(&format!("{n}=")) {
                    found.push(v.to_string());
                } else if w == n {
                    if let Some(next) = args.get(j + 1) {
                        found.push(next.clone());
                    }
                }
            }
        }
        found
    };
    match sub.as_str() {
        // `git checkout <rev> <file>` and `git checkout -f <file>` overwrite the file as well as `--`.
        "checkout" => {
            if args.iter().filter(|w| !w.starts_with('-') || w.as_str() == "--").any(|w| p.protects(w, cwd)) {
                return true;
            }
        }
        "restore" => {
            if positionals.iter().skip(1).any(|w| p.protects(w, cwd)) {
                return true;
            }
        }
        "archive" | "diff" | "log" | "show" | "format-patch" => {
            if value_of(&["--output", "-o"]).iter().any(|v| p.protects(v, cwd) || p.receives_tree(v, cwd)) {
                return true;
            }
        }
        "clone" => {
            let operands: Vec<&String> = args.iter().filter(|w| !w.starts_with('-')).collect();
            if operands.len() >= 2 && operands.last().is_some_and(|d| p.touches_dir(d, cwd)) {
                return true;
            }
        }
        "rm" | "mv" => {
            if args.iter().filter(|w| !w.starts_with('-')).any(|w| p.removal_protects(w, cwd)) {
                return true;
            }
        }
        "bundle" if args.first().is_some_and(|w| w == "create") => {
            if args.iter().skip(1).find(|w| !w.starts_with('-')).is_some_and(|f| p.protects(f, cwd)) {
                return true;
            }
        }
        "config" => {
            let reads = args.iter().any(|w| matches!(w.as_str(), "--get" | "--get-all" | "--get-regexp" | "-l" | "--list" | "--get-urlmatch" | "--show-origin"));
            if !reads && value_of(&["--file", "-f"]).iter().any(|v| p.protects(v, cwd)) {
                return true;
            }
        }
        "checkout-index" => {
            if args.iter().filter(|w| !w.starts_with('-')).any(|w| p.protects(w, cwd)) {
                return true;
            }
            if value_of(&["--prefix"]).iter().any(|v| p.touches_dir(v, cwd)) {
                return true;
            }
        }
        _ => {}
    }
    const REWRITES_THE_TREE: [&str; 16] =
        ["reset", "clean", "checkout", "restore", "switch", "stash", "merge", "rebase", "pull", "apply", "am", "cherry-pick", "revert", "rm", "mv", "checkout-index"];
    if REWRITES_THE_TREE.contains(&sub.as_str()) {
        let targets: Vec<String> = if dirs.is_empty() { cwd.map(str::to_string).into_iter().collect() } else { dirs };
        return targets.iter().any(|d| p.touches_dir(d, cwd));
    }
    false
}

/// The word `install` as the Unix copy command: written bare, with none of the installer's own flags.
pub(crate) fn is_the_unix_install(raw: &str, rest: &[String]) -> bool {
    command_name(raw) == "install" && !rest.iter().any(|w| INSTALLER_FLAGS.iter().any(|f| w.starts_with(f)))
}
