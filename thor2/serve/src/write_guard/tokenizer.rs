//! Reading a shell command into segments and words.

/// The words of every segment of a shell command (a segment ends at `;`, `&&`, `||`, `|`, `&` or a
/// new line), quotes taken out. Redirect targets are left out.
pub(crate) fn command_segments(command: &str) -> Vec<Vec<String>> {
    let mut segments = Vec::new();
    let mut segment: Vec<String> = Vec::new();
    let mut redirected = false;
    for tok in tokenize(command) {
        match tok {
            Tok::Word(w) => {
                if redirected {
                    redirected = false;
                } else {
                    segment.push(w);
                }
            }
            Tok::Redirect => redirected = true,
            Tok::Border(_) | Tok::Open => {
                segments.push(std::mem::take(&mut segment));
                redirected = false;
            }
        }
    }
    segments.push(segment);
    segments
}

/// One word of a command, or the marker of a redirect.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Word(String),
    /// `>`, `>>` or `>|`: the next word is written to.
    Redirect,
    /// A segment border: `;`, `&&`, `||`, `|`, `&` or a new line.
    /// `true` for a pipe (`|`, not `||`): the next command reads what this one prints.
    Border(bool),
    /// A `(` that starts a word (deep reading only): what follows is a grouped expression.
    Open,
}

fn tokenize(command: &str) -> Vec<Tok> {
    tokenize_with(command, false)
}

/// `deep` also cuts at a `(` that starts a word and at its `)` (a subshell, a grouped expression)
/// and reads `>&file` as a redirect into `file`.
pub(crate) fn tokenize_with(command: &str, deep: bool) -> Vec<Tok> {
    let mut parens = 0usize;
    let chars: Vec<char> = command.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut i = 0;
    let flush = |word: &mut String, in_word: &mut bool, out: &mut Vec<Tok>| {
        if *in_word {
            out.push(Tok::Word(std::mem::take(word)));
            *in_word = false;
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' | '"' => {
                in_word = true;
                i += 1;
                while i < chars.len() && chars[i] != c {
                    word.push(chars[i]);
                    i += 1;
                }
            }
            '`' if i + 1 < chars.len() => {
                in_word = true;
                i += 1;
                word.push(chars[i]);
            }
            c if c.is_whitespace() && c != '\n' => flush(&mut word, &mut in_word, &mut out),
            '(' if deep && !in_word => {
                parens += 1;
                out.push(Tok::Open);
            }
            ')' if deep && parens > 0 => {
                parens -= 1;
                flush(&mut word, &mut in_word, &mut out);
                out.push(Tok::Border(false));
            }
            '\n' | ';' | '|' | '&' => {
                // `>&` and `2>&1` are handled at the `>`; a lone `&` or `&&` is a border.
                flush(&mut word, &mut in_word, &mut out);
                let pipe = c == '|' && chars.get(i + 1) != Some(&'|');
                while i + 1 < chars.len() && matches!(chars[i + 1], '|' | '&') && c != '\n' && c != ';' {
                    i += 1;
                }
                out.push(Tok::Border(pipe));
            }
            '>' => {
                // A file descriptor number right before it (`2>`) is not a word.
                if in_word && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                    in_word = false;
                } else {
                    flush(&mut word, &mut in_word, &mut out);
                }
                while i + 1 < chars.len() && chars[i + 1] == '>' {
                    i += 1;
                }
                // `>&2`, `>&1`, `>&-` copy a descriptor; `>&file` writes the file (in `deep` reading).
                let names_a_file = deep && chars.get(i + 1) == Some(&'&') && {
                    let mut j = i + 2;
                    while j < chars.len() && chars[j] == ' ' {
                        j += 1;
                    }
                    let first = chars.get(j).copied();
                    !matches!(first, None | Some('0'..='9') | Some('-') | Some('&') | Some('|') | Some(';') | Some('\n'))
                };
                if i + 1 < chars.len() && chars[i + 1] == '&' && !names_a_file {
                    i += 1;
                    while i + 1 < chars.len() && (chars[i + 1].is_ascii_digit() || chars[i + 1] == '-') {
                        i += 1;
                    }
                } else if names_a_file {
                    i += 1;
                    out.push(Tok::Redirect);
                } else {
                    if i + 1 < chars.len() && chars[i + 1] == '|' {
                        i += 1;
                    }
                    out.push(Tok::Redirect);
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
        i += 1;
    }
    flush(&mut word, &mut in_word, &mut out);
    out
}

/// The command word as compared: the file name, lower case, with no `.exe`.
pub(crate) fn command_name(word: &str) -> String {
    let name = word.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or(&name).to_ascii_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

pub(crate) const SKIPPED_LEADERS: [&str; 17] = [
    "sudo", "env", "nohup", "command", "builtin", "exec", "time", "call", "start", "&", "do", "then", "else", "elif", "if", "while", "until",
];
pub(crate) const SHELLS: [&str; 8] = ["bash", "sh", "zsh", "powershell", "pwsh", "cmd", "dash", "ksh"];
pub(crate) const DOTNET_WRITES: [&str; 12] = [
    "io.file]::write",
    "io.file]::append",
    "io.file]::delete",
    "io.file]::move",
    "io.file]::create",
    "io.file]::open",
    "io.file]::replace",
    "io.file]::copy",
    "streamwriter",
    "filestream",
    "io.directory]::delete",
    "io.directory]::move",
];
/// The.NET calls that take a whole FOLDER away: naming a protected folder itself is enough.
pub(crate) const DOTNET_FOLDER_WRITES: [&str; 2] = ["io.directory]::delete", "io.directory]::move"];
/// The same writes as a METHOD of a file object:
/// `(Get-Item <file>).Delete()`, `[IO.FileInfo]::new(<file>).MoveTo(...)`. The object stands
/// in brackets, which the reader below takes for a command of its own, so these are looked
/// for in the statement as it was written (`method_call_writes_protected`).
pub(crate) const DOTNET_METHOD_WRITES: [&str; 6] = [".delete(", ".moveto(", ".openwrite(", ".appendtext(", ".createtext(", ".setlength("];

pub(crate) const MOVERS_OF_THE_WORKING_FOLDER: [&str; 6] = ["cd", "chdir", "pushd", "set-location", "sl", "push-location"];
pub(crate) const INTERPRETERS: &[&str] =
    &["python", "python3", "py", "pythonw", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "awk", "gawk", "lua"];
pub(crate) const SQL_WRITES: &[&str] =
    &["insert ", "update ", "delete ", "drop ", "alter ", "create ", "vacuum", "replace ", ".restore", ".import", ".clone", "pragma "];
/// Flags of the installer: a word `install` that carries one is THOR's program, not the Unix copy command.
pub(crate) const INSTALLER_FLAGS: &[&str] = &["--db", "--set-", "--topic", "--uninstall", "--register-root", "--tidy", "--copy-from", "--project"];
