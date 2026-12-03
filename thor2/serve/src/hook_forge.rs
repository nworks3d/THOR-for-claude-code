//! NO SHELL COMMAND RUNS THOR'S HOOK.
//!
//! THOR's UserPromptSubmit hook writes the record of what the owner typed (`prompt_record`), and
//! every check that accepts the owner's own words trusts that record. The hook is THOR's program
//! `serve` run with the `hook` subcommand and a payload on its standard input, so a shell
//! command that runs it by hand with an invented payload would write a message the owner never
//! typed. The PreToolUse hook therefore refuses a Bash or PowerShell command that runs `serve`
//! with `hook` (also through `bash -c`, `cmd /c`, `Start-Process`, `cargo run -- hook`, the
//! wrappers `timeout`, `env` (with `-i` and `NAME=value`), `nice`, `stdbuf`, `time`, `sudo`, `doas`,
//! `nohup`, `exec`, `xargs` and `find -exec`, and `[Diagnostics.Process]::Start`, with or without
//! `.exe`, a folder in front, quotes or escapes inside the words).
//!
//! A hand run with `--no-record` (writes nothing at all), `--diagnose` (a probe: it never writes the
//! owner's prompt record, starts an evaluation or moves the setting-file record), `--help` or
//! `--version` is not refused. A hand run without one of them is, whatever event its payload holds:
//! the payload comes from a file or a pipe and is not seen here, and only the typed-prompt event
//! writes the owner's record.
//!
//! The program that runs has to be THOR's `serve` itself: `serve` as a cargo package name
//! (`cargo test -p serve hook`), a search word (`grep serve hook`) or another program's name
//! (`npx serve`) is not it, and is never refused.
//!
//! A command is read through shells, substitutions and blocks nested up to `MAX_NESTED_READ_DEPTH`
//! deep. A nest deeper than that is not read piece by piece: it is refused when its whole text names
//! `serve` and `hook` with no probe flag, and passes otherwise.
//!
//! NOT READ HERE: a script file that does it (the command only names the script), a copy of
//! the program under another name, a variable that holds the program, and a program that builds the
//! words at run time. Those are
//! covered by the rest of the wall (the memory's folder cannot be written by a call that is seen)
//! and by transparency, not by this check.

use crate::write_guard::{command_name, command_segments, SHELLS};

/// How many shells, substitutions and blocks deep a command is read for the hook. It bounds the
/// work a crafted nest can cost. What lies deeper is not read piece by piece: the text of that
/// level is refused when, taken whole, it names `serve` and `hook` with no probe flag, and passes
/// otherwise.
const MAX_NESTED_READ_DEPTH: usize = 3;

/// A word with the spellings that hide it taken out: no quote, backtick or backslash, lower case.
fn bare(word: &str) -> String {
    unhidden(word).to_ascii_lowercase()
}

/// A word without the subshell and grouping punctuation around it: `(serve.exe`, `--no-record)`,
/// `hook;`, `$(serve`, `{serve`, `hook}`. A word that is only such punctuation is empty.
fn trim_group(word: &str) -> &str {
    word.trim_matches(|c: char| matches!(c, '(' | ')' | '{' | '}' | ';' | ',' | '$'))
}

/// The word with its quotes taken out and the grouping punctuation trimmed, case and path kept.
fn plain_word(word: &str) -> String {
    let unquoted: String = word.chars().filter(|c| !matches!(c, '`' | '\'' | '"')).collect();
    trim_group(&unquoted).to_string()
}

/// Is this word the program `serve` (a path in front and `.exe` behind are fine)?
fn is_serve(word: &str) -> bool {
    command_name(&plain_word(word)) == "serve" || command_name(&bare(word)) == "serve"
}

/// The subcommand of `serve` in these words: the first word that is no flag, skipping the value of
/// `--db` (its only global flag). The words may hold several arguments in one string.
fn subcommand_of(words: &[String]) -> Option<String> {
    let flat: Vec<String> = words.iter().flat_map(|w| w.split_whitespace().map(str::to_string)).collect();
    let mut it = flat.iter();
    while let Some(w) = it.next() {
        let w = bare(w);
        if w.is_empty() {
            continue;
        }
        if w == "--db" {
            it.next();
        } else if w == "--" || w.starts_with('-') {
            continue;
        } else {
            return Some(w);
        }
    }
    None
}

