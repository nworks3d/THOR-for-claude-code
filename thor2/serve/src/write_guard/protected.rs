//! What is protected: the folders and files, the other spellings of one path, and when a path names one of them.

use super::*;

/// The folders and files this guard keeps, already normalised for comparison.
#[derive(Debug, Clone, Default)]
pub struct Protected {
    /// The folder THOR's memory file lives in.
    pub store_dir: Option<String>,
    /// The folder THOR's programs run from.
    pub programs_dir: Option<String>,
    /// Claude Code's folders: where saved conversations are kept (`<dir>/projects`).
    pub claude_dirs: Vec<String>,
    /// (variable name in lower case, value) pairs for expanding a path.
    pub(crate) vars: Vec<(String, String)>,
    /// File names kept wherever they live, in lower case (`with_name_lock`): a write aimed at a path
    /// ending in one of them is refused, whatever folder it is spelled into and however the name is
    /// spelled (brace forms, backslash escapes, quotes split inside it).
    pub(crate) names: Vec<String>,
    /// When set, a locked name counts only inside this folder (an absolute path in it, or a relative
    /// name while the working folder is in it); a file of that name elsewhere is free.
    pub(crate) name_dir: Option<String>,
}

impl Protected {
    /// The real ones: the memory's folder, the running program's folder, Claude Code's folders.
    pub fn current(db: &Path) -> Self {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let mut claude = Vec::new();
        if let Some(dir) = crate::claude_dirs::config_dir_var() {
            claude.push(PathBuf::from(dir));
        }
        if let Some(home) = crate::claude_dirs::home_dir() {
            claude.push(home.join(".claude"));
        }
        Self::new(db.parent(), exe_dir.as_deref(), &claude)
    }

    /// Explicit folders (tests, and `current`).
    pub fn new(store_dir: Option<&Path>, programs_dir: Option<&Path>, claude_dirs: &[PathBuf]) -> Self {
        let mut vars = Vec::new();
        for name in ["LOCALAPPDATA", "USERPROFILE", "HOME", "APPDATA", "HOMEDRIVE", "HOMEPATH", "CLAUDE_CONFIG_DIR", "PROGRAMDATA"] {
            if let Some(value) = std::env::var_os(name).filter(|v| !v.is_empty()) {
                vars.push((name.to_ascii_lowercase(), fold(&value.to_string_lossy())));
            }
        }
        // A hook may start with only one of the two home variables set: each stands for the other.
        for (from, to) in [("userprofile", "home"), ("home", "userprofile")] {
            if !vars.iter().any(|(n, _)| n == to) {
                if let Some(value) = vars.iter().find(|(n, _)| n == from).map(|(_, v)| v.clone()) {
                    vars.push((to.to_string(), value));
                }
            }
        }
        let keep = |p: &Path| non_empty(forms::clean_path(&fold(&p.to_string_lossy())));
        Protected {
            store_dir: store_dir.and_then(keep),
            programs_dir: programs_dir.and_then(keep),
            claude_dirs: claude_dirs.iter().filter_map(|p| keep(p)).collect(),
            vars,
            names: Vec::new(),
            name_dir: None,
        }
    }

    /// A guard that keeps nothing but files with these names (see `names`).
    pub fn with_name_lock(names: &[&str]) -> Self {
        Protected { names: names.iter().map(|n| n.to_ascii_lowercase()).collect(), ..Protected::default() }
    }

    /// The same guard that also keeps files with these names.
    pub fn and_name_lock(mut self, names: &[&str]) -> Self {
        self.names.extend(names.iter().map(|n| n.to_ascii_lowercase()));
        self
    }

    /// The same lock, kept only inside one folder (the memory's folder).
    pub fn with_name_lock_in(dir: Option<&Path>, names: &[&str]) -> Self {
        let name_dir = dir.and_then(|d| non_empty(forms::clean_path(&fold(&d.to_string_lossy()))));
        Protected { name_dir, ..Protected::with_name_lock(names) }
    }

    /// The same guard that also keeps files with these names, but only inside the memory's folder.
    pub fn and_name_lock_in_store(mut self, names: &[&str]) -> Self {
        self.names.extend(names.iter().map(|n| n.to_ascii_lowercase()));
        self.name_dir = self.store_dir.clone();
        self
    }

