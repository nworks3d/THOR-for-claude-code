//! The ONE definition of "this anchor reaches this call": a Bash or PowerShell
//! command line cut into the simple commands it runs.
//!
//! WHY THIS EXISTS. A command rule is bound to a command anchor ("git push",
//! "docker exec") and forbids a literal in the call, or requires an answer in
//! it. Until this module the anchor was compared with the FIRST words of the
//! whole line, and the literal was looked for anywhere in it. Measured on the
//! owner's own transcripts: about half of the real calls a rule
//! was written for never reached it - `cd /srv && docker exec ...`, a command
//! over `ssh`, a commit message fed on a heredoc, a loop, `sudo -u root ...` -
//! while a literal that merely sat in a LATER, unrelated command of the same
//! line was refused as if it belonged to the reached one. So a command tooth
//! is now read per SEGMENT (one simple command) and per UNIT (where its
//! literal is looked for), the same way by every reader: the three hard guards
//! (`serve::guard_verdict`), serving (`serve::rank`) and the write-time proof
//! (`serve::prove`).
//!
//! SEGMENTS (`segments`). The line is scanned once: `;`, `&&`, `||`, `|`, `&`,
//! a newline, `(`/`)` and `{`/`}` end a segment; a redirect never does.
//! Quoting follows the dialect: sh single and double quotes with backslash
//! escapes, `$'...'` and line continuations; PowerShell's doubled quotes,
//! backtick escapes and here-strings. A heredoc body or a here-string is DATA
//! of its segment, never a command of its own - unless it is fed to a shell
//! (`bash -s <<EOF`, `ssh host bash -s <<EOF`, or a bare `ssh host <<EOF`).
//! Nested commands are scanned by this same scanner: `$(...)`, backticks,
//! `<(...)`, `>(...)`, and the string a wrapper runs: `sh`/`bash`/`zsh`/
//! `dash`/`ksh -c` (any single-dash flag cluster carrying `c`), `ssh
//! [options] host command...` (argv joined with spaces, as OpenSSH does;
//! options that take an argument skip it), `eval`, `powershell`/`pwsh
//! -Command`, `cmd /c` and `/k`, and `Invoke-Expression`/`iex`. Descent stops
//! at depth `MAX_DEPTH` (see "WHERE READING STOPS").
//! Arithmetic - `((...))`, `$((...))`, `$[...]` - is one word of data, read
//! as bash reads it: a `<<` in it is a shift, never a heredoc (read as one,
//! it hid every line after it), and the `$(...)` and backtick commands in it
//! still run, so they are read. Where bash reads `((cmd) )` or `$((cmd) )`
//! as commands - the paren after `((` does not close right before a second
//! `)` - so does this scanner.
//!
//! THE HEAD (`Segment::head`). The words with shell syntax taken off the
//! front: reserved words (`do`, `then`, `if`, `!`, `{`...), `NAME=value`
//! assignments, and the pass-through prefixes `sudo`, `env`, `nohup`, `exec`,
//! `command`, `builtin`, `nice`, `timeout` with their own options; then the
//! first word loses its directory and a `.exe` suffix, and git's own global
//! options (`-C dir`, `-c k=v`, `--git-dir`, `--no-pager`...) are removed.
//! An anchor reaches a segment when its words are a prefix of the segment's
//! words as typed or of its head, compared case-insensitively. An anchor is
//! tokenized once with the PowerShell dialect (a backslash is literal, so a
//! Windows path is written as typed); an anchor that is itself more than one
//! simple command keeps the old whole-text comparison against the segment's
//! own text (no such anchor carries a check). An anchor whose first word ends
//! in `.exe` reaches only a call whose program is that exact name, `.exe`
//! included (after its directory is dropped): `install.exe` never reaches
//! coreutils `install`, while an anchor written without `.exe` reaches both
//! spellings.
//!
//! THE FOLDER (`Segment::dir`). A segment runs in the folder the `cd`/`pushd`/
//! `popd` chain before it puts it in (in PowerShell also `chdir`, `sl`,
//! `Set-Location`, `Pop-Location`) - read as the shell reads each one
//! (`cd_effect`): one the shell refuses (an operand too many, an option it
//! does not know, an empty folder) moves nothing, and neither does a name
//! the shell does not have (bash has no `chdir`, `sl` or `Set-Location`) or
//! a program run in its place (`sudo cd`, `env cd`, `/usr/bin/cd`). A stack
//! rotation (`pushd +1`) or a named PowerShell stack leaves a folder no
//! reader resolves. And only a `cd` that certainly ran, and took effect in
//! this shell, moves it: the first command of its and-or list (one after
//! `&&` or `||` may not run), not one element of a pipeline of more than one
//! command and not one sent to the background with `&` (in sh both run in a
//! subshell of their own), and only until the end of the group it sits in -
//! `( ... )` (a subshell), `{ ... }`, a loop, an `if` or a `case` (which may
//! not run at all). Where that is not certain the folder stays where it
//! was: a `cd` that did not take effect must never move a command out of the
//! session's project (see
//! `guard_verdict::segment_projects`). `Segment::any_cd_dir` is the folder as
//! if every `cd` that can take effect did; a file write is judged in both.
//! A wrapper's commands start in the folder of the segment that runs them,
//! never over `ssh` (which starts somewhere else).
//!
//! THE UNIT (`Segment::unit`), where a literal or an inner trigger is looked
//! for: the raw text of the reached segment's pipeline, plus the heredoc bodies
//! that pipeline feeds, plus the text of the last `cd` before it that can take
//! effect there (a place a rule names travels with the command that runs there,
//! into a wrapper too; a `cd` inside `( ... )` ends with the subshell, and a
//! piped or backgrounded one never counts). A compound opener (`while`,
//! `until`, `for`, `select`, `if`, `case`; PowerShell `foreach`, `do`,
//! `switch`) runs to its matching closer (`done`/`fi`/`esac`, nesting counted;
//! PowerShell: the brace that closes its first body), else to the end of its
//! line. A literal is found in the unit's raw text, in its dequoted words
//! joined by single spaces, or in the segment's own head joined the same way -
//! so spacing or quoting a word never hides it, and `git -C x push` still
//! carries `git push`.
//!
//! TOKEN BOUNDARIES (`literal_at_boundary`). A literal matched against a call
//! (a forbidden literal, a requires trigger) matches only on token
//! boundaries: a side of the literal whose edge character is a letter, digit
//! or `_` needs its neighbour to be absent, whitespace, a quote, or one of
//! `; | & ( ) { } < > = , : / \`; on the right a `.` also counts when no
//! letter, digit or `_` follows it, and an escaped whitespace (`\n`, `\t`,
//! `\r`, PowerShell's `` `n ``) counts as the whitespace it writes. So
//! `--force` no longer matches inside `--force-with-lease` (it still matches
//! `--force=true`), and `ssh` no longer matches `sshKey.mjs`, `~/.ssh/` or
//! `id_ssh`, while `/usr/bin/ssh`, `C:\bin\ssh` and `printf
//! 'fix\n\nCo-Authored-By: C'` still match. A requires answer and every
//! file-content check keep plain substring matching: being strict there would
//! refuse more, never less.
//!
//! WHERE READING STOPS, AND WHAT HAPPENS THEN. The hook runs this on every
//! shell call, on text nobody controls, and a hook that crashes or times out
//! lets the call through - so a crafted call must never be a way past a rule.
//! Reading costs time and memory roughly linear in the call's length: a
//! folder, a `pushd` stack and a `cd`'s text are shared, never copied, by
//! every segment and every open group that holds them (copied, a 200 KB `cd`
//! before ten thousand open `(` cost 1.9 GB, and under a memory cap the hook
//! aborted), and where a `$(` closes and which `)` matches an arithmetic `(`
//! are found once per text (`Memo`). It stops at four limits: nested
//! `$(`/`<(`/`>(` and arithmetic are followed `MAX_NEST` deep, wrappers
//! `MAX_DEPTH` deep, all units together may hold sixteen times the call's
//! length plus 64 KiB of text, and a `cd` chain is followed to `MAX_DIR_TEXT`
//! bytes (past that its folder is one no reader resolves, so its segments
//! keep the session's project). When one of the first three stops the reading
//! short, the call is ALSO read flat (`flat_segment`): one more segment
//! holding every word of the whole call, reached by an anchor wherever its
//! words stand, with the whole call as its unit. That can refuse more than a
//! full reading would, never less, and only for calls no one types by hand.
//!
//! KNOWN LIMITS, stated rather than left to be rediscovered: a program held in
//! a variable (`& $exe`, `$D push`), a script carried as data (a here-string
//! into a variable into ssh, `base64 -d`), `docker exec c sh -c '...'` (the
//! inner string is an argument of docker, not of a shell), `xargs`,
//! `find -exec`, `su -c`, `stdbuf`, `wsl` and aliases are not descended, and
//! in `env -C dir cmd` the folder is read as the program; a script piped
//! into a shell (`cat <<EOF | bash`) is data; PowerShell `if { } else { }`
//! ends its unit at the first closing brace. A `cd` inside a brace group, a
//! loop or an `if` keeps the folder where it was after the group, even where
//! it did take effect: the conservative side for the project a command is
//! judged under. So does a `cd` run through `eval`, `command -p` or an
//! `iex`, and a `pushd -n` saves a folder no reader resolves. `cd -@` is
//! read as refused, as Git Bash refuses it (bash elsewhere accepts it).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

mod anchors;
mod calls;
mod cd_effect;
mod collect;
mod entry;
mod env;
mod groups;
mod head;
mod input_fields;
mod literals;
mod scan_constructs;
mod scan_ends;
mod scan_loop;
mod scanner;
mod search_patterns;
mod segment;
mod sites;
mod wrapped;

pub use anchors::*;
pub use calls::*;
pub use cd_effect::*;
use collect::*;
pub use entry::*;
pub use env::*;
use groups::*;
pub use head::*;
pub use input_fields::*;
pub use literals::*;
use scanner::*;
use search_patterns::*;
pub use segment::*;
pub use sites::*;
use wrapped::*;
