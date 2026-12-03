//! Judging a whole command: its substitutions, heredocs and script blocks, and each segment it holds.

use super::*;

pub(crate) fn command_writes_protected(p: &Protected, command: &str, cwd: Option<&str>, depth: usize) -> bool {
    // Only a nested program reaches this deep, and what lies below the cap is not read.
    if depth > MAX_NESTING_DEPTH {
        return true;
    }
    // A line continuation (backslash or backtick, then a new line) is nothing: `echo x >\<new line>file`.
    let joined = command.replace("\\\r\n", "").replace("\\\n", "").replace("`\r\n", "").replace("`\n", "");
    // The text of a heredoc that is only data (`cat > notes.txt <<EOF`) is no command.
    let joined = without_data_heredocs(&joined);
    let command = joined.as_str();
    if method_call_writes_protected(p, command, cwd) {
        return true;
    }
    // A command substitution `$(...)` and a process substitution `<(...)` are commands of their
    // own, wherever they stand: in an assignment, as an argument, inside double quotes. Every
    // body is read once, the nested ones included, so a body is judged without looking for
    // substitutions in it again: reading them again at every level made a crafted nest cost
    // the number of bodies to the fourth power.
    let nested = SUBSTITUTIONS_ARE_READ.with(|read| read.get());
    if !nested && command.contains('(') {
        SUBSTITUTIONS_ARE_READ.with(|read| read.set(true));
        let writes = substitutions(command).iter().any(|inner| command_writes_protected(p, inner, cwd, depth + 1));
        SUBSTITUTIONS_ARE_READ.with(|read| read.set(false));
        if writes {
            return true;
        }
    }
    let mut segment: Vec<String> = Vec::new();
    let mut redirected = false;
    // Each command: its words, the files it redirects into, and whether it pipes into the next.
    let mut segments: Vec<(Vec<String>, Vec<String>, bool)> = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    // Whether each segment began right after a `(`: `Remove-Item (Get-ChildItem <folder>)`.
    let mut opens: Vec<bool> = Vec::new();
    let mut began_open = false;
    // A PowerShell scriptblock or a shell group is commands too: `& { Add-Content <file> x }`.
    if command.contains('{') && script_blocks(command).iter().any(|b| command_writes_protected(p, b, cwd, depth + 1)) {
        return true;
    }
    // `Add-Type -TypeDefinition '<C#>'`: the type's text is a program that may write a file.
    if (command.to_ascii_lowercase().contains("add-type") || command.to_ascii_lowercase().contains("downloadfile")) && interp::writes_protected(p, "add-type", command, cwd, depth) {
        return true;
    }
    for tok in tokenize_with(command, true) {
        match tok {
            Tok::Word(w) => {
                if redirected {
                    targets.push(w);
                    redirected = false;
                } else {
                    segment.push(w);
                }
            }
            Tok::Redirect => redirected = true,
            Tok::Border(pipe) => {
                segments.push((std::mem::take(&mut segment), std::mem::take(&mut targets), pipe));
                opens.push(std::mem::replace(&mut began_open, false));
                redirected = false;
            }
            Tok::Open => {
                segments.push((std::mem::take(&mut segment), std::mem::take(&mut targets), false));
                opens.push(std::mem::replace(&mut began_open, true));
                redirected = false;
            }
        }
    }
    segments.push((segment, targets, false));
    opens.push(began_open);
    // The folder the command works in moves with every `cd`, so a relative path after it is read
    // against the right folder.
    let mut here: Option<String> = cwd.map(str::to_string);
    for (at, (words, redirects, _)) in segments.iter().enumerate() {
        if redirects.iter().any(|t| p.protects(t, here.as_deref())) {
            return true;
        }
        if segment_writes_protected(p, words, here.as_deref(), depth, command) {
            return true;
        }
        if segments[at].2 && feeds_a_shell(words, segments.get(at + 1).map(|s| &s.0[..])) {
            // `printf 'rm <file>' | sh`: what is printed is a command the shell then runs.
            let text = if words.len() == 1 { words[0].clone() } else { leader_of(words).map(|(_, rest)| rest.join(" ")).unwrap_or_default() };
            let text = text.replace("\\n", "\n");
            if command_writes_protected(p, &text, here.as_deref(), depth + 1) {
                return true;
            }
        }
        if at > 0 && segments[at - 1].2 && consumes_a_listing(words) && lists_protected(p, &segments, at, here.as_deref()) {
            return true;
        }
        // `Remove-Item (Get-ChildItem <folder>)`: the listing in the brackets is what is removed.
        if opens.get(at + 1).copied().unwrap_or(false) && consumes_a_listing(words) && segments.get(at + 1).is_some_and(|next| lister_reaches_protected(p, &next.0, here.as_deref())) {
            return true;
        }
        // `echo <file> | xargs rm`: xargs puts what it reads at the end of the command it runs.
        if at > 0 && segments[at - 1].2 {
            if let (Some((printer, literal)), Some((runner, inner))) = (leader_of(&segments[at - 1].0), leader_of(words)) {
                if runner == "xargs" && matches!(printer.as_str(), "echo" | "printf" | "write-output") {
                    let leader_at = words.len() - inner.len() - 1;
                    let i = model::shell::skip_wrapper("xargs", words, leader_at);
                    if i < words.len() {
                        let mut synthetic: Vec<String> = words[i..].to_vec();
                        synthetic.extend(literal.iter().cloned());
                        if segment_writes_protected(p, &synthetic, here.as_deref(), depth + 1, command) {
                            return true;
                        }
                    }
                }
            }
        }
        if let Some((name, rest)) = leader_of(words) {
            // `cmd /c cd /d <folder> & ...` moves the folder of what follows it on the line.
            let quoted_inner: Vec<String>;
            let (name, rest) = match (name.as_str(), rest.iter().position(|w| matches!(w.to_ascii_lowercase().as_str(), "/c" | "/k"))) {
                ("cmd", Some(i)) => {
                    // `cmd /c "cd /d x"`: the quoted program is one word; read it as words.
                    quoted_inner = rest[i + 1..].iter().flat_map(|w| w.split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect();
                    leader_of(&quoted_inner).unwrap_or((name, rest))
                }
                _ => (name, rest),
            };
            if MOVERS_OF_THE_WORKING_FOLDER.contains(&name.as_str()) {
                let target = rest.iter().find(|w| !w.starts_with('-') && !(w.starts_with('/') && w.len() <= 3));
                // A bare `cd` and `cd ~` go to the home folder.
                let home_move = matches!(name.as_str(), "cd" | "chdir" | "set-location" | "sl") && target.is_none_or(|t| t == "~");
                if home_move {
                    if let Some((_, home)) = p.vars.iter().find(|(n, _)| n == "userprofile" || n == "home") {
                        here = Some(home.clone());
                    }
                } else if let Some(target) = target.filter(|t| !t.starts_with('$') && !t.starts_with('%')) {
                    let moved = p.resolve(target, here.as_deref());
                    if is_absolute(&moved) {
                        here = Some(moved);
                    }
                }
            }
        }
    }
    false
}

/// The commands inside every `$( ... )`, `<( ... )` and `>( ... )` of `command`, nested ones
/// included, as texts of their own. A shell runs them wherever they stand, also inside double
/// quotes; inside single quotes they are plain text. The word tokenizer keeps `$(` glued to the
/// word around it, so `x=$(echo {} >> <file>)` and `echo "$(rm <file>)"` must be read as a
/// write.
///
/// Bounded, and never by calling itself: a crafted nest of thousands of `$(` must cost a moment
/// and can never crash the hook. At most `SUBSTITUTIONS_READ` bodies are read, nested at most
/// `SUBSTITUTION_LEVELS` deep; what lies beyond is read by the levels that are.
///
/// This is not `model::shell`'s lexer on purpose: that one reads a command into parsed segments
/// (words, redirects, unit text), while this guard judges each body as TEXT of its own with its
/// own tokenizer (`command_writes_protected` runs again on it), and needs bodies the lexer never
/// hands out as text. `without_data_heredocs` differs the same way: it hands back the command
/// text with the data-only heredoc bodies cut out and an `xargs` heredoc rewritten as a pipe,
/// where the lexer attaches a body to the command that declared it.
fn substitutions(command: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut waiting: Vec<(String, usize)> = vec![(command.to_string(), 0)];
    while let Some((text, level)) = waiting.pop() {
        for inner in outer_substitutions(&text) {
            if found.len() >= SUBSTITUTIONS_READ {
                return found;
            }
            if level + 1 < SUBSTITUTION_LEVELS && inner.contains('(') {
                waiting.push((inner.clone(), level + 1));
            }
            found.push(inner);
        }
    }
    found
}

/// How many substitution bodies one command is read for, and how deep they may nest.
const SUBSTITUTIONS_READ: usize = 64;
const SUBSTITUTION_LEVELS: usize = 12;

thread_local! {
    /// Set while the bodies of a command's substitutions are being judged: they were all read
    /// from the command they stand in, so none of them is searched for substitutions again.
    static SUBSTITUTIONS_ARE_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The substitutions of `command` that are not inside another one.
fn outer_substitutions(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut found = Vec::new();
    let mut single = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && !single {
            i += 2;
            continue;
        }
        if c == '\'' {
            single = !single;
        } else if !single && matches!(c, '$' | '<' | '>') && chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(') {
            // The matching `)`: brackets and quotes inside are stepped over.
            let (mut depth, mut j) = (0usize, i + 1);
            let mut quote: Option<char> = None;
            while j < chars.len() {
                match quote {
                    Some(q) => {
                        if chars[j] == '\\' && q == '"' {
                            j += 1;
                        } else if chars[j] == q {
                            quote = None;
                        }
                    }
                    None if chars[j] == '\'' || chars[j] == '"' => quote = Some(chars[j]),
                    None if chars[j] == '(' => depth += 1,
                    None if chars[j] == ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    None => {}
                }
                j += 1;
            }
            let inner: String = chars[i + 2..j.min(chars.len())].iter().collect();
            if !inner.trim().is_empty() {
                found.push(inner);
            }
            // Go on inside it too: a `'` in there must not flip the quote state out here.
            i = j;
        }
        i += 1;
    }
    found
}

/// Commands whose heredoc text is run or is a list of arguments, not data.
const READS_A_HEREDOC_AS_COMMANDS: [&str; 4] = ["xargs", "parallel", "sqlite3", "psql"];

/// `command` without the text of every heredoc that is only data. `cat > notes.txt <<'EOF'`
/// hands its lines to `cat` as text: a line in there that looks like a write is not one, and
/// reading it as one would refuse harmless notes and tests about THOR itself.
/// A heredoc that feeds a shell, an interpreter or `xargs` is kept: there the lines are run.
/// The command line itself, with its redirects, is always kept.
fn without_data_heredocs(command: &str) -> String {
    if !command.contains("<<") {
        return command.to_string();
    }
    let lines: Vec<&str> = command.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        out.push(line.to_string());
        i += 1;
        let Some(at) = line.find("<<").filter(|at| !line[*at..].starts_with("<<<")) else { continue };
        let after = line[at + 2..].trim_start_matches('-').trim_start();
        let word: String = after.chars().take_while(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | '>' | '<' | ')')).collect();
        let delimiter = word.trim_matches(|c| c == '\'' || c == '"' || c == '\\');
        if delimiter.is_empty() || !delimiter.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        // The command this heredoc is the input of: the last command before the `<<`.
        let before = &line[..at];
        let own = before.rsplit([';', '|', '&', '(']).next().unwrap_or(before);
        let words: Vec<String> = own.split_whitespace().map(str::to_string).collect();
        let runs_it = leader_of(&words).is_some_and(|(name, _)| {
            SHELLS.contains(&name.as_str()) || INTERPRETERS.contains(&name.as_str()) || READS_A_HEREDOC_AS_COMMANDS.contains(&name.as_str())
        });
        let end = lines[i..].iter().position(|l| l.trim_end_matches('\r').trim_start_matches('\t') == delimiter);
        // `xargs rm <<EOF` takes the words of the heredoc as its arguments, as `echo <words> | xargs
        // rm` does: the line is rewritten to that form, so one branch reads both.
        if let (Some(end), Some(("xargs", _))) = (end, leader_of(&words).as_ref().map(|(n, r)| (n.as_str(), r))) {
            let body = lines[i..i + end].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
            let lead = line[at + 2..].len() - after.len();
            let tail = line.get(at + 2 + lead + word.len()..).unwrap_or("");
            let own_start = before.len() - own.len();
            if let Some(last) = out.last_mut() {
                *last = format!("{}echo {} | {}{}", &before[..own_start], body, own.trim_start(), tail);
            }
            i += end + 1;
            continue;
        }
        // Data: its lines are left out, the closing line too. Run as commands, or never closed:
        // everything stays.
        if let (false, Some(end)) = (runs_it, end) {
            i += end + 1;
        }
    }
    out.join("\n")
}

/// The bodies of the unquoted `{ ... }` blocks of a command that hold a space: a PowerShell
/// scriptblock, a shell group. A brace expression (`{a,b}`), `${x}` and `@{ }` are not blocks.
pub(crate) fn script_blocks(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut blocks = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '`' => i += 1,
            None if c == '{' && (i == 0 || matches!(chars[i - 1], ' ' | '\t' | '\n' | '&' | '(' | ';' | '|')) => {
                let (mut depth, mut j) = (0usize, i);
                let mut inner: Option<char> = None;
                while j < chars.len() {
                    match inner {
                        Some(q) => {
                            if chars[j] == q {
                                inner = None;
                            }
                        }
                        None if chars[j] == '\'' || chars[j] == '"' => inner = Some(chars[j]),
                        None if chars[j] == '{' => depth += 1,
                        None if chars[j] == '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        None => {}
                    }
                    j += 1;
                }
                let body: String = chars[i + 1..j.min(chars.len())].iter().collect();
                if body.contains(char::is_whitespace) {
                    blocks.push(body);
                }
            }
            None => {}
        }
        i += 1;
    }
    blocks
}
