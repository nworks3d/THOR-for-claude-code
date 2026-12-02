use super::*;

// ------------------------------------------------------------ remotes, no process

/// Every URL the repository at `repo_root` names for a remote (`url` and
/// `pushurl` of each `[remote "..."]` section of its git config), read from the
/// config FILE: no process is started, no network is touched. `repo_root` is
/// the top of a checkout; a linked worktree's `.git` file is followed to the
/// repository's common config. Empty on anything unreadable, so a caller that
/// is only looking for a match simply finds none.
///
/// A remote that git REWRITES (`url.<base>.insteadOf = <prefix>` in this
/// config or the user's own) is listed twice: as written and as git reads it,
/// so a clone reached through a rewritten address still matches the project
/// that holds the other spelling (`rewrite_remotes`).
pub fn remote_urls(repo_root: &Path) -> Vec<String> {
    let Some(config) = config_file(repo_root) else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(config) else { return Vec::new() };
    let mut rewrites = url_rewrites(&text);
    rewrites.extend(user_url_rewrites());
    rewrite_remotes(remote_urls_in(&text), &rewrites)
}

/// Every `url.<base>.insteadOf = <prefix>` (and `pushInsteadOf`) of a git
/// config text, as (prefix, base).
pub(crate) fn url_rewrites(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut base: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let mut parts = header.trim_end_matches(']').splitn(2, '"');
            let section = parts.next().unwrap_or("").trim();
            base = (section.eq_ignore_ascii_case("url")).then(|| parts.next().unwrap_or("").trim_end_matches('"').to_string());
            continue;
        }
        let (Some(base), Some((key, value))) = (base.as_ref(), line.split_once('=')) else { continue };
        let key = key.trim();
        if !(key.eq_ignore_ascii_case("insteadof") || key.eq_ignore_ascii_case("pushinsteadof")) {
            continue;
        }
        let value = value.trim().trim_matches('"');
        if !value.is_empty() && !base.is_empty() {
            out.push((value.to_string(), base.clone()));
        }
    }
    out
}

/// The rewrites of the user's own git configuration (`GIT_CONFIG_GLOBAL`, else
/// `~/.gitconfig` and the XDG file). Empty when none can be read.
fn user_url_rewrites() -> Vec<(String, String)> {
    let home = crate::claude_dirs::home_dir();
    let mut files: Vec<PathBuf> = Vec::new();
    match std::env::var_os("GIT_CONFIG_GLOBAL") {
        Some(path) => files.push(PathBuf::from(path)),
        None => {
            files.extend(home.iter().map(|h| h.join(".gitconfig")));
            let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".config")));
            files.extend(xdg.map(|x| x.join("git").join("config")));
        }
    }
    files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|text| url_rewrites(&text)).collect()
}

/// `urls`, each followed by the address git reads it as when a rewrite's
/// prefix starts it (the longest prefix wins, as in git).
pub(crate) fn rewrite_remotes(urls: Vec<String>, rewrites: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for url in urls {
        let rewritten = rewrites
            .iter()
            .filter(|(prefix, _)| url.starts_with(prefix.as_str()))
            .max_by_key(|(prefix, _)| prefix.len())
            .map(|(prefix, base)| format!("{base}{}", &url[prefix.len()..]));
        out.push(url);
        out.extend(rewritten);
    }
    out
}

fn remote_urls_in(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut in_remote = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let name = header.split(|c: char| c.is_whitespace() || c == ']').next().unwrap_or("");
            in_remote = name.eq_ignore_ascii_case("remote") && header.contains('"');
            continue;
        }
        if !in_remote {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if !(key.trim().eq_ignore_ascii_case("url") || key.trim().eq_ignore_ascii_case("pushurl")) {
            continue;
        }
        let value = value.trim();
        let value = match value.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or(""),
            None => value.split(['#', ';']).next().unwrap_or("").trim(),
        };
        if !value.is_empty() {
            urls.push(value.to_string());
        }
    }
    urls
}

/// The git config file of the checkout at `root`: `.git/config`, or, when
/// `.git` is a worktree pointer file, the common repository's config.
fn config_file(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git.join("config"));
    }
    let content = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = content.lines().find_map(|l| l.trim().strip_prefix("gitdir:"))?.trim();
    let gitdir = root.join(gitdir);
    match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => Some(gitdir.join(common.trim()).join("config")),
        Err(_) => Some(gitdir.join("config")),
    }
}

/// A remote URL in the one form two spellings of the same remote share:
/// `host/owner/repo`, lowercase, with no scheme, user, port, trailing slash or
/// `.git`. `https://Host/Owner/Repo.git`, `ssh://git@host:22/owner/repo` and
/// `git@host:owner/repo` all read `host/owner/repo`. `None` for a URL that
/// names no host (a local path, `file://`, a Windows drive path), which never
/// identifies a remote.
pub fn normalise_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let (host, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => {
            let (authority, path) = rest.split_once('/')?;
            let host = authority.rsplit('@').next()?.split(':').next()?;
            (host, path)
        }
        None => {
            let (left, path) = url.split_once(':')?;
            let host = left.rsplit('@').next()?;
            if host.len() < 2 || host.contains(['/', '\\']) {
                return None;
            }
            (host, path)
        }
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{}/{}", host.to_lowercase(), path.to_lowercase()))
}

// ------------------------------------------------------------ git, read only

/// `git -C <root> <args>`, its stdout when it succeeds. Read-only callers
/// only: nothing in this crate runs a git command that writes.
pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").arg("-C").arg(root).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

/// The commit at the top of the checkout in `root`.
pub fn head_commit(root: &Path) -> Option<String> {
    git(root, &["rev-parse", "HEAD"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The git path of a file under `root`, with forward slashes.
pub fn git_path(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches("./").to_string()
}

/// Whether `literal` is in the blob of `rel` at `rev` of the checkout.
pub fn in_blob(root: &Path, rev: &str, rel: &str, literal: &str) -> bool {
    git(root, &["show", &format!("{rev}:{}", git_path(rel))]).is_some_and(|blob| blob.contains(literal))
}

/// The default branch's name: the remote's `HEAD`, else `main` or `master`,
/// else the checkout's own `HEAD`.
pub fn default_branch(root: &Path) -> String {
    if let Some(r) = git(root, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
        return r.trim().to_string();
    }
    for b in ["main", "master"] {
        if git(root, &["rev-parse", "--verify", "--quiet", b]).is_some() {
            return b.to_string();
        }
    }
    "HEAD".to_string()
}
