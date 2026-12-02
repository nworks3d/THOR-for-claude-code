use super::*;

// ------------------------------------------------------- read-only searches

/// Programs that only look for text: what they are given to look FOR names a thing to find, it
/// never writes anything (`grep -ci 'co-authored'`).
const SEARCH_PROGRAMS: &[&str] = &["grep", "egrep", "fgrep", "zgrep", "rg", "ag", "ack", "findstr", "select-string", "sls"];

/// The git subcommands whose `--grep`, `-S` and `-G` look for text in history.
const GIT_SEARCH_SUBCOMMANDS: &[&str] = &["log", "rev-list", "shortlog", "whatchanged", "reflog"];

/// Long options of the grep family that take a value of their own (never a pattern).
const GREP_LONG_VALUES: &[&str] = &[
    "max-count", "after-context", "before-context", "context", "include", "exclude", "exclude-dir", "include-dir", "color",
    "colour", "binary-files", "devices", "directories", "label", "glob", "iglob", "type", "type-not", "max-depth", "threads",
    "replace", "encoding", "sort", "sortr", "max-columns", "pre", "pre-glob", "path-separator", "ignore-file",
];

/// The words of one simple command that are the search PATTERN of a read-only search, each with
/// what stays of the word (the flag that carries it, or nothing). `None` when the command is no
/// such search.
pub(crate) fn search_patterns(words: &[String], d: Dialect, text: &str) -> Option<Vec<(usize, String)>> {
    let git_search = |w: &String| {
        w.starts_with("--grep") || w == "grep" || (w.starts_with("-S") || w.starts_with("-G")) && !w.starts_with("--")
    };
    let relevant = words.iter().any(|w| {
        let base = base_lower(w);
        SEARCH_PROGRAMS.contains(&base.as_str()) || (base == "git" && words.iter().any(git_search))
    });
    if !relevant {
        return None;
    }
    let (head, program) = head_and_program(words, d, text);
    let skip = words.len().checked_sub(head.len().max(1))?;
    let program = program.strip_suffix(".exe").unwrap_or(&program).to_string();
    // The head must be the words from the program on (git's own options aside): else read nothing.
    if program != "git" && words.get(skip + 1..) != head.get(1..) {
        return None;
    }
    if SEARCH_PROGRAMS.contains(&program.as_str()) {
        return Some(match program.as_str() {
            "findstr" => findstr_patterns(words, skip + 1),
            "select-string" | "sls" => select_string_patterns(words, skip + 1),
            "grep" | "egrep" | "fgrep" | "zgrep" => grep_patterns(words, skip + 1, "mABCdD"),
            _ => grep_patterns(words, skip + 1, "mABCgtTjMdr"),
        });
    }
    if program != "git" {
        return None;
    }
    let sub = head.get(1).map(|w| w.to_ascii_lowercase()).unwrap_or_default();
    if sub == "grep" {
        let at = words.iter().skip(skip + 1).position(|w| w == "grep")? + skip + 1;
        Some(grep_patterns(words, at + 1, "mABCdD"))
    } else if GIT_SEARCH_SUBCOMMANDS.contains(&sub.as_str()) {
        Some(git_log_patterns(words, skip + 1))
    } else {
        None
    }
}

