//! The git side of installation: one machine-wide hooks directory, so the code
//! index refreshes itself after a commit, a merge or pull, a rebase and a branch switch in every repository without anyone
//! having to remember to run anything.
//!
//! Why machine-wide and not one hook per repository. `codeindex::store::refresh`
//! is cheap, commit-diff driven, and a no-op the moment HEAD has not moved - but
//! nothing ever called it, so an index was only fresh if a person remembered.
//! That is CONTRACT R7 word for word ("If the design needs someone to remember
//! something, that is a design defect"), and it cost a
//! lot: with an index three days behind, 83% of `where_used` sites named a line
//! that no longer held the symbol, against 0% from a fresh one.
//!
//! What this module must not cause: setting `core.hooksPath` makes git
//! ignore every repository's own `.git/hooks` directory outright. This project's
//! own repository has a `pre-commit` hook that refuses to let the maintainer's
//! private identifiers reach a public remote. A naive install would switch that
//! gate off without a word - a gate going quiet is this project's worst failure
//! class, and it would have been caused by the change meant to help. So this
//! directory holds a dispatcher per event and every one of them ends by handing
//! control back to the repository's own hook.
//!
//! `--git-common-dir` and never `--git-path hooks`: once `core.hooksPath` is
//! set, the latter answers with THIS directory and the chain would point at
//! itself. That single word is the difference between a working gate and a
//! silent one.
//!
//! The same directory carries a second job, the media gate: the `pre-commit`
//! dispatcher refuses a commit that stages a video file or a file above a size
//! limit, in every repository, before it hands control to the repository's own
//! hook. Why it is a hook that reads the index and not a rule about command
//! text: `git add -A`, `git add .` and `git commit -a` stage files the command
//! never names, so only the index shows what a commit really contains. A 26 MB
//! 4K video and some slides went into a repository exactly that way.

use std::fs;
use std::path::Path;
use crate::install::HookOutcome;



#[cfg(test)]
mod tests;

/// Every hook event this directory answers for. A repository hook whose event
/// has no dispatcher here would be silently skipped once `core.hooksPath` is
/// set, so this list is a safety floor, not a convenience: it is every hook
/// event git documents (`githooks(5)`, git 2.55), except the two in
/// `NOT_DISPATCHED`. A missing event would stop a repository's own
/// `pre-merge-commit`, `update`, `post-receive` or `reference-transaction`
/// hook, to name four, without a word.
pub const DISPATCHED_EVENTS: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-rebase",
    "post-rewrite",
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-merge-commit",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "pre-auto-gc",
    "sendemail-validate",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

/// The hook events of `githooks(5)` that get NO dispatcher, each with the reason.
///
/// A dispatcher is a file, and for these two the mere existence of a file
/// changes what git does, so a pass-through file would do harm:
///
/// - `push-to-checkout`: when the hook exists git runs it INSTEAD of its own
///   `receive.denyCurrentBranch=updateInstead` work (it updates the working
///   tree itself). A dispatcher that finds no repository hook and exits 0 would
///   make every such push leave the working tree behind. A repository's own
///   `push-to-checkout` hook therefore stays silent under a hooks folder, and
///   so does the default behaviour stay intact for everyone else.
/// - `fsmonitor-watchman`: git runs the program named in `core.fsmonitor`
///   directly, never through `core.hooksPath`, so no repository hook goes
///   silent and a file here would never be asked.
pub const NOT_DISPATCHED: &[(&str, &str)] = &[
    ("push-to-checkout", "git runs a hook of this name INSTEAD of its own updateInstead work, so a file that only passes control on would break that"),
    ("fsmonitor-watchman", "git runs the program named in core.fsmonitor itself, never through core.hooksPath"),
];

/// The nine events every hooks folder THOR ever made holds. A folder with these
/// carrying THOR's mark is THOR's, however many dispatchers it holds beyond them
/// (`is_thor_made_hooks_dir`): an older install has only these.
const FIRST_EVENTS: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-rebase",
    "post-rewrite",
];

const HEADER: &str = r#"#!/bin/sh
# Installed by THOR. This directory is git's machine-wide core.hooksPath, which
# makes git ignore every repository's own .git/hooks. Each dispatcher here
# therefore hands control back to the repository's own hook, so wiring one
# machine-wide hook never silences a local one.
"#;