    /// Whether a path as written in a call ends in a locked file name, in any of its spellings, and
    /// sits where the lock holds.
    fn names_a_locked_file(&self, written: &str, cwd: Option<&str>) -> bool {
        self.names.iter().any(|name| spells_name(written, name)) && self.in_lock_folder(written, cwd)
    }

    /// Whether a path (as written) is inside the folder the name lock is limited to. Without a
    /// folder, or when the place cannot be worked out, it is.
    fn in_lock_folder(&self, written: &str, cwd: Option<&str>) -> bool {
        let Some(dir) = &self.name_dir else { return true };
        let inside = |p: &str| p == dir || p.starts_with(&format!("{dir}/"));
        brace_forms(written).iter().any(|form| {
            // A folder given by a variable that is not known (`$STOREDIR/x`) may be this one.
            if form.trim_matches(|c| c == '"' || c == '\'').starts_with(['$', '%']) {
                return true;
            }
            let place = match form.rfind(['/', '\\']) {
                Some(i) => self.resolve(&form[..=i], cwd),
                None => match cwd {
                    Some(c) => fold(c),
                    None => return true,
                },
            };
            !is_absolute(&place) || inside(&place)
        })
    }

    /// Whether the text names a locked file where the lock holds (a one-line.NET write).
    pub(crate) fn mention_in_lock_folder(&self, text: &str, cwd: Option<&str>) -> bool {
        match &self.name_dir {
            None => true,
            Some(dir) => self.expand(text).contains(dir.as_str()) || cwd.is_some_and(|c| fold(c).starts_with(dir.as_str())),
        }
    }

    /// The names a wildcard is tried against in the memory's folder: state files and locked names.
    fn store_samples(&self) -> Vec<String> {
        STATE_SAMPLES.iter().map(|s| s.to_string()).chain(self.names.iter().cloned()).collect()
    }

    /// Whether a name pattern (`-name`, `-Filter`) could match a state file, a locked name, a saved
    /// conversation or one of THOR's programs.
    pub(crate) fn pattern_could_match_state(&self, pattern: &str) -> bool {
        self.store_samples().iter().map(String::as_str).chain(PROJECT_SAMPLES).chain(ANY_SAMPLES).any(|s| forms::wildcard_matches(pattern, s))
    }