fn grep_patterns(words: &[String], from: usize, short_values: &str) -> Vec<(usize, String)> {
    let mut explicit: Vec<(usize, String)> = Vec::new();
    let (mut from_file, mut first_positional) = (false, None);
    let mut i = from;
    while i < words.len() {
        let w = words[i].as_str();
        if w == "--" {
            if first_positional.is_none() && i + 1 < words.len() {
                first_positional = Some(i + 1);
            }
            break;
        }
        if let Some(long) = w.strip_prefix("--") {
            let (name, has_value) = match long.split_once('=') {
                Some((n, _)) => (n, true),
                None => (long, false),
            };
            if name == "regexp" {
                if has_value {
                    explicit.push((i, "--regexp=".to_string()));
                } else if i + 1 < words.len() {
                    explicit.push((i + 1, String::new()));
                    i += 1;
                }
            } else if name == "file" {
                from_file = true;
                i += usize::from(!has_value);
            } else if GREP_LONG_VALUES.contains(&name) && !has_value {
                i += 1;
            }
        } else if w.starts_with('-') && w.len() > 1 {
            let letters: Vec<char> = w.chars().skip(1).collect();
            for (j, c) in letters.iter().enumerate() {
                let last = j + 1 == letters.len();
                if *c == 'e' {
                    if !last {
                        explicit.push((i, format!("-{}e", letters[..j].iter().collect::<String>())));
                    } else if i + 1 < words.len() {
                        explicit.push((i + 1, String::new()));
                        i += 1;
                    }
                    break;
                }
                if *c == 'f' {
                    from_file = true;
                    i += usize::from(last);
                    break;
                }
                if short_values.contains(*c) {
                    i += usize::from(last);
                    break;
                }
            }
        } else if first_positional.is_none() {
            first_positional = Some(i);
        }
        i += 1;
    }
    if !explicit.is_empty() {
        explicit
    } else if from_file {
        Vec::new()
    } else {
        first_positional.map(|p| vec![(p, String::new())]).unwrap_or_default()
    }
}

fn findstr_patterns(words: &[String], from: usize) -> Vec<(usize, String)> {
    let mut explicit = Vec::new();
    let (mut from_file, mut first_positional) = (false, None);
    for (i, w) in words.iter().enumerate().skip(from) {
        let lower = w.to_ascii_lowercase();
        if lower.starts_with("/c:") {
            explicit.push((i, w[..3].to_string()));
        } else if lower.starts_with("/g:") {
            from_file = true;
        } else if (lower.len() == 2 && lower.starts_with('/')) || ["/f:", "/d:", "/a:", "/off"].iter().any(|s| lower.starts_with(s)) {
            // a switch
        } else if first_positional.is_none() {
            first_positional = Some(i);
        }
    }
    if !explicit.is_empty() {
        explicit
    } else if from_file {
        Vec::new()
    } else {
        first_positional.map(|p| vec![(p, String::new())]).unwrap_or_default()
    }
}

fn select_string_patterns(words: &[String], from: usize) -> Vec<(usize, String)> {
    const VALUE_PARAMS: &[&str] = &["path", "literalpath", "include", "exclude", "encoding", "context", "inputobject", "culture"];
    let mut explicit = Vec::new();
    let mut first_positional = None;
    let mut i = from;
    while i < words.len() {
        let w = words[i].as_str();
        if let Some(param) = w.strip_prefix('-').filter(|p| p.chars().next().is_some_and(|c| c.is_ascii_alphabetic())) {
            let (name, colon) = match param.split_once(':') {
                Some((n, _)) => (n.to_ascii_lowercase(), true),
                None => (param.to_ascii_lowercase(), false),
            };
            if name == "pattern" {
                if colon {
                    explicit.push((i, w[..w.find(':').unwrap_or(w.len()) + 1].to_string()));
                } else if i + 1 < words.len() {
                    explicit.push((i + 1, String::new()));
                    i += 1;
                }
            } else if VALUE_PARAMS.contains(&name.as_str()) && !colon {
                i += 1;
            }
        } else if first_positional.is_none() {
            first_positional = Some(i);
        }
        i += 1;
    }
    if !explicit.is_empty() {
        explicit
    } else {
        first_positional.map(|p| vec![(p, String::new())]).unwrap_or_default()
    }
}

fn git_log_patterns(words: &[String], from: usize) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut i = from;
    while i < words.len() {
        let w = words[i].as_str();
        if w.starts_with("--grep=") {
            found.push((i, "--grep=".to_string()));
        } else if matches!(w, "--grep" | "-S" | "-G") {
            if i + 1 < words.len() {
                found.push((i + 1, String::new()));
                i += 1;
            }
        } else if !w.starts_with("--") && (w.starts_with("-S") || w.starts_with("-G")) && w.len() > 2 {
            found.push((i, w[..2].to_string()));
        }
        i += 1;
    }
    found
}