/// The tail every dispatcher ends with. Kept in one place because getting it
/// wrong in one file is exactly how a repository's own hook goes quiet.
const CHAIN: &str = r#"
common="$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)"
if [ -z "$common" ]; then common="$(git rev-parse --git-common-dir 2>/dev/null)"; fi
repo_hook="$common/hooks/@EVENT@"
if [ -x "$repo_hook" ]; then
	exec "$repo_hook" "$@"
elif [ -f "$repo_hook" ]; then
	exec sh "$repo_hook" "$@"
fi
exit 0
"#;

/// The work `post-commit`, `post-merge`, `post-rewrite` and `post-checkout` do before they chain: resolve which project this
/// repository is, and refresh that project's index if one exists.
///
/// Resolution mirrors `serve::project` exactly - a `.thor-project` marker file's
/// first non-blank line wins, otherwise the repository directory's basename -
/// because an index this cannot find is an index `serve::lookup` cannot find
/// either. A repository THOR has no index for is left completely alone: this
/// never builds a full index unasked.
const REFRESH: &str = r#"
CODEINDEX="@CODEINDEX@"
INDEX_ROOT="@INDEX_ROOT@"

root="$(git rev-parse --show-toplevel 2>/dev/null)"
if [ -n "$root" ]; then
	marker="$root/.thor-project"
	if [ -f "$marker" ]; then
		key="$(grep -v '^[[:space:]]*$' "$marker" | head -n 1 | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')"
	else
		key="$(basename "$root")"
	fi
	if [ -n "$key" ] && [ -f "$INDEX_ROOT/$key.db" ]; then
		"$CODEINDEX" "$INDEX_ROOT/$key.db" "$root" refresh >/dev/null 2>&1
	fi
fi
"#;