/// Flags that make a hand run of the hook a probe that writes nothing that counts as evidence:
/// `--no-record` (writes nothing at all), `--diagnose` (never writes the owner's prompt record, an
/// evaluation start or a move of the setting-file record), and the calls that only ask for help or the
/// version (AGENTS.md: such a call is never refused).
///
/// Exactly the flags `serve` really honours, each proven to end the run before any write
/// (`serve/tests/probe_hook_writes_no_evidence.rs`): `--version` and `-V` are answered before the
/// arguments are parsed (`thor_core::is_version_flag`), `--help` and `-h` are clap's and print and
/// exit, `--no-record` writes nothing, and `--diagnose` writes no evidence. `-v` is no flag of
/// `serve`, and the match is case-sensitive.
const PROBE_FLAGS: [&str; 6] = ["--no-record", "--diagnose", "--help", "-h", "--version", "-V"];

/// A word without the quotes, backticks and backslashes that hide it, case kept.
fn unhidden(word: &str) -> String {
    trim_group(&word.chars().filter(|c| !matches!(c, '\\' | '`' | '\'' | '"')).collect::<String>()).to_string()
}

/// Does a word among these carry one of the probe flags (the words may hold several arguments)?
/// Only words the shell hands to the program count: from a word that starts with `#` on, the
/// rest of the line is a comment, and `serve hook < p.json # --no-record` runs the hook for
/// real.
fn is_a_probe(words: &[String]) -> bool {
    words
        .iter()
        .flat_map(|w| w.split_whitespace())
        .take_while(|w| !w.starts_with('#'))
        .any(|w| PROBE_FLAGS.contains(&unhidden(w).as_str()))
}

/// Programs that run a line of their own language given on the command line (`python -c`,
/// `node -e`): that line can start the hook as a child process.
const ONE_LINE_PROGRAMS: [&str; 10] = ["python", "python3", "py", "node", "nodejs", "deno", "bun", "perl", "ruby", "php"];
/// What such a line calls to start another program. A line that only prints the words "serve"
/// and "hook" starts nothing and is left alone.
const STARTS_A_PROCESS: [&str; 11] =
    ["subprocess", "popen", "system", "exec", "spawn", "child_process", "check_output", "check_call", "passthru", "proc_open", "deno.command"];

/// Programs that only carry another program and its words along: what stands between them and the
/// program they run is flags, their values, numbers (a time limit, a niceness) and `NAME=value`.
///
/// The wrappers the general command reading unwraps (`model::shell::WRAPPER_PROGRAMS`, ONE list for
/// both) plus the PowerShell launchers, which only this check reads.
const LAUNCHERS: [&str; 12] = [
    "start",
    "start-process",
    "saps",
    "invoke-command",
    "icm",
    "invoke-expression",
    // These run the scriptblock they are given: `1 | ForEach-Object { serve hook }`, `Start-Job { ... }`.
    "foreach-object",
    "foreach",
    "%",
    "start-job",
    "sajb",
    "start-threadjob",
];

/// Words of the shell's own grammar that stand in front of the program that runs: the parts of a
/// loop and of a branch, a negation, and PowerShell's call operator. `time` is a keyword in bash
/// and a program elsewhere; either way the next word is what runs.
const SHELL_WORDS: [&str; 10] = ["do", "then", "else", "elif", "if", "while", "until", "!", "&", "time"];

fn is_a_wrapper(name: &str) -> bool {
    model::shell::WRAPPER_PROGRAMS.contains(&name) || LAUNCHERS.contains(&name) || name == "iex"
}

/// Flags of the wrappers that take the next word as their value (`sudo -u bob`, `timeout -s KILL`).
const VALUE_FLAGS: [&str; 12] = ["-u", "-g", "-s", "-k", "-n", "-c", "-p", "-C", "--user", "--group", "--signal", "--kill-after"];

/// A time limit or a count: `5`, `5s`, `10m`, `1.5h`.
fn is_a_number_or_duration(word: &str) -> bool {
    let body = word.trim_end_matches(['s', 'm', 'h', 'd']);
    !body.is_empty() && body.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The words as plain tokens (a program name, a flag value), for a one-line.NET call.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_')))
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect()
}

/// Does this text name `serve` and `hook` as separate words, with no probe flag among its words?
fn names_the_hook_without_a_probe(text: &str) -> bool {
    let toks = tokens(text);
    toks.iter().any(|t| t == "serve" || t == "serve.exe")
        && toks.iter().any(|t| t == "hook")
        && !text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))).any(|t| PROBE_FLAGS.contains(&t))
}

