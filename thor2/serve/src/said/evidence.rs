use super::*;

/// Splits a shell command into words the way Bash and PowerShell do for the
/// forms THOR prints: white space separates words except inside single or
/// double quotes, the quotes themselves are dropped (`--project='a b'` is one
/// word `--project=a b`), and a backslash before a space or, outside single
/// quotes, before a quote keeps that character (`a\ b`). Any other backslash is
/// literal, so Windows paths such as `C:\thor2\serve.exe` stay whole. PowerShell
/// (`powershell`) has no backslash escape at all: there a backslash is always literal.
pub(crate) fn shell_words(command: &str, powershell: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some('\''), _) => word.push(c),
            (Some(_), '\\') if !powershell && matches!(chars.peek(), Some('"')) => word.push(chars.next().unwrap()),
            (Some(_), _) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') if !powershell && matches!(chars.peek(), Some(' ' | '"' | '\'')) => {
                word.push(chars.next().unwrap());
                started = true;
            }
            (None, _) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            (None, _) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether a shell command runs THOR's `serve` with the `said` subcommand and
/// `--project <project>` (the program is `serve` or `serve.exe`, bare or at the
/// end of a path; the project may be quoted).
pub fn runs_said(command: &str, project: &str) -> bool {
    runs_said_in(command, project, false)
}

/// `runs_said` for a command of the PowerShell tool (`powershell`) or of Bash.
pub fn runs_said_in(command: &str, project: &str, powershell: bool) -> bool {
    let clean = |t: String| t.trim_matches(|c| c == '&' || c == ';' || c == '|' || c == '(' || c == ')').to_string();
    let tokens: Vec<String> = shell_words(command, powershell).into_iter().map(clean).filter(|t| !t.is_empty()).collect();
    let is_serve = |t: &str| {
        let base = t.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
        base == "serve" || base == "serve.exe"
    };
    let Some(at) = tokens.iter().position(|t| is_serve(t)) else { return false };
    let rest = &tokens[at + 1..];
    if !rest.iter().any(|t| t == "said") {
        return false;
    }
    let named = rest.iter().enumerate().find_map(|(i, t)| match t.strip_prefix("--project=") {
        Some(value) => Some(value.to_string()),
        None if t == "--project" => rest.get(i + 1).cloned(),
        None => None,
    });
    named.is_some_and(|name| crate::project::same_project_name(&name, project))
}

/// Whether `transcript` shows a shell call, made after `started_unix`, that
/// runs the print command for `project`. Lines of helpers never count.
pub fn printed_in_transcript(transcript: &Path, started_unix: i64, project: &str) -> bool {
    let Ok(bytes) = std::fs::read(transcript) else { return false };
    // Only a line that holds a tool call and the word of the command is parsed.
    String::from_utf8_lossy(&bytes).lines().filter(|raw| raw.contains("\"tool_use\"") && raw.contains("said")).any(|raw| {
        let Ok(line) = serde_json::from_str::<serde_json::Value>(raw) else { return false };
        if line.get("type").and_then(|t| t.as_str()) != Some("assistant") || line.get("isSidechain").and_then(|b| b.as_bool()) == Some(true) {
            return false;
        }
        let at = line.get("timestamp").and_then(|t| t.as_str()).and_then(crate::eval_filing::unix_of_timestamp).unwrap_or(0);
        if at < started_unix {
            return false;
        }
        let items = line.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array());
        items.into_iter().flatten().any(|item| {
            let tool = item.get("name").and_then(|n| n.as_str());
            let shell = item.get("type").and_then(|t| t.as_str()) == Some("tool_use") && matches!(tool, Some("Bash") | Some("PowerShell"));
            shell && runs_said_in(item.get("input").and_then(|i| i.get("command")).and_then(|c| c.as_str()).unwrap_or(""), project, tool == Some("PowerShell"))
        })
    })
}

/// When `start` froze a list and the session's own transcript shows the print
/// command run after the start, write that down on the log (once). Returns
/// whether the evidence is on the log afterwards.
pub fn record_print_evidence(store: &mut EventStore, root: Option<&Path>, start: &EvaluationStart) -> bool {
    if start.frozen.said.as_ref().is_none_or(|s| s.total == 0) {
        return true;
    }
    if model::store::said_printed(store, start) {
        return true;
    }
    let Some(file) = crate::attest::main_transcript_of(None, root, &start.frozen.session) else { return false };
    if !printed_in_transcript(&file, start.frozen.started_unix, &start.frozen.project) {
        return false;
    }
    model::store::record_said_printed(store, start).is_ok()
}