/// The media gate: what `pre-commit` does before it chains. POSIX sh only (Git
/// for Windows runs it through its own sh, Linux through /bin/sh).
///
/// It reads the index, so every way of staging is seen. A commit costs about
/// seven short processes: three `git config`, one `git diff`, one `sed`, one
/// `git cat-file --batch-check` for every size at once, one `awk`; `git
/// check-attr` runs once, and only when something would be refused.
///
/// Limits, all on purpose:
/// - A removed file is never listed, and a rename counts as a new file (the
///   diff runs with `--no-renames`), so renaming a tracked video is refused.
/// - A submodule is not a file and is skipped.
/// - A name with a double quote, backslash, tab or newline in it is shown by git
///   between double quotes with C escapes; the gate checks it all the same and
///   prints it in that form.
/// - A commit that finishes a merge is not checked: its diff against HEAD lists
///   everything the other side brought in, which is already part of the history.
/// - It fails open. A missing helper program, an old git without `--batch-check`
///   formats or a value it cannot read finds nothing; it never stops a commit
///   because of a problem of its own, only because of a file it has seen.
const MEDIA_GATE: &str = r##"
# THOR media gate: refuses a commit that adds a video file or a file above a size limit.
# It reads the index, so `git add -A`, `git add .` and `git commit -a` are all seen.
# Plain git config, global or per repository:
#   thor.mediagate.enabled     false switches the gate off
#   thor.mediagate.extensions  video types, space separated (default: mp4 mov mkv webm avi m4v)
#   thor.mediagate.maxbytes    size limit in bytes (default: 26214400, which is 25 MB)
#   thor.mediagate.parkdir     a folder to keep refused files in (only used in the advice)
# A path with the git attribute thor-media-ok set (in .gitattributes) is let through.
thor_media_gate() {
	nl='
'
	if [ "$(git config --bool --get thor.mediagate.enabled 2>/dev/null)" = "false" ]; then
		return 0
	fi
	if exts="$(git config --get thor.mediagate.extensions 2>/dev/null)"; then
		:
	else
		exts="mp4 mov mkv webm avi m4v"
	fi
	limit="$(git config --get thor.mediagate.maxbytes 2>/dev/null)"
	case "$limit" in
	'')
		limit=26214400
		;;
	# Only a whole number above 0 of at most 15 digits fits the arithmetic below.
	*[!0-9]* | 0 | ????????????????*)
		echo "THOR media gate: thor.mediagate.maxbytes is '$limit', which is not a usable number of bytes (a plain whole number above 0 is needed), so 26214400 (25 MB) is used instead." >&2
		limit=26214400
		;;
	esac

	# What is staged: added, copied or modified files, as raw diff lines.
	staged="$(git -c core.quotePath=false diff --cached --no-renames --diff-filter=ACM --raw --no-abbrev --no-color 2>/dev/null)"
	if [ -z "$staged" ]; then
		return 0
	fi
	# One line per file that breaks a rule: "<kinds> <size in bytes> <path>", where
	# kinds is V (a video type), S (too big) or both. The sizes of all staged
	# blobs come from one cat-file call; %(rest) hands the path through, spaces and all.
	candidates="$(printf '%s\n' "$staged" |
		sed -n -e '/^:[0-7]* 160000 /d' -e 's/^:[0-7]* [0-7]* [0-9a-f]* \([0-9a-f]*\) [A-Z][0-9]*[[:blank:]]\(.*\)$/\1 \2/p' |
		git cat-file --batch-check='%(objectsize) %(rest)' 2>/dev/null |
		awk -v max="$limit" -v exts="$exts" '
			BEGIN {
				count = split(tolower(exts), listed, /[ \t]+/)
				for (i = 1; i <= count; i++) {
					sub(/^[*.]+/, "", listed[i])
					if (listed[i] != "") video[listed[i]] = 1
				}
			}
			$1 ~ /^[0-9]+$/ && length($1) < 16 {
				size = $1
				path = substr($0, length(size) + 2)
				kinds = ""
				name = tolower(path)
				sub(/"$/, "", name)
				sub(/.*\//, "", name)
				if (index(name, ".") > 0) {
					sub(/.*\./, "", name)
					if (name in video) kinds = "V"
				}
				if (size + 0 > max + 0) kinds = kinds "S"
				if (kinds != "") print kinds, size, path
			}')"
	if [ -z "$candidates" ]; then
		return 0
	fi

	# Finishing a merge lists everything the other side brought in, and that is
	# already part of the history: step aside.
	if git rev-parse -q --verify MERGE_HEAD >/dev/null 2>&1; then
		echo "THOR media gate: skipped, because this commit finishes a merge and the files it brings in are already part of your history." >&2
		return 0
	fi

	# Paths a project allowed on purpose, found with one check-attr call.
	exempt="$(printf '%s\n' "$candidates" | sed 's/^[A-Z]* [0-9]* //' |
		git -c core.quotePath=false check-attr --stdin thor-media-ok 2>/dev/null |
		sed -n 's/: thor-media-ok: set$//p')"

	# git restore --staged needs a commit to restore from; a brand new repository has none.
	if git rev-parse -q --verify HEAD >/dev/null 2>&1; then
		have_head=yes
	else
		have_head=no
	fi
	limit_tenths=$(( (limit * 10 + 524288) / 1048576 ))
	limit_mb="$((limit_tenths / 10)).$((limit_tenths % 10))"
	found=0
	report=""
	unstage=""
	allow=""
	while IFS= read -r line; do
		kinds=${line%% *}
		rest=${line#* }
		size=${rest%% *}
		path=${rest#* }
		case "$nl$exempt$nl" in
		*"$nl$path$nl"*) continue ;;
		esac
		found=$((found + 1))
		report="$report$nl  $path$nl"
		case "$kinds" in
		*V*) report="$report      this is a video file$nl" ;;
		esac
		case "$kinds" in
		*S*)
			tenths=$(( (size * 10 + 524288) / 1048576 ))
			report="$report      this file is $((tenths / 10)).$((tenths % 10)) MB ($size bytes), the limit is $limit_mb MB ($limit bytes)$nl"
			;;
		esac
		case "$path" in
		'"'*) shown="$path" ;;
		*) shown="\"$path\"" ;;
		esac
		if [ "$have_head" = "yes" ]; then
			unstage="$unstage       git restore --staged $shown$nl"
		else
			unstage="$unstage       git rm --cached $shown$nl"
		fi
		case "$path" in
		'"'*) attr="$path" ;;
		*" "*) attr="\"$path\"" ;;
		*) attr="$path" ;;
		esac
		allow="$allow       $attr thor-media-ok$nl"
	done <<EOF