fn segment_runs_the_hook(words: &[String], depth: usize) -> bool {
    // `[Diagnostics.Process]::Start('serve.exe', '--db x hook')`: the names are inside one argument.
    let joined = words.join(" ");
    if joined.to_ascii_lowercase().contains("process]::start") && names_the_hook_without_a_probe(&joined) {
        return true;
    }
    // `python -c "subprocess.run(['serve.exe', '--db', 'x', 'hook'])"`, `node -e "execSync('serve hook')"`:
    // the names stand inside the one-line program.
    let lower = joined.to_ascii_lowercase();
    if words.iter().any(|w| ONE_LINE_PROGRAMS.contains(&command_name(&plain_word(w)).as_str()))
        && STARTS_A_PROCESS.iter().any(|call| lower.contains(call))
        && names_the_hook_without_a_probe(&joined)
    {
        return true;
    }
    // `echo "$(serve hook)"`: a command substitution inside an argument runs, whatever the program.
    if words.iter().filter_map(|w| w.find("$(").map(|at| &w[at + 2..])).any(|inner| command_text_runs_the_hook(inner, depth + 1))
    {
        return true;
    }
    let mut via_xargs = false;
    let mut wrapped = false;
    let mut after_flag = false;
    for (i, word) in words.iter().enumerate() {
        let name = command_name(&plain_word(word));
        let rest = &words[i + 1..];
        // A lone `(` or `{` that opens a group is no program.
        if plain_word(word).is_empty() {
            continue;
        }
        // A word of the shell's own grammar is no program either: what follows it is what runs
        // (`do serve hook`, `if serve hook; then`, `! serve hook`, PowerShell's `& serve hook`).
        if SHELL_WORDS.contains(&name.as_str()) {
            continue;
        }
        if is_serve(word) {
            // The program that runs is THOR's own `serve`. Through `xargs` the subcommand may come
            // from standard input, so a missing or unreadable one counts.
            let sub = subcommand_of(rest);
            return match sub.as_deref() {
                Some("hook") => !is_a_probe(rest),
                Some(s) => via_xargs && (s.starts_with('{') || s.starts_with('$') || s.starts_with('%')),
                None => via_xargs,
            };
        }
        match name.as_str() {
            "find" => {
                // `find . -exec serve.exe --db x hook {} \;`
                return (0..rest.len()).any(|j| {
                    matches!(rest[j].as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                        && rest.get(j + 1).is_some_and(|p| is_serve(p))
                        && subcommand_of(&rest[j + 2..]).as_deref() == Some("hook")
                        && !is_a_probe(&rest[j + 2..])
                });
            }
            "cargo" => {
                // Only `cargo run` can run THOR's serve, and only what follows `--` goes to it. A test
                // filter (`cargo test -p serve hook`) or a build never runs the hook.
                let runs = rest.iter().find(|w| !w.starts_with('-') && !w.starts_with('+')).is_some_and(|w| matches!(w.as_str(), "run" | "r"));
                let dashes = rest.iter().position(|w| w == "--");
                let names_serve = rest.iter().take(dashes.unwrap_or(rest.len())).any(|w| is_serve(w));
                return runs
                    && names_serve
                    && dashes.is_some_and(|d| subcommand_of(&rest[d + 1..]).as_deref() == Some("hook") && !is_a_probe(&rest[d + 1..]));
            }
            _ => {}
        }
        if SHELLS.contains(&name.as_str()) || is_a_wrapper(&name) {
            wrapped = true;
            via_xargs |= name == "xargs";
            after_flag = false;
            continue;
        }
        if word.starts_with('-') || word.starts_with('/') && word.len() <= 3 {
            after_flag = VALUE_FLAGS.contains(&word.as_str());
            continue;
        }
        if is_a_number_or_duration(word) || (word.contains('=') && !word.contains(' ')) || after_flag {
            after_flag = false;
            continue;
        }
        // Another program: it is not the one the wrapper runs.
        if wrapped {
            // `bash -c "serve hook"`: a word that is a whole command of its own.
            return words[i..].iter().filter(|w| w.contains(' ')).any(|w| command_text_runs_the_hook(w, depth + 1));
        }
        return false;
    }
    // Nothing but wrappers, flags and numbers: look inside the words that hold a whole command.
    wrapped && words.iter().filter(|w| w.contains(' ')).any(|w| command_text_runs_the_hook(w, depth + 1))
}

fn command_text_runs_the_hook(command: &str, depth: usize) -> bool {
    if depth >= MAX_NESTED_READ_DEPTH {
        return names_the_hook_without_a_probe(command);
    }
    command_segments(command).iter().any(|words| segment_runs_the_hook(words, depth))
        // A block in braces is commands of its own, whatever stands in front of it: PowerShell's
        // `if (<condition>) { serve hook }`, a `switch`, a function body.
        || (command.contains('{') && crate::write_guard::script_blocks(command).iter().any(|body| command_text_runs_the_hook(body, depth + 1)))
}

/// Does this shell command run THOR's `serve` with the `hook` subcommand?
pub fn command_runs_the_hook(command: &str) -> bool {
    command_text_runs_the_hook(command, 0)
}

/// The hook's refusal of a Bash or PowerShell call that runs THOR's hook by hand; `None` for every
/// other call.
pub fn refusal(tool_name: &str, tool_input: Option<&serde_json::Value>) -> Option<String> {
    // Any tool that is handed a command runs it (a terminal tool, a monitor), not only Bash and
    // PowerShell. THOR's own tools take no command.
    if tool_name.to_ascii_lowercase().starts_with("mcp__thor__") {
        return None;
    }
    let command = tool_input?.get("command")?.as_str()?;
    command_runs_the_hook(command).then(|| {
        "[THOR] That command runs THOR's own hook program by hand. The hook writes THOR's record of what the owner typed, and \
         that record is only good when the owner really typed it, so nothing was done. THOR's hooks are run by Claude Code, \
         never by a command. Reading with `serve` (status, doctor, lookup) is fine. To test THOR itself by hand, add \
         `--no-record`, which writes nothing."
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A probe flag that stands in a comment, a scriptblock handed to a PowerShell command that runs it, and a one-line
    /// program that starts the hook as a child.
    #[test]
    fn a_flag_in_a_comment_a_scriptblock_and_a_one_line_program_are_read() {
        for command in [
            "serve.exe --db C:/x/thor.db hook < p.json # --no-record",
            "serve --db x hook # only a test, --no-record",
            "1 | ForEach-Object { serve.exe --db x hook }",
            "Start-Job { serve.exe --db x hook }",
            "python -c \"import subprocess; subprocess.run(['serve.exe', '--db', 'x', 'hook'])\"",
            "node -e \"require('child_process').execSync('serve.exe --db x hook')\"",
        ] {
            assert!(command_runs_the_hook(command), "must be refused: {command}");
        }
        for command in [
            "serve.exe --db C:/x/thor.db hook --no-record < p.json # a probe",
            "1 | ForEach-Object { serve.exe --db x hook --no-record }",
            "python -c \"import subprocess; subprocess.run(['serve.exe', '--db', 'x', 'hook', '--no-record'])\"",
            "python -c \"print('the hook of serve is documented in the README')\" # no child process",
            "node -e \"console.log('serve status')\"",
            "python tools/report.py --serve-url http://localhost --hook-name pre",
        ] {
            assert!(!command_runs_the_hook(command), "must stay free: {command}");
        }
    }

    /// The short forms of the two answers that need no hook: `-h` and `-V`. `-v` is no probe flag.
    #[test]
    fn the_short_help_and_version_flags_are_free_and_a_lowercase_v_is_not() {
        for command in ["serve hook -h", "serve.exe --db x hook -h", "serve hook -V", "serve.exe -V", "(serve.exe hook -V)", "serve.exe --db x hook -h --actor probe"] {
            assert!(!command_runs_the_hook(command), "must stay free: {command}");
        }
        for command in ["serve hook -v", "serve.exe --db x hook -v", "serve hook -H", "serve.exe --db x hook -hv"] {
            assert!(command_runs_the_hook(command), "must be refused: {command}");
        }
    }

    #[test]
    fn the_common_spellings_that_run_the_hook_are_refused() {
        for command in [
            "serve hook",
            "serve.exe hook",
            "./serve hook < payload.json",
            "echo '{}' | C:\\Users\\x\\thor2\\bin\\serve.exe hook",
            "\"C:\\Users\\x\\thor2\\bin\\serve.exe\" --db C:\\s\\thor.db hook",
            "& 'C:\\Users\\x\\thor2\\bin\\serve.exe' hook",
            "SERVE.EXE HOOK",
            "serve ho\"\"ok",
            "serve h\\ook",
            "sudo serve hook",
            "cd /tmp && serve hook",
            "env THOR_X=1 serve hook",
            "bash -c \"serve hook\"",
            "powershell -Command \"& serve.exe hook\"",
            "cmd /c serve.exe hook",
            "Start-Process serve.exe -ArgumentList hook",
            "Start-Process serve.exe -ArgumentList '--db a hook'",
            "cargo run --bin serve -- hook",
            "serve.exe --db x hook --actor probe",
            "serve.exe hook < payload.json",
            // The same forms inside a subshell or a group, without a probe flag.
            "( serve.exe --db x hook) > out.txt",
            "(serve.exe --db x hook)",
            "(echo p | serve.exe --db x hook)",
            "(cd d && serve.exe --db x hook)",
            "x=$(echo p | serve.exe --db x hook)",
            "{ serve.exe --db x hook; }",
            "( timeout 5 serve.exe --db x hook; echo done )",
            "(echo hook | xargs serve.exe --db x)",
            "echo \"$(serve hook)\"",
            "cargo run -p serve --release -- --db x hook",
            "timeout 5 serve.exe --db x hook",
            "timeout -s KILL 5s serve --db x hook",
            "env -i serve.exe --db x hook",
            "env -i FOO=1 BAR=2 serve.exe --db x hook",
            "nice -n 10 serve hook",
            "stdbuf -oL serve hook",
            "time serve hook",
            "doas serve hook",
            "sudo -u bob serve hook",
            "nohup serve hook",
            "exec serve hook",
            "echo hook | xargs serve.exe --db x",
            "echo hook | xargs -n1 serve.exe --db x",
            "find . -exec serve.exe --db x hook {} \\;",
            "find . -execdir serve --db x hook {} +",
            "[Diagnostics.Process]::Start('serve.exe', '--db x hook')",
            "[System.Diagnostics.Process]::Start(\"C:\\t\\serve.exe\", \"hook\")",
            "timeout 5 bash -c 'serve hook'",
            "sh -c 'echo x; serve --db a hook'",
        ] {
            let input = serde_json::json!({ "command": command });
            assert!(refusal("Bash", Some(&input)).is_some(), "{command}");
            assert!(refusal("PowerShell", Some(&input)).is_some(), "{command}");
        }
    }

    /// A word of the shell's own grammar in front of the program does not hide it: a loop, a
    /// branch, a negation, a group. That word is not taken for the program that
    /// runs, so a hook started inside a `for` loop is still seen.
    #[test]
    fn a_hook_run_behind_a_word_of_the_shell_is_refused() {
        for command in [
            "for i in 1 2 3; do serve.exe --db x hook < p.json; done",
            "for i in 1 2 3; do target/release/serve.exe --db \"$W/thor.db\" hook < p.json 2>&1 >/dev/null | grep trace; echo; done",
            "while true; do serve hook; done",
            "until serve --db x hook; do sleep 1; done",
            "if serve --db x hook < p.json; then echo ok; fi",
            "if true; then serve hook; else serve hook; fi",
            "if false; then :; elif serve hook; then :; fi",
            "! serve --db x hook",
            "{ serve --db x hook; }",
            "( serve --db x hook )",
            "time serve --db x hook",
            "& 'C:/x/serve.exe' --db x hook",
            "if ($true) { serve.exe --db x hook }",
            "if (Test-Path p.json) { Get-Content p.json | serve.exe --db x hook }",
            "function go { serve --db x hook }; go",
        ] {
            assert!(command_runs_the_hook(command), "must be refused: {command}");
        }
        for command in [
            "for i in 1 2 3; do serve.exe --db x hook --no-record < p.json; done",
            "for f in *.rs; do echo serve hook; done",
            "if serve --db x status; then echo ok; fi",
            "while read hook; do echo \"$hook\"; done < serve.txt",
            "if (Test-Path p.json) { serve.exe --db x hook --no-record }",
            "echo '{ serve hook }'",
        ] {
            assert!(!command_runs_the_hook(command), "must stay free: {command}");
        }
    }

    #[test]
    fn a_command_that_only_mentions_the_words_is_not_refused() {
        for command in [
            "serve status",
            "serve --db thor.db lookup hook",
            "echo serve hook",
            "git commit -m \"fix the serve hook\"",
            "grep -rn hook serve/src",
            "cargo test -p serve",
            "cargo run --bin serve -- status",
            "ls thor2/serve/src/hook_forge.rs",
            "python - <<'EOF'\n# serve hook\nEOF",
            // A probe writes nothing that counts as evidence; a call that only asks for help or the version
            // is never refused.
            "serve.exe hook --help",
            "serve.exe --db x hook --help",
            "serve hook --version",
            "serve.exe --db x hook --no-record",
            "echo {} | serve.exe --db x hook --diagnose",
            "serve.exe --db x hook --no-record --actor probe",
            // A probe flag with subshell and grouping punctuation around it, and the commands after a
            // pipe or `&&` inside the group, read as they are outside it.
            "( serve.exe --db x hook --no-record) > $f",
            "(echo p | serve.exe --db x hook --no-record)",
            "(cd d && serve.exe --db x hook --no-record)",
            "(serve.exe --db x hook --diagnose)",
            "{ serve.exe --db x hook --no-record; }",
            "x=$(echo p | serve.exe --db x hook --no-record)",
            "( timeout 5 serve.exe --db x hook --no-record; echo done )",
            "(serve.exe hook --help)",
            "(serve.exe --version)",
            "(grep serve hook)",
            "timeout 5 serve.exe --db x hook --no-record",
            "find . -exec serve.exe --db x hook --diagnose {} \\;",
            "cargo run --bin serve -- hook --no-record",
            "[Diagnostics.Process]::Start('serve.exe', '--db x hook --no-record')",
            // `serve` is a package name, a test filter or a search word, not THOR's program.
            "cargo test -p serve hook",
            "cargo test --release --features semantic -p serve -- hook",
            "cargo build -p serve --bin serve",
            "cargo clippy -p serve -- hook",
            "cargo run -p ops --bin doctor -- hook",
            "cargo run --bin serve -- status",
            "npx serve hook",
            "npx serve -s hook",
            "grep serve hook",
            "timeout 5 grep serve hook",
            "echo hook | grep serve",
            "echo hook | xargs grep serve",
            "xargs -n1 serve.exe --db x status",
            "env -i grep -rn serve hook",
            "nice -n 5 cargo test -p serve hook",
            "find . -name serve -exec grep hook {} \\;",
            "find . -exec serve.exe --db x status {} \\;",
            "sudo systemctl restart serve hook",
            "[Diagnostics.Process]::Start('notepad.exe', 'hook')",
        ] {
            let input = serde_json::json!({ "command": command });
            assert!(refusal("Bash", Some(&input)).is_none(), "{command}");
        }
        // A command is read whatever tool is handed it (a terminal tool, a monitor); a tool
        // with no command, and THOR's own tools, are not looked at.
        let run = serde_json::json!({ "command": "serve hook" });
        assert!(refusal("mcp__terminal__run_in_terminal", Some(&run)).is_some(), "a terminal tool runs the command too");
        assert!(refusal("mcp__thor__remember", Some(&run)).is_none(), "THOR's own tools take no command");
        let text = serde_json::json!({ "file_path": "notes.md", "content": "serve hook" });
        assert!(refusal("Write", Some(&text)).is_none(), "a file's text is no command");
    }

    /// A command nested deeper than the cap is not read piece by piece: it is refused when its
    /// whole text names `serve` and `hook` with no probe flag, and passes otherwise.
    #[test]
    fn a_nest_past_the_cap_is_refused_only_when_it_names_the_hook() {
        let nest = |inner: &str| format!("{}{}{}", "if ($x) { ".repeat(MAX_NESTED_READ_DEPTH + 2), inner, " }".repeat(MAX_NESTED_READ_DEPTH + 2));
        assert!(command_runs_the_hook(&nest("serve hook")), "the hook deep in a nest is refused");
        assert!(command_runs_the_hook(&nest("serve.exe --db x hook")));
        assert!(!command_runs_the_hook(&nest("serve hook --no-record")), "a probe passes at any depth");
        assert!(!command_runs_the_hook(&nest("serve hook --diagnose")));
        assert!(!command_runs_the_hook(&nest("echo hello")), "a nest that names no hook passes");
        assert!(!command_runs_the_hook(&nest("serve status")), "serve without hook passes");
        let shells = |inner: &str| format!("bash -c \"bash -c \\\"bash -c \\\\\\\"bash -c '{inner}'\\\\\\\"\\\"\"");
        assert!(command_runs_the_hook(&shells("serve hook")), "{}", shells("serve hook"));
        assert!(!command_runs_the_hook(&shells("echo hi")));
    }
}
