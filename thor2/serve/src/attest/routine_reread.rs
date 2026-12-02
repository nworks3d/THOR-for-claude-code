//! Whether the evaluation routine file changed after the session read it.

use super::*;

// ------------------------------------------- a routine changed since read

/// THE ROUTINE CHANGED SINCE IT WAS READ: a
/// session read the evaluation routine once, the routine was rewritten an
/// hour later, and every Stop after that said "read... and do what it says"
/// without saying the file had changed - the session went on by the old text.
///
/// `command_file` is the routine the Stop names; every absolute path to an
/// existing `.md` file its text names is a routine too (a machine whose
/// `thor-eval.md` says "read <home>/.claude/commands/t-eval.md"). For each one
/// read before in `transcript` (a Read of the file, the skill or slash command
/// of its name) whose file changed after that last read, one line says so.
/// Never read at all: nothing to say - the ask says to read it anyway.
pub fn routine_reread_lines(command_file: &Path, transcript: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(command_file) else { return Vec::new() };
    let mut files = vec![command_file.to_path_buf()];
    for token in text.split_whitespace() {
        let token = token.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | '(' | ')' | ',' | ';' | ':' | '.' | '<' | '>'));
        let path = PathBuf::from(token);
        if token.to_ascii_lowercase().ends_with(".md") && path.is_absolute() && path.is_file() && !files.contains(&path) {
            files.push(path);
        }
    }
    let reads = routine_reads(transcript);
    let mut out = Vec::new();
    for file in files {
        let Some(changed) = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
        else {
            continue;
        };
        let folded = fold_path(&file.to_string_lossy());
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let last = reads.iter().filter(|(key, _)| *key == folded || *key == format!("name:{stem}")).map(|(_, at)| *at).max();
        let Some(read_at) = last else { continue };
        if changed > read_at + 2 {
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("the routine");
            out.push(format!(
                "[THOR] {name} changed since you last read it (read {}, changed {}) - read it again before you go on: the \
                 steps you remember may not be the ones in that file now.",
                crate::time::iso8601_from_unix(read_at),
                crate::time::iso8601_from_unix(changed)
            ));
        }
    }
    out
}

/// A path as compared here: forward slashes, lowercase.
fn fold_path(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

/// Every read of a routine in `transcript`, with when: a Read tool call
/// (its folded file path), a Skill call or a typed slash command
/// (`name:<its name>`).
fn routine_reads(transcript: &Path) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let tail = tail_lines(transcript);
    for line in tail.lines() {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(at) = v.get("timestamp").and_then(|t| t.as_str()).and_then(crate::eval_filing::unix_of_timestamp) else {
            continue;
        };
        let content = v.get("message").and_then(|m| m.get("content"));
        match v.get("type").and_then(|t| t.as_str()) {
            Some("assistant") => {
                for block in content.and_then(|c| c.as_array()).into_iter().flatten() {
                    if block.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                        continue;
                    }
                    let input = block.get("input");
                    match block.get("name").and_then(|n| n.as_str()) {
                        Some("Read") => {
                            if let Some(path) = input.and_then(|i| i.get("file_path")).and_then(|p| p.as_str()) {
                                out.push((fold_path(path), at));
                            }
                        }
                        Some("Skill") => {
                            if let Some(skill) = input.and_then(|i| i.get("skill")).and_then(|s| s.as_str()) {
                                let name = skill.rsplit(':').next().unwrap_or(skill).trim_start_matches('/').to_ascii_lowercase();
                                out.push((format!("name:{name}"), at));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                let text = match content {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(blocks)) => {
                        blocks.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n")
                    }
                    _ => continue,
                };
                if let Some(rest) = text.split("<command-name>").nth(1) {
                    let name = rest.split("</command-name>").next().unwrap_or("").trim().trim_start_matches('/');
                    if !name.is_empty() {
                        out.push((format!("name:{}", name.to_ascii_lowercase()), at));
                    }
                }
            }
            _ => {}
        }
    }
    out
}