$candidates
EOF
	if [ "$found" -eq 0 ]; then
		return 0
	fi

	parkdir="$(git config --get thor.mediagate.parkdir 2>/dev/null)"
	{
		echo "THOR stopped this commit. It would add video or very large files to git:"
		printf '%s' "$report"
		echo
		echo "Nothing was committed, and your files on disk are untouched."
		echo "Why: git keeps every version of every file for good. One video or one big file"
		echo "makes the repository heavy forever, and once it is pushed it is very hard to remove."
		echo
		echo "What to do, step by step:"
		echo "  1. Take the file out of this commit. Run this, one line per file:"
		printf '%s' "$unstage"
		echo "  2. Keep the file outside of the repository, for example in a folder of its own on your disk."
		if [ -n "$parkdir" ]; then
			top="$(git rev-parse --show-toplevel 2>/dev/null)"
			echo "     Put it in $parkdir/$(date +%Y-%m-%d)_${top##*/}_<subject>/ (replace <subject> by two or"
			echo "     three words about the file) and put a short text file called STATUS.txt in that"
			echo "     folder that says what the file is and why you keep it."
		fi
		echo "  3. Run your commit again."
		echo
		echo "If you are sure a file belongs in git, allow it on purpose:"
		echo "  1. Add this line to the file called .gitattributes in the top folder of the"
		echo "     repository (create the file if it is not there yet):"
		printf '%s' "$allow"
		echo "  2. Stage that file with: git add .gitattributes"
		echo "  3. Run your commit again."
		echo
		echo "To change the rules, run one of these (add --global after 'git config' to change it"
		echo "for every repository on this computer):"
		echo "  The size limit is now $limit bytes ($limit_mb MB). For example 50 MB:"
		echo "       git config thor.mediagate.maxbytes 52428800"
		echo "  The video types it stops are now: ${exts:-none}. For example:"
		echo "       git config thor.mediagate.extensions \"mp4 mov mkv\""
	} >&2
	return 1
}
thor_media_gate || exit 1
"##;

fn refresh_block(codeindex_exe: &str, index_root: &str) -> String {
    REFRESH
        .replace("@CODEINDEX@", codeindex_exe)
        .replace("@INDEX_ROOT@", index_root)
}

/// The exact text of one dispatcher. Pure, so a test can read it without
/// touching a filesystem or a git config.
pub fn dispatcher_body(event: &str, codeindex_exe: &str, index_root: &str) -> String {
    let mut body = String::from(HEADER);
    match event {
        "pre-commit" => body.push_str(MEDIA_GATE),
        // A commit, a merge (a pull and a fast-forward fire it too) and a
        // rewrite (rebase, amend) each move the checked-out code.
        "post-commit" | "post-merge" | "post-rewrite" => {
            body.push_str(&refresh_block(codeindex_exe, index_root))
        }
        // A branch switch moves the code too, but git calls this hook for a
        // checkout of single files as well, with 0 as the third argument.
        "post-checkout" => {
            body.push_str("\nif [ \"$3\" = \"1\" ]; then");
            body.push_str(&refresh_block(codeindex_exe, index_root));
            body.push_str("fi\n");
        }
        _ => {}
    }
    body.push_str(&CHAIN.replace("@EVENT@", event));
    body
}

/// Write every dispatcher into `dir`, reporting what happened to each. A file
/// whose content already matches is left untouched, so a second install is a
/// no-op rather than a rewrite.
pub fn install_git_hooks(
    dir: &Path,
    codeindex_exe: &str,
    index_root: &str,
) -> std::io::Result<Vec<(String, HookOutcome)>> {
    fs::create_dir_all(dir)?;
    let mut results = Vec::new();

    for event in DISPATCHED_EVENTS {
        let path = dir.join(event);
        let wanted = dispatcher_body(event, codeindex_exe, index_root);

        // Compare as bytes: a stray BOM or CRLF from an earlier hand-edit must
        // read as "different", not as "already fine".
        // Written in one piece: a dispatcher cut off before its last lines would let
        // every git command of every repository on the machine fail, or skip the
        // repository's own hook.
        let outcome = match fs::read(&path) {
            Ok(existing) if existing == wanted.as_bytes() => HookOutcome::AlreadyPresent,
            Ok(_) => {
                serve::store_dir::write_always(&path, &wanted)?;
                HookOutcome::Replaced
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                serve::store_dir::write_always(&path, &wanted)?;
                HookOutcome::Added
            }
            Err(e) => return Err(e),
        };

        // On unix a hook git cannot execute is a hook that does not run. On
        // Windows the bit does not exist and git runs it through its own sh.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }

        results.push(((*event).to_string(), outcome));
    }

    Ok(results)
}