    /// Whether a glob in a write target could match a protected file: its folder is a protected
    /// folder (or the lock's) and its name pattern could match a state file, a locked name, a saved
    /// conversation or one of THOR's programs.
    fn glob_names_protected_file(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if !forms::has_wildcard(&path) {
            return false;
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let Some(last) = segs.last() else { return false };
        let in_dir = |dir: &str| {
            let dir_segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
            segs.len() > dir_segs.len() && (0..dir_segs.len()).all(|i| forms::wildcard_matches(segs[i], dir_segs[i]))
        };
        let samples = self.store_samples();
        let lock_dir = self.name_dir.as_ref().or(self.store_dir.as_ref());
        (self.store_dir.as_deref().is_some_and(in_dir) && samples.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.name_dir.as_deref().is_some_and(in_dir) && self.names.iter().any(|s| forms::wildcard_matches(last, s)))
            || (lock_dir.is_none() && self.names.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.programs_dir.as_deref().is_some_and(in_dir) && ANY_SAMPLES.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.projects_dirs().iter().any(|d| in_dir(d)) && (PROJECT_SAMPLES.iter().any(|s| forms::wildcard_matches(last, s)) || forms::wildcard_could_end_with(last, ".jsonl")))
    }

    /// Whether a text holds a locked file name in any of its spellings (a one-line program).
    pub(crate) fn mentions_a_locked_file(&self, text: &str) -> bool {
        self.names.iter().any(|name| brace_forms(text).iter().any(|f| plain_spelling(f).contains(name.as_str())))
    }

    /// The folders where saved conversations are kept.
    fn projects_dirs(&self) -> Vec<String> {
        self.claude_dirs.iter().map(|d| format!("{d}/projects")).collect()
    }

    /// The protected folders themselves.
    pub(crate) fn protected_dirs(&self) -> Vec<String> {
        let mut dirs: Vec<String> = Vec::new();
        dirs.extend(self.store_dir.clone());
        dirs.extend(self.programs_dir.clone());
        dirs.extend(self.projects_dirs());
        dirs
    }

    /// A path as written in a call, in comparison form. A relative path is read against the
    /// folder the command works in (`cwd`) when that is known.
    pub(crate) fn resolve(&self, written: &str, cwd: Option<&str>) -> String {
        let path = self.expand(written);
        if path.is_empty() {
            return path;
        }
        if is_absolute(&path) {
            return forms::clean_path(&path);
        }
        match cwd {
            // A target led by a variable (`$n.new.exe`) is not known; it is read inside the working
            // folder, which only matters when that folder is a protected one.
            // A variable followed by a folder separator (`$S/out`) is most likely an absolute folder.
            Some(_) if path.starts_with(['$', '%']) && path.contains('/') => path,
            Some(dir) => forms::clean_path(&fold(&format!("{dir}/{path}"))),
            None => path,
        }
    }

    /// Whether a removal or move of this path takes a protected folder with it: the folder
    /// itself, or a folder that holds it.
    pub(crate) fn removal_protects(&self, written: &str, cwd: Option<&str>) -> bool {
        if self.protects(written, cwd) {
            return true;
        }
        let path = self.resolve(written, cwd);
        if path.is_empty() || !is_absolute(&path) || path.ends_with(':') {
            return false;
        }
        if self.protected_dirs().iter().any(|dir| *dir == path || dir.starts_with(&format!("{path}/"))) {
            return true;
        }
        // A folder of a saved conversation (`projects/<project>`, `projects/<project>/<session>`).
        let last = path.rsplit('/').next().unwrap_or("");
        if !last.contains('.') && self.projects_dirs().iter().any(|d| path.starts_with(&format!("{d}/"))) {
            return true;
        }
        self.wildcard_removes_protected(&path)
    }

    /// Whether a wildcard path (`<store>/*`, `<store>/thor.db*`, `projects/*/*.jsonl`, `C:/data/*`)
    /// takes a protected file, or a protected folder, with it. A pattern that cannot match a state
    /// file (`<store>/*.txt`) is free.
    pub(crate) fn wildcard_removes_protected(&self, path: &str) -> bool {
        if !forms::has_wildcard(path) {
            return false;
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let mut kinds: Vec<(String, &[&str])> = Vec::new();
        let store_samples: Vec<String> = self.store_samples();
        let store_samples: Vec<&str> = store_samples.iter().map(String::as_str).collect();
        kinds.extend(self.store_dir.clone().map(|d| (d, &store_samples[..])));
        kinds.extend(self.programs_dir.clone().map(|d| (d, &ANY_SAMPLES[..])));
        kinds.extend(self.projects_dirs().into_iter().map(|d| (d, &PROJECT_SAMPLES[..])));
        kinds.iter().any(|(dir, samples)| {
            let dir_segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
            let shared = segs.len().min(dir_segs.len());
            if !(0..shared).all(|i| forms::wildcard_matches(segs[i], dir_segs[i])) {
                return false;
            }
            // The pattern names the folder or one above it, or reaches a file inside it.
            segs.len() <= dir_segs.len() || samples.iter().any(|s| forms::wildcard_matches(segs[segs.len() - 1], s))
        })
    }

    /// Whether copying or extracting a whole tree into this folder fills a protected place: the
    /// memory's folder itself, THOR's programs, a folder of saved conversations.
    pub(crate) fn receives_tree(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if path.is_empty() || !is_absolute(&path) {
            return false;
        }
        let last = path.rsplit('/').next().unwrap_or("");
        let projects = self.projects_dirs();
        self.store_dir.as_deref() == Some(path.as_str())
            || self.programs_dir.as_deref().is_some_and(|d| path == d || path.starts_with(&format!("{d}/")))
            || projects.iter().any(|d| path == *d || (path.starts_with(&format!("{d}/")) && !last.contains('.')))
    }

    /// Whether a path is a protected folder, or inside one (a link to it would open it up).
    pub(crate) fn touches_dir(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        !path.is_empty() && self.protected_dirs().iter().any(|dir| path == *dir || path.starts_with(&format!("{dir}/")))
    }

    /// Whether a path as written in a call is one of the protected files.
    pub(crate) fn protects(&self, written: &str, cwd: Option<&str>) -> bool {
        // A shell brace expression (`owner-{p,x}.jsonl`) is every spelling it stands for.
        if written.contains('{') {
            return brace_forms(written).iter().any(|f| self.protects_one(f, cwd));
        }
        self.protects_one(written, cwd)
    }

    fn protects_one(&self, written: &str, cwd: Option<&str>) -> bool {
        self.names_a_locked_file(written, cwd) || self.protects_by_place(written, cwd) || self.glob_names_protected_file(written, cwd)
    }

    /// Whether a path as written in a call is a protected file because of the folder it is in.
    pub(crate) fn protects_by_place(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if path.is_empty() {
            return false;
        }
        let under = |dir: &str| path == dir || path.starts_with(&format!("{dir}/"));
        if self.programs_dir.as_deref().is_some_and(under) {
            return true;
        }
        if self.store_dir.as_deref().is_some_and(under) {
            let name = path.rsplit('/').next().unwrap_or("");
            // The memory and its state files. A file the owner edits by hand (the reply rules, the
            // work folders, the stale-rule switch, the judge and capture settings) and scripts,
            // logs and notes kept beside them are not state.
            let state = name.contains(".db") || [".json", ".jsonl", ".stamp"].iter().any(|e| name.ends_with(e));
            let by_hand = EDITED_BY_HAND.iter().any(|f| name.starts_with(f));
            if state && !by_hand {
                return true;
            }
        }
        if path.ends_with(".jsonl")
            && self.claude_dirs.iter().any(|d| path.starts_with(&format!("{d}/projects/"))) {
                return true;
            }
        false
    }

    /// The text of a path with `~` and the home variables written out, then folded.
    pub(crate) fn expand(&self, written: &str) -> String {
        let mut text = written.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        let lower = text.to_ascii_lowercase();
        if lower == "~" || lower.starts_with("~/") || lower.starts_with("~\\") {
            if let Some((_, home)) = self.vars.iter().find(|(n, _)| n == "userprofile" || n == "home") {
                text = format!("{home}{}", &text[1..]);
            }
        }
        let mut out = fold(&text);
        // The longest names first, so `$homedrive` is not read as `$home` and `drive`.
        let mut vars: Vec<&(String, String)> = self.vars.iter().collect();
        vars.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        for (name, value) in vars {
            for form in [format!("%{name}%"), format!("${{env:{name}}}"), format!("${{{name}}}")] {
                if out.contains(&form) {
                    out = out.replace(&form, value);
                }
            }
            for form in [format!("$env:{name}"), format!("${name}")] {
                out = replace_word(&out, &form, value);
            }
        }
        fold(&out)
    }

    /// Whether anything in a whole command text names a protected path (used for the one-line
    /// NET and `New-Item` style writes, where the target is not a plain argument).
    /// Whether a text mentions a protected folder or file at all, with a trailing slash or not.
    pub(crate) fn mentions_any(&self, text: &str) -> bool {
        let folded = self.expand(text);
        self.protected_dirs().iter().any(|d| folded.contains(d.as_str()))
    }

    pub(crate) fn names_any(&self, text: &str) -> bool {
        let folded = self.expand(text);
        let mut dirs: Vec<&str> = Vec::new();
        dirs.extend(self.store_dir.as_deref());
        dirs.extend(self.programs_dir.as_deref());
        dirs.iter().any(|d| folded.contains(&format!("{d}/")))
            || (folded.contains(".jsonl") && self.claude_dirs.iter().any(|d| folded.contains(&format!("{d}/projects/"))))
    }
}

/// Names a wildcard is tried against: a state file of the memory's folder, any file of THOR's
/// programs, a saved conversation or a folder of one.
const STATE_SAMPLES: [&str; 9] = [
    "thor.db",
    "thor.db-wal",
    "thor.db-shm",
    "state.json",
    "session.jsonl",
    "mark.stamp",
    "real-calls.jsonl",
    "real-replies.jsonl",
    "session-watermark.json",
];
const ANY_SAMPLES: [&str; 3] = ["serve.exe", "install.exe", "data"];
const PROJECT_SAMPLES: [&str; 2] = ["session.jsonl", "project"];

/// Files in THOR's folder that the owner (or his assistant, on his word) edits by hand.
pub(crate) const EDITED_BY_HAND: [&str; 9] = [
    "guard-response-rulebook.json",
    "guard-capture-rulebook",
    "guard-capture-trigger",
    "guard-capture-mode",
    "guard-judge-config",
    "work-folders.json",
    "stale-guard-mode.json",
    "no-project-ask-mode.json",
    "thor-mode.json",
];

/// A text with the spellings that hide a file name taken out: lower case, no backslash, no
/// backtick, no quote. (A backslash is both a path separator and a shell escape; for a name check
/// only the characters matter, so both readings reduce to the same text.)
fn plain_spelling(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\\' | '`' | '\'' | '"')).collect::<String>().to_ascii_lowercase()
}

/// The strings a shell brace expression stands for, at most 64: `a{b,c}d` is `abd` and `acd`, and
/// `a{b}d` (which a shell leaves alone) is both `a{b}d` and `abd`. The text itself comes first.
fn brace_forms(text: &str) -> Vec<String> {
    let mut forms = vec![text.to_string()];
    let mut at = 0;
    while at < forms.len() && forms.len() < 64 {
        let form = forms[at].clone();
        at += 1;
        let Some(open) = form.find('{') else { continue };
        let Some(close) = form[open..].find('}').map(|c| c + open) else { continue };
        let inner = &form[open + 1..close];
        let (head, tail) = (&form[..open], &form[close + 1..]);
        let alternatives: Vec<&str> = inner.split(',').collect();
        if alternatives.len() == 1 {
            forms.push(format!("{head}{inner}{tail}"));
            continue;
        }
        for alt in alternatives {
            forms.push(format!("{head}{alt}{tail}"));
        }
    }
    forms
}

/// Whether `written` (a path, a redirect target, an argument) is a file called `name` (lower case),
/// however it is spelled: with brace forms, backslash escapes, quotes split inside the name, a
/// folder in front, or a Windows trailing dot or stream (`name:stream`) behind it.
fn spells_name(written: &str, name: &str) -> bool {
    brace_forms(written).iter().any(|form| {
        let plain = plain_spelling(form);
        let before_stream = plain.split(':').next().unwrap_or("");
        let trimmed = |t: &str| t.trim_end_matches(['.', ' ']).ends_with(name);
        trimmed(&plain) || trimmed(before_stream)
    })
}

/// Whether a comparison-form path starts at a root. Not `model::checkout::is_absolute_path`: a
/// drive-relative path (`c:name`) names a place on that drive and is read as a root here, so it is
/// compared as it is and never joined to the working folder, which would hide a write.
pub(crate) fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// `form` replaced by `value` where no letter, digit or `_` follows it (`$home` in `$home/x`, not
/// in `$homedrive`).
fn replace_word(text: &str, form: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(form) {
        let after = &rest[at + form.len()..];
        out.push_str(&rest[..at]);
        if after.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            out.push_str(form);
        } else {
            out.push_str(value);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A path in comparison form: lower case, forward slashes, `/c/x` as `c:/x`, no `.` or `..`
/// segments, no repeated slashes, no trailing slash.
pub(crate) fn fold(path: &str) -> String {
    let mut p = path.replace('\\', "/").to_ascii_lowercase();
    // The long-path forms `\\?\C:\x` and `\\.\C:\x` name the same file as `C:\x`.
    for prefix in ["//?/unc/", "//?/", "//./"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = if prefix.ends_with("unc/") { format!("//{rest}") } else { rest.to_string() };
            break;
        }
    }
    // The administrative share of this computer's own drive (`//localhost/c$/x`) is `c:/x`.
    p = forms::unshare(&p);
    // Cygwin and WSL spell a drive `/cygdrive/c/x` and `/mnt/c/x`.
    for prefix in ["/cygdrive", "/mnt"] {
        let drive = p.strip_prefix(prefix).filter(|r| r.as_bytes().first() == Some(&b'/') && r.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) && r.as_bytes().get(2) == Some(&b'/'));
        if let Some(rest) = drive {
            p = rest.to_string();
            break;
        }
    }
    // `\\C:\\x` (a stray backslash before the drive) is `C:\\x`.
    if p.len() >= 3 && p.as_bytes()[0] == b'/' && p.as_bytes()[1].is_ascii_alphabetic() && p.as_bytes()[2] == b':' {
        p = p[1..].to_string();
    }
    let bytes = p.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'/' {
        p = format!("{}:{}", bytes[1] as char, &p[2..]);
    }
    let absolute = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| !l.ends_with(':') && *l != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if absolute { format!("/{joined}") } else { joined }
}