/// What wiring `core.hooksPath` did, or refused to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HooksPathOutcome {
    /// Nothing was configured before; this run pointed git at our directory.
    Set,
    /// Already pointing here. Nothing written.
    AlreadyOurs,
    /// Something else owns this setting. Left exactly as it was, and reported -
    /// taking it over would silently disable whatever that directory does.
    Foreign(String),
}

/// Decide what to do about `core.hooksPath`, given whatever git reports now.
/// Split out from the git call so the decision is testable without touching the
/// machine's real global configuration.
pub fn decide_hooks_path(current: Option<&str>, ours: &str) -> HooksPathOutcome {
    match current.map(str::trim).filter(|c| !c.is_empty()) {
        None => HooksPathOutcome::Set,
        Some(c) if paths_equal(c, ours) => HooksPathOutcome::AlreadyOurs,
        Some(c) => HooksPathOutcome::Foreign(c.to_string()),
    }
}

/// The `git` program, started without a console window.
pub(crate) fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    thor_core::process::without_console_window(&mut command);
    command
}

/// git's global `core.hooksPath`, `None` when it is not set (or git cannot be run).
pub(crate) fn global_hooks_path() -> Option<String> {
    git_command()
        .args(["config", "--global", "--get", "core.hooksPath"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|path| !path.is_empty())
}

/// Whether a `git` program can be started at all. Someone who only keeps
/// notes about a topic may never have installed it, and the installer must
/// then say that plainly instead of reporting a failed git command.
pub fn git_available() -> bool {
    git_command()
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Read git's current global `core.hooksPath`, decide, and set it only when it
/// is free. Shelling out to `git` rather than editing its config file by hand,
/// the same line `codeindex::gitutil` already takes: git owns that format.
///
/// A directory someone else configured is LEFT ALONE and reported. Taking it
/// over would disable whatever that directory does, which is the exact failure
/// this whole module is built to avoid.
pub fn wire_hooks_path(dir: &Path) -> std::io::Result<HooksPathOutcome> {
    let ours = dir.to_string_lossy().replace('\\', "/");

    let current = global_hooks_path();
    let outcome = decide_hooks_path(current.as_deref(), &ours);
    if outcome == HooksPathOutcome::Set {
        let status = git_command()
            .args(["config", "--global", "core.hooksPath", &ours])
            .status()?;
        if !status.success() {
            return Err(std::io::Error::other(
                "git config --global core.hooksPath did not succeed",
            ));
        }
    }
    Ok(outcome)
}

/// Whether `dir` is a hooks folder THOR made: the dispatchers of the nine first
/// events (`FIRST_EVENTS`, which every THOR version wrote) all start with THOR's
/// own header line. This recognises THOR's folder whichever memory it was made
/// for, and whichever version made it; a folder that is missing, empty or
/// anyone else's is not.
pub fn is_thor_made_hooks_dir(dir: &str) -> bool {
    let dir = Path::new(dir.trim());
    FIRST_EVENTS.iter().all(|event| {
        fs::read_to_string(dir.join(event)).is_ok_and(|text| text.lines().take(3).any(|l| l.trim() == THOR_HOOKS_MARK))
    })
}

/// The line every THOR dispatcher carries near its top.
const THOR_HOOKS_MARK: &str = "# Installed by THOR. This directory is git's machine-wide core.hooksPath, which";

/// Git stores this path as written. The same directory can arrive with either
/// slash on Windows, and a false "someone else owns this" would stop the
/// installer for no reason.
fn paths_equal(a: &str, b: &str) -> bool {
    a.replace('\\', "/").trim_end_matches('/') == b.replace('\\', "/").trim_end_matches('/')
}
