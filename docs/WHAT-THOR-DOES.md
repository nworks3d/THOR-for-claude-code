# THOR: everything it does to, asks of, or refuses a user and their agent

Version described: 2.5.0 (read from the repo at commit 008df2a, 2026-10-09). Source of truth for each
item: the code first, the docs second. The code wins wherever a page and the code ever disagree.
This page is the agent-facing reference; the setup steps are in AGENTS.md.

How to read an item. Every item has four lines:
- What: one plain sentence.
- Why: the real reason, with the incident or measurement where the docs or the code give one.
- You notice: what the user actually sees or feels.
- Refuse or change: whether the user can say no, and how.

Words used once, in plain language:
- "Hook" = a small automatic step Claude Code runs at fixed moments (session start, before a tool runs,
  when you send a prompt, when the assistant finishes a reply). THOR is wired in through four of them.
- "Note" = one remembered fact. A "rule" is a note that comes back at the right moment. A rule can carry
  a "check" = a small test THOR can run right now (for example "this file still contains that line").
- "Place" = the file, folder or command a note is tied to. "Binding" = when or where a note comes back.
- "Falsifier" = one sentence saying what would prove the note wrong.
- "Scope" or "project" = the folder-sized area a note belongs to.
- "Working copy" = the one folder THOR tries a rule's file checks in.

---

## A. What the install arranges

### A1. It downloads, checks and unpacks THOR
- What: install.ps1 (Windows) or install.sh (Linux) downloads the latest release, checks it against its
  published checksum, unpacks it into a "thor2" folder in the home folder, then runs the setup program.
- Why: one command, so nothing is skipped. It refuses to install an archive whose checksum does not
  match ("Nothing was installed").
- You notice: a few lines of plain output. On Windows the program files are un-blocked so Windows does
  not warn on each start; if Microsoft's C++ runtime is missing, the script stops and prints the one
  winget command to fix it. On Windows the same command is also how THOR is updated, while Claude Code
  is open: the download is unpacked into a new folder inside the install folder, and each file is then
  replaced by renaming the old one aside (name plus .old-date-time), moving the new one in and deleting
  the old ones afterwards. A running program cannot be overwritten or deleted but can be renamed, so
  its old file stays and the old program keeps running until it is started again (for the note-saving
  program that is when Claude Code is restarted); the script says so in plain words, and the next run
  deletes the leftovers. If anything fails halfway every file is put back and the script says so. The
  person is never asked to paste anything.
- Refuse or change: set THOR_HOME to unpack elsewhere; set THOR_NO_SETUP=1 to unpack only and run the
  setup yourself later. Reading the script first is encouraged (README.md:391-394).

### A2. The agent checks the machine for git, Python 3 and the C++ runtime
- What: when the AI assistant does the install, it first checks git, Python 3 and (Windows) the C++
  runtime, and installs only what is missing through winget, brew, apt or dnf.
- Why: git reads a project's code and keeps that reading fresh after a commit, a merge or pull, a rebase and a branch switch; Python is used by the
  helper scripts assistants write for a person's work. The aim is zero typing by the person (AGENTS.md:62-88).
- You notice: at most one system permission prompt (winget or sudo). That click is yours.
- Refuse or change: you can decline the system prompt; then the assistant stops and says so. Rust is
  not needed for the normal install.

### A3. It creates the memory file, once
- What: a single file (thor.db) in the per-user data folder, plus small helper files beside it. An
  existing memory is never touched or re-seeded.
- Why: a memory inside a build folder is one "cargo clean" from gone (ops/src/bin/install/cli.rs). Seeding an
  existing store would push notes into someone's real work uninvited.
- You notice: a line "created a memory at <path>".
- Refuse or change: --db puts it elsewhere. Nothing leaves your machine.

### A4. It wires four hooks into Claude Code's settings.json
- What: SessionStart, PreToolUse (every tool), UserPromptSubmit and Stop all run the same "serve hook"
  command from the THOR folder. On Windows each entry starts the program directly (a "command" plus an
  "args" list, and "onFailure": "continue"), so it works whether Claude Code runs hooks in Git Bash or in
  PowerShell, and a hook that cannot start never blocks a tool call. An older one-line entry of THOR's is
  rewritten in place on the next run (restart Claude Code once afterwards). Other systems keep the one line.
- Why: without them the memory never speaks and nothing announces it. This was caught on 2026-08-03,
  when the hooks had --db in the wrong place and every hook would have exited with an error silently.
- You notice: "connected THOR to Claude Code". settings.json is first copied to settings.json.bak (only once: an existing .bak is never replaced, so it keeps your file as it was before THOR), nothing
  that is not THOR's is ever removed, a second run changes nothing, and a hook that points at a program
  that no longer exists is repointed (reported) instead of duplicated. Claude Code's folder is found the
  way Claude Code finds it: the folder CLAUDE_CONFIG_DIR names when that is set, else ~/.claude (its state
  file is .claude.json inside that folder, else ~/.claude.json); the installer, the uninstall, doctor and
  the plan check all read that one rule. The settings file, the state file, the .bak copy and THOR's own
  files are each written to a temporary file in the same folder and renamed over the old one, so Claude
  Code (or a crash) never meets half a file.
- Refuse or change: --settings writes to another file. `install --set-connections off --db <memory>`
  removes only THOR's own four entries (the daily safety copy's entry stays), remembers the no in
  install-choices.json beside the memory, and a later plain install says so in one line and wires nothing;
  `--set-connections on` puts them back, and `doctor` then says "OK: you chose ..." instead of a PROBLEM.
  One THOR per computer account: installing another memory while Claude Code is connected to a different one is
  refused before anything is written, naming that memory; `--move-to-this-store` moves the four entries (and
  the note-saving connection) to the new memory and leaves the other memory as it is. Uninstalling removes
  every THOR entry whatever memory it names.

### A5. It refuses to install hooks that cannot work
- What: before writing hooks it checks that the "serve" program exists and actually starts
  (serve --version). If not, nothing is set up.
- Why: a hook pointing at a missing or blocked program fails open: the assistant carries on and THOR is
  silent forever. This used to be a warning; since 2026-08-14 it is a refusal because the warning hid in
  the middle of success lines (ops/src/bin/install/dispatch.rs). Windows Smart App Control and antivirus can block
  unknown programs.
- You notice: "NOTHING WAS SET UP" with the one reason. THOR never changes your Windows security settings.
- Refuse or change: no override on purpose; allow the program in Windows Security and rerun.

### A6. It registers the "note-saving" connection (tool server)
- What: it adds an entry called "thor" to ~/.claude.json so the assistant gets sixteen tools: fourteen for
  the work memory (remember, revise, retract, resolve, pin, unpin, get, lookup, history, mark, status,
  search_code, where_used, outline) and two for the personal library (library, shelve).
- Why: without it the assistant could read the memory but never write to it.
- You notice: "gave your assistant a way to save notes". Both config files are backed up first.
- Refuse or change: --no-mcp installs a read-only memory on purpose; --mcp-json writes to a project's own
  .mcp.json. Takes effect only after a restart.

### A7. It points git at a shared set of hooks for every repository
- What: it writes small dispatcher scripts into a folder beside the memory, one for each of the 26 kinds
  of hook that git looks up by name (githooks(5), git 2.55), and sets git's global core.hooksPath to it.
  After a commit, a merge or pull, a rebase and a branch switch the matching hooks refresh the project's
  code reading. Every dispatcher then runs that repository's own hook of the same name with the same
  arguments, so what a repository already has keeps working. Two kinds get no dispatcher on purpose:
  push-to-checkout (git runs a hook of that name INSTEAD of its own working-tree update after a push, so a
  file that only passes control on would break that for everyone; a repository's own hook of that name
  does not run under the shared folder) and fsmonitor-watchman (git runs the program named in
  core.fsmonitor itself, never through the hooks folder, so nothing goes quiet). A kind that a newer git
  adds is not covered until it is added to the list. A repository that sets its own core.hooksPath is not
  covered at all: that setting wins over the machine-wide one, so THOR's hooks (the code refresh and the
  media gate of A7b) do not run there, and THOR does not change that repository's setting.
  `git config --show-origin core.hooksPath` run in the repository shows which one is in force.
- Why: an index three days behind made 83 percent of "who uses this" answers point at a wrong line,
  against 0 percent when fresh (see the top of githooks.rs). A naive hooksPath would silently switch off a
  repository's own pre-commit gate, so every dispatcher hands control back.
- You notice: two lines ("told git to use them", "your own git hooks keep working"). If git is not
  installed this step is skipped with a friendly line.
- Refuse or change: if you already had a global core.hooksPath, THOR leaves it alone and says code
  search will not auto-refresh until you sort it out. `install --set-git-hooks off --db <memory>` unsets
  it when it is THOR's, remembers the no, and a later plain install wires nothing (`on` wires it again);
  `doctor` then shows a NOTE, not a PROBLEM.

### A7b. The pre-commit one of those hooks stops video files and very large files (the media gate)
- What: before it hands control to the repository's own pre-commit hook, the dispatcher looks at what is
  staged right now and refuses the commit when a staged file is a video (ending mp4, mov, mkv, webm, avi
  or m4v, capitals included) or is larger than 25 MB (26214400 bytes). It reads the index, so it also
  catches `git add -A`, `git add .` and `git commit -a`, which stage files the command never names. It
  prints every refused file with the reason (video type, or its size against the limit) and the steps to
  take: unstage it with `git restore --staged "<file>"` (`git rm --cached` in a repository with no commit
  yet), keep it outside the repository, commit again. Nothing is committed and no file on disk is touched.
  A path with the git attribute `thor-media-ok` set (a line `<path> thor-media-ok` in .gitattributes, the
  path in double quotes when it has a space) is let through. The settings are plain git config, global or
  per repository: `thor.mediagate.enabled` (`false` switches the gate off), `thor.mediagate.extensions`
  (the video endings, space separated, default `mp4 mov mkv webm avi m4v`), `thor.mediagate.maxbytes`
  (a plain number of bytes, default 26214400) and `thor.mediagate.parkdir` (optional: a folder the refusal
  suggests parking the file in, as `<parkdir>/<YYYY-MM-DD>_<repo>_<subject>/` with a STATUS.txt).
- Why: a 26 MB 4K video went into a repository with `git add -A` and was pushed. A rule about command
  text cannot see what `git add -A` stages, and git keeps every version for good, so a file added once
  makes the repository heavy forever. The check costs about seven short processes per commit (one
  `git cat-file --batch-check` reads every size at once).
- You notice: nothing on a normal commit; on a refusal a message in plain words that names the files. It
  never mentions how to skip the hook. Limits on purpose: a removed file is never refused, a rename counts
  as a new file, a submodule is skipped, a commit that finishes a merge is not checked (its diff lists
  everything the other side brought in, which is already in the history; one line says so), a file stored
  with Git LFS needs `thor-media-ok` on its attribute line (the staged pointer is small but the ending is
  still a video), and a name with a double quote, backslash, tab or newline is shown by git in quotes with
  escapes and printed that way. It fails open: a missing helper program (sed, awk, git cat-file with
  formats) finds nothing and the commit goes on. It needs the shared hooks of A7, so it is not active
  where another tool already owns core.hooksPath, nor in a repository that sets its own core.hooksPath,
  and an existing install gets it by running the
  installer once more (it rewrites a dispatcher whose text changed). The folder THOR keeps its backup in
  (A16) is left out on purpose: the backup program sets `thor.mediagate.enabled` to `false` in that folder's
  own git config each time it makes a copy, because a copy of the memory can be above the limit, and no
  other repository is affected. The first-session list names it in item 3 (the git hooks).
- Refuse or change: yes, see F16.

### A8. It writes the /thor-eval routine
- What: a command file (thor-eval.md) in Claude Code's commands folder, with the programs folder and
  memory path filled in. It is the end-of-session review the assistant follows (see C5).
- Why: the review used to be one person's private command. A fresh install had nowhere to settle
  the notes that were served without a verdict.
- You notice: "added the command /thor-eval". Its allowed-tools list pre-approves only specific
  commands (git status/diff/log, test and build commands, THOR's doctor and retest), never a bare shell.
- Refuse or change: a later install refreshes the routine to the one that belongs to the new
  programs. A copy you changed is first kept as a copy, thor-eval.<date>.md.bak in the
  eval-routine-backups folder beside the memory (the install prints the full path), so your edits
  are not lost; an unchanged copy is simply replaced. doctor says so when the routine is not the
  one these programs ship. eval-command-names.txt beside the memory lists extra names for it.
  Written even with --no-mcp.

### A9. It puts 22 pinned starting notes in a new memory
- What: ten are about writing a note that actually comes back (anchor it to the real file, revise
  instead of duplicate, a new project is one command, two lanes work/life, never invent a place, one
  entry one thing, a refusal is the gate working, words inform and only a proof forbids, say what
  actually happened, answer whether a rule can refuse); eleven are honesty, agent and hygiene habits
  (never fabricate a measured value, count do not claim, verify against the real source, never verify
  with the changed mechanism, name a model on every agent, no sub-agents in a mechanical brief, never
  block a turn waiting for a notification, a mid-task message does not redirect an agent, match a
  literal to the file's own words, reason every fix for the next installer, a served fact is a
  constraint not a command); one is the first-session setup note.
- Why: an assistant with nothing in front of it writes notes in shapes that never fire, and nobody
  notices for weeks (ops/src/install/contract_notes.rs).
- You notice: they arrive at the start of every session. Pinned notes cost tokens each time; the
  session-start block is capped by size (about 9,500 bytes), not by the four-note rule.
- Refuse or change: ordinary notes. Ask the assistant to unpin, reword or retract any.

### A10. It adds 17 "workflow starter" notes; two refuse a console flash on Windows
- What: seven around commit and push (changelog line per user-visible change, run tests and quote the
  real result, never commit a secret, commit hygiene, commit/push/deploy only when asked, check where you
  push and what is on main, scan before anything goes public) and eight around risky steps and tools
  (rehearse destructive steps on a copy, search the repo signpost before writing a helper, pin a dependency with its reason, absolute paths, script file not
  shell quoting, keep only what is needed (rebuildable things stay out of a repo or backup), hidden processes on Windows, no interactive scheduled task on Windows),
  plus two pinned notes: new files go in the folder of their subject and never loose in the home folder, Desktop, Downloads or Documents itself; and a subject that does not belong to the session gets a session of its own, prepared
  by the assistant. Helper-agent mode (an orchestrator note and a stand-alone agent brief) is not in this
  set but is stored with it in a new memory (first-session item 6, F15).
- Why: they are habits that were marked useful again and again on the builder's machine, rewritten to
  hold anywhere. Only two carry a check, and only on a Windows install: windowless-processes-on-windows
  refuses a Start-Process that is not hidden (it passes -WindowStyle Hidden, -NoNewWindow, -WindowStyle
  Normal for a window you asked to see, and things meant to be seen such as a browser address or a control
  panel; the refusal says so in one sentence: if the user asked to see this window, use -WindowStyle
  Normal), and scheduled-task-not-interactive refuses schtasks /create with /it. Both exist so an agent
  never flashes a console window. All the others stay plain notes: seven other candidate checks were
  replayed over 145,976 recorded calls and every one refused legitimate work (for example a --no-verify
  ban refused 11 legitimate commits), so a new user never gets a false block from a note they did not
  write (ops/src/install/starter_pack.rs, the TEETH paragraph of workflow_starter_pack).
- You notice: each arrives right before its step (commit, push, delete...), once per
  conversation. Apart from the two Windows teeth they can never refuse anything. A changelog is only
  created when you said yes to the changelog question (first-session item 12, F13). Commit/push/deploy/install/delete moments are covered.
- Refuse or change: tell the assistant to remove any; it retracts them with a reason.

### A11. It writes a reply rulebook with six rules
- What: guard-response-rulebook.json beside the memory, only if none exists. The six: open result-like
  replies (md5, commit, test result...) with a plain summary (from 600 characters), do not ask the user to check what you can check
  yourself, no reflexive disclaimers, an answer over 1000 characters of its own words (quoted lines and code blocks not counted; unless the question really needs more) is
  said once at your next prompt, and a
  claim of "checked" needs a real look this turn, and a claim that EVERYTHING was checked ("alles nagekeken",
  "everything checks out") is held unless it says what it covered. All six are block tier (no tier means block);
  the last two hold the turn, the other four hold nothing and are said once at the next prompt (`on_break`).
- Why: so the end-of-reply check has something to check from the first session instead of silently
  checking nothing. The content is a neutral example, not the user's choice.
- Language (first-session item 8, opt-in): nothing about language is checked until the owner names one
  (`install --set-language nl|en|de|fr|es|off`, kept in thor-mode.json beside the memory). Then a reply for the owner
  that clearly reads as another of those languages (plain prose of 200+ characters and 30+ words, code, quotes, paths
  and helper reports left out, decided by counting function words) is sent back once to be rewritten. The owner's last
  prompt is not consulted, so it also works right after an English machine message.
- You notice: see C4. Some trigger words are Dutch ("gepusht", "kun je checken"). On every
  prompt you type your assistant also gets one short line with the length limit of the
  length rule (read from the rulebook itself, nothing when the rule is not in your
  file), so an answer is short the first time instead of being written twice.
- Refuse or change: `install --set-reply-rules off --db <memory>` sets the whole file aside (your own
  edits are kept and come back with `on`) and remembers the no, so a later plain install does not write it
  again; to change one rule, edit its reminder line or delete its entry. Never overwritten once present. One more field is available but no rule uses it in the file:
  `expected_language` (nl, de, fr or es) makes a rule fire on a reply that clearly reads as English when your last prompt
  was in that language (see thor2/README.md for the exact reading; off unless you add such a rule).

### A12. It settles the bug-reporting mode
- What: writes thor-mode.json = "release" (on every build) unless a mode is already set, and closes bug
  candidates left by an earlier build.
- Why: THOR finds some bugs in itself and may offer one per session to be written up for the public
  THOR repository (see E9). With no mode on file it offers nothing at all.
- You notice: "if THOR finds a bug in itself, your assistant may offer to report it... nothing is sent
  without your yes".
- Refuse or change: install --set-mode test only shows the write-up and pushes nothing (the
  maintainer's machine); no mode file = no offers.

### A13. From inside a git project it reads the code and opens the project
- What: reads the project's source once into a code index (so search_code, where_used and outline
  work), records the project in the memory, and registers this checkout as the project's working copy.
- Why: so the first note of a project is never refused as an unknown collection (measured 2026-08-18
  and 2026-09-09: a newcomer who followed the page got a silent half-install), and so a rule's file check
  has one folder to be tried in.
- You notice: "read this project's code, N file(s)" and "+ registered its working copy: <folder>".
  Idempotent: a second run reads nothing again.
- Refuse or change: no code reading outside a git folder (a plain folder becomes a topic, A15). Without
  git on the machine this step is skipped.

### A14. It names the project after the folder, and will not rename it
- What: the project is named after the folder (or the first line of a .thor-project file). --project
  writes that file to give another name.
- Why: renaming a project's scope would strand every note filed under the old name, invisibly.
- You notice: nothing, unless you pass --project; then a refusal if the folder already has another name.
- Refuse or change: only the owner names a project; the assistant may not invent one (see B2).

### A15. A topic folder for a subject, not for code
- What: "install --topic" run inside a plain folder (a kitchen renovation, a thesis) gives it its own
  memory. It adds one hidden file, .thor-project, and touches nothing else. No git needed.
- Why: not everyone is a programmer. Everything said in that folder is remembered for that topic only.
- You notice: "now a topic". Code search is not available there; the assistant reads the files itself.
  A file check on a rule still works against the folder's real files.
- Refuse or change: your home folder, Documents, Desktop, Downloads themselves and a whole drive are refused as too broad (a folder inside them is fine).
  "install --register-root" does only the registration.

### A15b. After the welcome it offers to put earlier work in order
- What: once the welcome is answered, the assistant runs "serve inventory" (read-only: it reads the
  transcripts of your earlier Claude Code sessions under ~/.claude/projects and lists, per session, the
  folder, the dates, the first thing you typed and the files it wrote, plus the loose files in the home
  folder, Desktop, Documents and Downloads; "serve inventory --digest <session>" prints one session as
  short text with anything that looks like a secret blanked out). It groups them by subject and sends ONE
  numbered proposal: a fixed folder per subject, the files that go in it, what it remembers from the old
  conversations. On a yes it runs "install --tidy --plan <file>": each folder is made if needed and gets
  its own memory exactly as "install --topic" does, and each file is moved in. It then stores the lasting
  facts of the old conversations in that subject's memory and, in the Claude desktop app, groups the old
  conversations per subject in the sidebar. Each accepted subject other than the one this conversation is in gets a
  conversation prepared with a one-click card: you never open or pick a folder by hand.
- It cannot be skipped: a new memory also carries a pinned note, order-earlier-work-once. Once the welcome is
  answered, THOR holds the end of every turn (not the turn that ends on the proposal itself, not a helper's,
  not a headless run, not a copy) until it finds the step settled, and the note cannot be retracted, rewritten
  or unpinned before. Only ONE conversation owns this step and is held for it (the first one held for it); any other
  conversation gets one plain line and is never held, unless the owner has been quiet for 30 minutes, when the next
  conversation that ends a turn takes it over. The weekly check never waits for it: this note is not one of the rules the check judges. Only evidence THOR checks itself settles it: "serve inventory" finding nothing to order
  in the real transcripts folder (it writes that record itself; a conversation the desktop app ran without a
  folder and that left no file that still exists counts as nothing to move, and is only marked as such in the
  listing), "install --tidy" run after the person's answer (it leaves its record also when every file already
  lay in its folder and nothing had to move), or, for what the person refused, a Report order-earlier-work-answer quoting their own words, which
  THOR must find in a message they typed after the proposal (the proposal is the first message with a numbered
  list after the assistant ran the inventory, read from the session record; nothing is added to it; a
  bulleted, bold, quoted or table-shaped numbered list counts too). The quote must be one whole message the person typed after the proposal (not a piece of it), in any words or language (THOR keeps no list of refusal words); a quote that names item numbers refuses only those, and a partly refused answer needs both. A question is not the answer, a tidy run counts only when at least one folder of its plan was accepted, and a loose file that vanished without a tidy run keeps "nothing to order" from being believed. An existing
  memory never gets the note.
- Why: a new user's first complaint was that Claude puts everything randomly everywhere. New files now
  have a fixed place per subject (the pinned starter note files-go-in-the-folder-of-their-subject).
- You notice: one message with a numbered list after the welcome; nothing at all when there is nothing
  to order. No file is ever deleted or overwritten (a taken name gets " (2)", " (3)"). A file that already lies anywhere inside its subject folder stays where it is. A file outside your
  home folder, in a program's own folder or inside a git repository is left where it is. The home folder,
  Desktop, Documents, Downloads, a drive root, application data and program files are refused as folders,
  with a plain reason, and the next item still runs. Every move goes in an undo log (tidy-<date>-<n>.json
  beside the memory).
- Refuse or change: "2 no, because ..." leaves one subject exactly as it is (the reason is recorded in
  owner-setup-answers). Ask the assistant to put it all back: it runs "install --tidy-undo", which moves the
  files of the newest tidy-up back without overwriting anything (the folders and their memory stay).

### A16. Backup is a first-session choice (item 10); the install arranges none
- What: THOR has a backup program (backup.exe) that exports the memory to a git repository, with a
  remote called "nas" preferred, and doctor reports where the last copy went (for a local copy it says
  "on this computer only" and that a copy that stays here does not survive a dead disk). A fresh install makes no
  backup and wires no hook for it: nothing is backed up until you choose, at the first session (item 10)
  or later. The choices are install --set-backup local|<place>|off. "local" is a git folder beside the
  memory (backup-repo) with no remote, so nothing leaves the machine; a place (a NAS folder, another
  computer, a private repository) becomes a remote called "nas"; "off" removes only the one
  SessionStart hook that runs the backup, and copies already made stay. Choosing wires that hook
  (it runs at session start, at most one copy a day) and makes a first copy at once to prove it works.
  The backup folder is exempt from the media gate (A7b): a copy of the memory is cut into files of up to
  50 MB, and the gate would refuse them, so the folder's own git config gets `thor.mediagate.enabled=false`
  when you choose and again before every backup commit.
- Why: the log is append-only and a lost file is gone. On 2026-10-01 a backup silently failed for days
  because the log passed GitHub's file limit.
- You notice: nothing until you choose, because no hook or schedule for it is written by the install.
  After you choose, one line says the first copy worked, or says plainly that it failed and why.
- Refuse or change: do not choose, or choose "off" (install --set-backup off). See "Backup" in AGENTS.md;
  restore with backup --restore-from.

### A17. It asks for one restart and a first conversation
- What: Claude Code reads hooks and tools at startup only, so the person must close it fully and reopen.
  The first session then finishes setup on defaults (see C1).
- Why: until the restart nothing installed is running.
- You notice: one sentence from the assistant. It is the one thing the install cannot do for them.
- Refuse or change: no. Until you restart, THOR is inert.

### A18. Optional: a read-only copy on a second machine, of everything or of a selection you choose
- What: only when you ask for it, with install --copy-from <your backup> (or the same values in the
  environment variables THOR_COPY_FROM, THOR_COPY_SCOPES, THOR_COPY_GLOBAL, THOR_COPY_WHOLE that the one-line download
  passes on). Instead of making a memory of its own, the install builds a read-only copy from your
  backup, writes a small marker file (thor-copy.json) beside it that makes every hook read-only, connects
  the four hooks and the reply-tidying file (the main machine's own file only for a copy of the whole memory; a selective copy keeps the small default one, because the main machine's can name its owner and other projects), and registers nothing that could write: no note-saving tool,
  no machine-wide git hooks, no /thor-eval. You can name the projects the copy holds (--scope, repeatable)
  and whether it holds the general rules (--include-global); with neither you get the project of the folder
  you ran it in, and --whole-memory (or THOR_COPY_WHOLE=1 in the one-line download) copies everything and
  wins over a project choice, so use it only on a computer you trust, never a work or company laptop (it holds every project's notes and the records of what fired; the personal library file is never copied, by either kind of copy). In a selective copy the items of every other project, refusal records and the "where it fired" text of served records are not in the copy file at all.
  A selective copy has a hash chain of its own, so doctor can verify it. The choice is remembered in the
  marker and repeated by every later refresh (sync pull). The refresh runs by itself at session start, at
  most once an hour, builds a new copy beside the old one and swaps it in only when it is complete.
- Why: a laptop, possibly a company's, should get the part of the memory it needs and nothing else, with
  no way for its hooks to fork the one log.
- You notice: a long summary at the end of the install, "This machine runs a copy of the memory ... It holds
  only: ..." at each session start, and a "copy:" line in doctor with the selection, the age of the last pull
  and the number of items. Doctor warns when the last successful pull is older than three days, when the
  last refresh failed, when a changed selection is not applied yet, and when the backup source is a git
  clone on the same machine (it holds the complete memory).
- Refuse or change: do not use the flag. To go back to the whole memory: sync pull --whole. To stop being
  a copy, delete the folder of the copy and follow "Remove THOR completely" in the README. An existing
  memory that is not a copy is never replaced.

---

## B. What THOR requires or enforces when notes are written

### B1. Projects are scoped by folder name, automatically
- What: every project has its own memory; one project's notes do not appear in another.
- Why: without scoping every search competes with projects you were not asking about, so THOR gets worse
  the more you use it (README.md:489-492).
- You notice: nothing; notes just stay in their project.
- Refuse or change: --project / .thor-project overrides the name; it refuses to change an existing name.
- One name, one spelling: a name that differs from an existing project only in case, spaces or hyphens
  ("Acme tool tracking", "Acme-tool-tracking") is the same project. A folder is resolved to the spelling
  the memory already has (the exact one first, else the one with most items); a plain folder with no
  repository and no marker, named like a project, belongs to it; a write that would file under a second
  spelling is refused with the spelling to use. Nothing stored is renamed or merged. doctor names the
  pairs that already exist, with the one thing to do (tell the assistant which spelling to keep).

### B2. Nobody but the owner opens a new project, shelf or place
- What: a write that would open a new collection is refused unless the owner named it; the assistant
  must repeat the owner's exact word (new_collection_named_by_owner). Library shelves work the same.
- Why: twice in two days (store of the owner) a personal register was filed under a name nobody chose,
  and a reminder in a tool description did not change that; a gate did (mcp/src/collections.rs, refuse_a_new_collection).
- You notice: the assistant asks "what should the new one be called?" instead of filing it.
- Refuse or change: you can name it; you cannot make the assistant skip the question.

### B3. One working copy per project
- What: a project is registered at exactly one checkout. A second copy (a clone) is refused, naming the
  registered folder. A registration moves only when the old folder no longer exists.
- Why: file checks must be tried in one known folder, not in whatever folder the session stands in.
- You notice: a refusal that says "go to that folder" or "moving a registration is the owner's call".
- Refuse or change: remove or rename the old folder yourself, then rerun. No assistant can move it.

### B4. A rule must be able to come back (binding required)
- What: a rule or orientation needs a moment (an action like push), a target (a real file, command,
  host...) or "always". Refused: no binding; only a symbol (a function name) as the anchor; wildcards,
  "." or bare names like main.rs; a costly or irreversible rule bound only to a project name; a NEW
  binding to the moments "answer" or "claim_done", which nothing fires.
- Why: a rule that cannot fire is invisible from every surface. Measured: 1794 of 2369 fireable items had
  never fired, 1067 anchored to a symbol only; 13 weighted project-only items, 6 never served.
- You notice: a refusal that says exactly what to change.
- Refuse or change: no override; bind it elsewhere, or ask the owner whether it must come along in every conversation (pinning is his call alone and pinned notes cost tokens each session).

### B5. A rule needs a falsifier
- What: one sentence naming what would prove the rule wrong. Without it the write is refused.
- Why: rules never expire, so this is the only thing that ever says one went stale.
- You notice: a refusal asking for it.
- Refuse or change: no. (Archive material such as reports does not need one.)

### B6. At most 300 characters, no line numbers, no expiry, no source file in a global rule
- What: a rule is at most 300 characters; its text may not name a line number; a rule never carries an
  expiry date; a rule with no project may not name or anchor to a source file.
- Why: four notes of 300 characters is the 1200-character block budget. Line numbers were wrong within a
  week in 3 of 3 cases. A global note naming guard.rs was handed to unrelated projects (the owner's store held 421 global
  rules; 27 were anchored at a source file).
- You notice: the refusal says how far over you are and offers the cheapest cut (reworded after about
  17 rewrites in one day, model/src/gate/shape.rs).
- Refuse or change: no; long reasoning goes into a separate Report.

### B7. A check's literal must be named in the rule's own text
- What: if a rule carries a check on a text fragment (a "literal"), the rule's words must contain that
  fragment. A non-ASCII glyph is named by its code point (U+2014 for an em dash). THOR also builds checks
  from the rule's own text (a flag in backticks after a command); a rule whose own words make a check that
  bites is refused until that check is hung.
- Why: a check has to say in its own words what it refuses, or nobody reading the rule knows what it does.
- You notice: a refusal such as "Hang it: check_kind forbidden, check_literals ['--force']".
- Refuse or change: only via the three dispute arguments (B10); never widen a rule to catch more.

### B8. A place shows at most four notes (the four-per-place limit) and three exits
- What: a file, folder or command shows at most four notes in one block, 1200 characters in all. Writing
  a note onto a place that already holds as many as can ever show is refused (heavier rivals, and lighter
  ones too). The refusal lists every occupant, its weight and whether it can refuse, and three exits: fold
  two that say the same, move one to the narrower place it is really about, or retract a stale one with a reason.
  A host that more than four notes are bound to is listed as a crowded place in the weekly check as well.
- Why: measured on the owner's store: the worst place held 38 notes for 4 seats, and 239 of 698 eligible
  notes were never shown anywhere (CONTRACT.md R1/R2). A memory fills with advice nobody sees.
- You notice: the assistant has to tidy before it can store. It is never turned into a question for you.
- Refuse or change: a true check is never thrown away to get past it. A "crowded-on-purpose" tag keeps a
  deliberately crowded place (eval-command.example.md:590-593).

### B9. A repeat of an existing note is refused
- What: a note whose text is a near-copy (word overlap 0.8) of a live one, or whose key equals an existing
  key, is refused: revise the existing one.
- Why: two copies take two of the few seats and the older one keeps being served.
- You notice: "this is a near-duplicate of <id>; revise it".
- Refuse or change: no.

### B10. Disputes and weakening need a written reason
- What: to answer a refusal that is right about the check but wrong about your rule you may use
  legitimate_calls, may_change or accept_refusing, each only together with "because" (one sentence,
  at least 20 characters). Weakening a rule that has teeth (clearing or changing its check, lowering
  severity, dropping a binding, narrowing its reach, removing a flag from its text, turning it into a
  report) also needs a because, as does retracting.
- Why: a wrong dispute turns a rule that bites into a note that can never refuse, hidden until someone
  audits: 7 of 11 disputes saved on 2026-10-07 were wrong.
- You notice: the write is refused without a reason; the reason is kept in the item's history and shown
  in doctor and in the evaluation.
- Refuse or change: no override; the reason is the price.

### B11. A check that would refuse too much is refused
- What: a check that would refuse more than half of at least five real earlier calls it reaches is
  refused as too broad, listing those calls. accept_refusing names one of them when refusing them is the
  point (a "never push until I say" ban).
- Why: a rule that blocks legitimate work is the most expensive thing this system can do.
- You notice: a refusal with the real calls listed.
- Refuse or change: narrow it, or accept_refusing with a reason.

### B11b. A rule yields when you asked for the step yourself
- What: a refusal by one of your rules says how it yields. Your assistant gives your whole message, quoted
  behind the words `owner asked:`, either inside the repeated step (a command, a helper's brief) or, for a
  step with no room for it such as a file edit, in a line of its own right before repeating the step
  unchanged. THOR checks that the quote is one of the last two messages you typed and lets the step through,
  once.
- Why: on 2026-11-30 a rule "never start a visible window" stopped a login page its owner had just asked
  to see. A rule is there to stop the assistant from drifting, not to stop you.
- You notice: nothing extra is asked of you. Every step let through this way is listed in the next
  weekly check and by `doctor`, with the rule, the step and your words, so you can see when your words
  were used for something you did not ask.
- Refuse or change: a rule tagged `owner-approval` (one that asks for your go-word) never yields this way,
  and neither does the protection of THOR's own files.

### B12. No secret tokens in a note
- What: every note (its text, falsifier, key, tags, anchors and check) and every other argument of a
  writing call (a reason, a disputed call, a place) is scanned for token shapes (Stripe-style keys, GitHub
  tokens, Slack, AWS keys, tskey-, sk-ant-, AIza, JWTs, PEM private-key headers) with minimum lengths.
  A hit is refused, showing only the four characters every token of that shape starts with and its length.
- Why: the log is append-only and the backup copies every write, so a stored secret can never be removed,
  only rotated. Write where the secret lives instead.
- You notice: a refusal that says to rotate it if it was real. Doctor warns if an old note already holds one.
- Refuse or change: no override at all. Passwords, "key" as a word and commit hashes are not scanned.

### B13. Notes that contradict a live note, or sit next to a note whose proof has gone false
- What: a new check that demands the exact opposite of a live check on the same file is refused; adding
  a note to a place that holds a note whose own proof now comes out false is refused until that is settled.
- Why: contradicting checks make a memory untrustworthy; stale proof next to new notes is how a memory
  stops being worth trusting.
- You notice: a refusal naming the other note. Only the place you touch, never a backlog elsewhere; never
  on a correction or a removal.
- Refuse or change: settle the other note first (revise or retract with a reason).

### B14. Every rule is tried the moment it is written: RULE, NOTE or REFUSED
- What: remember, revise, pin and unpin run each rule's check (and any check its words imply) through
  the same guard the hooks use. RULE = the check refused the forbidden call and let ordinary ones
  through, so it is stored with its check. NOTE = no check holds, so it is stored without one and can only
  inform (most rules end here). REFUSED = nothing written, one fix named.
- Why: the earlier "answer this question or add a reason tag" gate was removed on 2026-09-28; the trial
  decides. Words alone can inform, never forbid. Only a check that runs and holds right now may block.
- You notice: the reply says which of three happened and "teeth: wired, not proven" or "proven guard".
  "Proven" needs evidence from reality (a verified real refusal, or the literal in the committed file).
- Refuse or change: no.

### B15. A file check needs the project's working copy
- What: a check on a file is tried in the registered working copy. Written inside the project before
  it is registered, the rule is refused with the one command to run. Written from elsewhere, it is stored
  as a note with the check pending (doctor lists it; "serve retest --id <id> --apply" tries again).
- Why: THOR will not trust a check against a random folder.
- You notice: a refusal naming install --register-root.
- Refuse or change: register the project (A13, B3).

### B16. The owner's go is the owner's to type
- What: a rule tagged owner-approval is answered only by the owner's own message typed in this
  session within the last 12 hours (a message with "no", "not" or "first" in it is no go). The assistant writing the word in its own call, a helper's report or quoted text does
  not count; if the transcript cannot be read, it refuses (fail closed).
- Why: so a command like "send the e-mail" or "touch the live server" cannot be self-approved.
- You notice: the assistant stops and asks you to say the go word.
- Where his words come from: THOR's UserPromptSubmit hook writes every prompt he types, with secrets
  blanked, into its own file beside the memory (`owner-prompts.jsonl`). Every check that accepts his
  quoted message (an unpin, a pin on his word, loosening a rule that needs his go, a pin that does not fit
  the full start block, the answer to the earlier-work step) needs the quote in that record AND in Claude
  Code's saved conversation, with the last messages of both in the same order. A line only in the saved
  conversation counts for nothing, and when the record holds nothing the refusal says his message must
  arrive through a normal prompt. A prompt is recorded only in a session a person reads: the desktop
  app, the terminal `claude` and the IDE extensions are; `claude -p` and the SDKs (`sdk-cli`, `sdk-ts`,
  `sdk-py`) are not, unless Claude Code marks the session with `CLAUDE_CODE_SESSION_ATTENDED=1`. A child
  process an assistant starts with a forged environment is not seen. A shell command that runs THOR's
  `serve ... hook` is refused, also behind `timeout`, `env`, `nice`, `stdbuf`, `time`, `sudo`, `doas`,
  `xargs`, `find -exec`, `bash -c`, `cmd /c`, `Start-Process`, `cargo run -- hook` and
  `[Diagnostics.Process]::Start`, because it would forge a record, unless the run carries `--no-record`,
  `--diagnose`, `--help`/`-h` or `--version`/`-V` (exactly the flags `serve` honours; a probe: it writes no owner record, starts no evaluation and
  moves no setting-file record); `cargo test -p serve hook`, `grep serve hook`
  and `npx serve` are not refused (`serve` is not THOR's program there). A bare `serve hook` (any program on the search path called `serve` with the word `hook`) is refused all the same, because THOR's program cannot be told from it by name. A script file, a variable that
  holds the program, and a copy under another name are not seen. An answer that does not name the note
  counts only after an assistant question about exactly that one note: the sentence with the question
  mark (or the sentence right before a short question such as "Mag dat?") must name the note and what
  is done to it (unpin, retract, remove, loosen, in nl, en, de, fr or es), and the answer must be no
  refusal ("nee", "no", "niet", "not", "first", "wait" and the like). A note id matches as a whole
  word, in any case and with zero-width characters taken out. The go-word of a requires rule is checked against the same record: it counts only when the message is in THOR's record and the saved conversation agrees. Only the ids of live notes count as "another note" in that question.
- Refuse or change: you say it; nothing else works. You can also change or lift such a rule from any
  session: ask for it in your own message, the assistant revises or retracts the rule with your whole
  message quoted, and THOR checks the quote against what you typed. Without it, anything that loosens
  the rule is refused; narrowing it needs no quote.

### B17. Reports, open points and the first-session note are protected
- What: an evaluation report can only be filed through THOR's own tool in the session that ran the
  evaluation; its machine-written part cannot be edited. An agent cannot file, tag or remove an "open
  point". The first-session note cannot be retracted until the owner's answers are on record. Reports and
  other archive material must have a project (except the setup answers and bug outcomes).
- Why: a report that decides whether a turn may end must be read from the log, not taken on the agent's
  word. A report with no scope falls on a pile nobody opens (603 of 2134 on the owner's store).
- You notice: refusals naming what to do instead.
- Refuse or change: no.

### B18. A rule about what the assistant says cannot carry a proof
- What: the gate watches files and commands, and an answer is neither. Such a rule belongs in the reply
  rulebook, tagged answer-guard:<entry-id>.
- Why: only a check can refuse; words in a reply cannot be checked by the file gate.
- You notice: the rule stays a note.
- Refuse or change: add an entry to guard-response-rulebook.json.

### B19. Writes on a read-only copy are queued, not applied
- What: on an optional replica (a copy on a NAS or server), every write tool answers "queued for the main
  machine"; the main machine applies it later and the write gate may still refuse it.
- Why: if the copy wrote to its own log, the two logs would fork, with no way back except rebuilding.
- You notice: "queued" means success; do not retry.
- Refuse or change: not installed by default.

### B19b. The weekly check on a copy that is connected to the replica
- What: a read-only copy, in a session that has the replica connector's tools, is asked the weekly check at
  its Stop, by the main machine's rhythm and with its own instructions. No address is needed: the session has
  the tools when its own transcript shows it (a call of a THOR tool, a "queued for the main machine" reply, or
  a tool list naming THOR's tools), or when the copy is wired to a connector (`thor-copy.json` has a
  `connector` text, or Claude Code's `thor` tool server is an http one). The report is filed through the
  connector (queued like any write). At the next Stop the copy reads the session's own transcript, confirms
  the filing call and the connector's "queued ... capture <id>" reply, builds a sealed attestation (session,
  tool-use id, capture id, sha256 of the report text, time of the result, the session's other queued writes)
  and holds the turn once with the exact call that sends it: `remember`, kind report, id
  `eval-attest-<capture id>`, tag `copy-attestation`, the attestation as the text. The connector refuses such a
  note whose text was changed (it no longer matches its own seal) and queues the rest like any write. `sync drain`
  holds the report until the attestation note arrives, reads it without keeping it as a note, verifies the two
  against each other, and files the report with a machine section derived from the attestation and a valid
  validator record, so it counts. A mismatch, or no attestation within 24 hours, files
  it as not counting with the reason (the next ask names it). The machine section says what a copy cannot
  compute: the frozen verdict list (a copy keeps no record of which notes fired), the batch and A4 list, the
  disputes and the false-block sweep stay owed on the main machine.
- Why: owner decision 2026-10-26, "the report is made where the session runs": the weekly check no longer
  needs a session on the main machine.
- You notice: a session start sentence on the copy (writes land on the main machine within the hour), one
  hold per due project for the report and one for the proof call, and `HELD`/`OK`/`DEAD` lines in the drain
  report. A session with no sign of the connector's tools is not held and nothing is said.
- Limits: the connector has no password of its own (the connection to it is the gate), so the attestation shows
  that the report is the one the copy verified in a transcript, not who sent it. A project is not asked again on
  the copy for 24 hours after its proof call was handed out. A session whose tools are not deferred and not yet
  used leaves no trace in its transcript, so it is not asked before its first THOR tool call.
- Refuse or change: remove the connector from the session's tools (and `connector` from `thor-copy.json`).

---

## C. When THOR holds the assistant at the end of a turn

Common rules for all holds: a hold applies once per turn (a retried stop in the same turn is let
through; the evaluation hold is the one exception and is hard: every Stop is held until a report that counts is filed, see C5); it is never applied to a subagent's stop; and Claude Code shows the person one plain
sentence beside it ("THOR asks your assistant to do a short tidy-up... Nothing is needed from you").
The assistant should say in one sentence what it is doing (AGENTS.md:633-640).

The upkeep part of a Stop has a time limit of 5 seconds. The checks that refuse or protect (the reply rules,
the first-session setup, a decision that was not stored, the stale-rule guard, the rule-violation holds)
and the evaluation ask always run. The upkeep that only catches the log up (verifying earlier writes against the transcript,
validating filed reports, recording the real-call corpus, the crowding check, leftover scripts)
stops once the 5 seconds are spent, and what it left is done at the next Stop, from its own
state, so nothing is lost. `doctor` says how often a Stop ran out of time. The crowding check (C3 below)
remembers per session how far it has looked, so a long conversation does not make it slower.

### C1. First-session setup, on defaults
- What: while the seeded setup note is live, every turn end is held until the assistant has told the
  owner in one sentence the defaults (short plain replies in his own language; work lane only; every
  starting note and example rule kept; projects named after their folder; every default on except
  backup, which follows his answer to the welcome), stored them as
  "owner-setup-answers" (a Report, no project needed), and retracted the setup note.
- Why: a seeded sentence in a note was the entire enforcement before and was skipped. It is not an
  interview: "just do it", or no answer, is answered by the defaults.
- You notice: one sentence from your assistant in the first reply; nothing to answer.
- Refuse or change: say what you want different; "I am not interested" is itself a recorded answer.

### C2. A decision of the owner that was not stored (capture guard)
- What: when your own typed prompt contains a firm-decision phrase ("from now on", "never again",
  "voortaan", ...), the end of the turn is held once, asking the assistant to record it with remember or
  revise unless it is not new.
- Why: a durable decision stated by the owner must not end the turn unrecorded.
- You notice: the assistant saves what you decided (or says in one line it was not new).
- Refuse or change: guard-capture-mode.json: "off", "self" (default) or "judge". At most one hold per
  flag. In the default mode the wrong-sink check (a write to CLAUDE.md, BRAND.md, AGENTS.md or a
  decisions/ folder while a decision is owed) only warns; it blocks only when the judge mode ruled.

### C2b. A Report that holds an owner agreement is pointed out
- What: after a successful remember or revise of an ordinary Report (not an evaluation report), THOR reads
  its sentences. A sentence counts as a possible owner agreement when the capture rulebook recognises it
  (the file beside the store wins, else the built-in default list) or when it has at least 5 words and at
  least 60% of its words occur in one of the owner's recent messages in this session (found without a
  trigger word). Questions are skipped; rulebook hits come first, then echo hits, at most 3; on a revise
  only the new sentences count. The reply gets one extra line, "[THOR] This Report holds N sentence(s)
  that may be an owner agreement ...", with a remember template to fill in.
- Why: a Report never fires, so a decision stored as one never comes back where it matters.
- You notice: one extra line in the reply to a Report write. It only informs: nothing is refused or held.
- Refuse or change: no setting; the phrase list is the capture rulebook of F3.

### C3. A note stored onto a place too full to ever show it
- What: if THIS session wrote a note onto a place that cannot show it, the turn is held until the
  assistant folds, moves or retracts (B8), or marks the place crowded-on-purpose.
- Why: the person who wrote it still knows what it was for; tomorrow nobody does.
- You notice: a tidy-up before the turn ends.
- Refuse or change: only for the session's own writes; no override.

### C4. A reply that breaks a reply rule (answer guard)
- What: after each reply, a text check against guard-response-rulebook.json. A rule may be block or warn.
  A block rule either holds the turn so the reply is written again (`on_break` "hold", the default), or holds
  nothing and is said once, in one line, at your next prompt (`on_break` "next_prompt"): the reply is already
  on your screen when the check runs, so a hold makes you read the answer twice.
- Why: so claims that would mislead are fixed at once, and untidy replies do not repeat. Rules about "how a
  reply reads" step aside for a subagent's reply, which you do not read.
- You notice: the assistant adds evidence or, after a long answer, keeps the next one short; the length hold, where a rulebook still has one, quotes your own request back so every item you asked for is kept.
- Refuse or change: edit or delete entries; a malformed rulebook blocks nothing (fails open).

### C5. The evaluation: when it is asked and how often
- What: per project, at a turn end, THOR asks for the full /thor-eval review when: the project has had 60
  minutes of work since the last valid review (all sessions added, parallel minutes counted once); this
  session has done 10 minutes of its own work there; it is not this session's first turn end there; no
  other session is running that project's review (active in the last 30 minutes). A NEW ask also waits
  while the session is still in its first turn and has only read files (one typed prompt, then nothing
  but Read, Grep or Glob), for instance a long routine being read for the first time: it comes at the
  next turn end. A review the session already opened is never deferred. The rhythm is one
  evaluation per week per project, tied to your plan (first-session item 1): on a smaller plan (Pro and
  anything below Max, or a plan THOR could not read) a valid report covers the next 7 days, whatever is
  found. On Max it is the same week, but it goes daily (a report covers the next 24 hours) while the
  project shows rot (a defect, a false-block sweep hit, an owed batch or dispute item, a report that
  did not count, something the last evaluation listed and left open - the backlog of verdicts that no
  evaluation listed yet is not rot, since one evaluation lists at most 15 of them - a THOR bug
  candidate), and back to weekly once a counting evaluation finds none. There
  is no re-ask after a few hours of work. Any project worked in during the last 7 days with no valid
  review in 7 days is due regardless.
- Why: owner's decision of 2026-10-02: one block, inside the evaluation, instead of something to judge
  every quarter of an hour; and the schedule follows the plan you pay for, so the review leaves your
  usage limit for your own work. A fact counts once per session toward the 40 that make a verdict owed.
- You notice: the turn will not end until a valid report is on file, also after an answer that was only text and however often the turn was already held (it is let go only when the session cannot file a report that counts: an older tool server, a record THOR cannot read, or another session running the evaluation); the message counts how many times
  it has already asked and says which mode applies. A short task is never held over old rules it did not
  touch.
- Refuse or change: install --set-plan max|small records your plan; install --set-weekly-check off stops
  the ask (you can still type /thor-eval yourself). The only way out of a held turn is a valid report.
  Folder with no project: never asked.

### C6. What happens inside an evaluation
- What: THOR writes a start record in its log and freezes three lists: verdicts (notes that fired in this
  session, or in another session of the project, and went 10 sessions
  without a verdict, the most-served first, a quarter of what could be listed (at least 5 and at most 15 per evaluation, and the start note says how many more wait), this session's ahead of the rest, then notes not skipped before, a note skipped as not judgeable waiting until it fires again; a note that
  fired only in another session shows where and when, and can be skipped with a not-judgeable tag), a
  batch (at most 8 rules only an agent can fix) and an A4 list (at most 16 that only need to name
  their literal), plus disputes to verify (at most 8), the false-block sweep and the crowded places
  (at most 3 files or commands that more than 4 facts are bound to, so the lowest ranked are never
  shown at their moment; each is settled by a real fold, move or retract of its facts, and a place
  where every fact is a heavier refusing rule is never listed; the session start block counts as a
  place too, and is listed first when pinned notes no longer fit in it, see E1). THOR first tries the old rules itself for up to 20 seconds. The assistant gives
  verdicts with the mark tool, makes the named fixes, ends the turn once, then files the report.
- Pinned notes: the start record also freezes at most 3 pinned notes to re-read (the ones re-read longest ago, none listed or confirmed in the last 30 days, only ones served in the project). A pinned note is the owner's standing choice, so it is never listed for a verdict and never called noise (`mark` refuses a noise mark on it). The assistant reads each one with `get` and confirms it with a useful mark (still right and still needed at every start; it stays pinned; a mark with no `get` of the note in this evaluation is a rubber stamp and settles nothing) or rewrites its text with `revise` (made right, or shorter); the report is held until each has one. An unpin is never asked for, suggested or counted: a note that should not be pinned is for the owner to decide. The `unpin` tool follows his rule that a pinned note comes down only when it is proven out of date, has no use any more and cannot be replaced by a corrected text: it needs a reason of at least 20 characters, is refused while the note's own check holds, it got a useful mark in the last 90 days or it was revised in the last 30 days, and goes through anyway when the reason quotes, between double quotes, one whole message the owner typed in the session (THOR checks that in the hook). The note's id must appear in his message or in the assistant message right before it, and a revise that removes the pin and a retract of a pinned note pass the same gate. Every pinned note taken down through a tool call is listed for him in doctor and in the next evaluation's machine section, saying how it was let through (proven out of date, no check and no recent use, or on his own words).
- The part "what went wrong and what the owner wants" (item f, the fourth frozen list): THOR also freezes
  a window of the messages the owner typed in the project's main sessions since the previous evaluation
  that counts (the last 7 days when there is none): 20 characters or longer, identical texts once,
  secrets blanked. The log keeps only the window and the counts, never the words. The start note names
  the count and the command that prints them (`serve said --project <name>`, oldest first, at most about
  20,000 characters, with a last line saying how many newer messages wait for the next evaluation). The
  assistant reads them and answers three questions: where did the owner have to correct it, say
  something twice or have something undone (each is a mistake); which of those would happen again in a
  new conversation if nothing is stored (for each: look it up, then store a rule or correct the note
  that should have prevented it); and did the owner say how he wants something done, also for later
  (store that the same way). Its report carries a line starting with `MISTAKES:` and one line per
  mistake with the id of the rule that now prevents it, or why it needs none, or `MISTAKES: none`. An
  empty list asks nothing. The report is held until THOR sees the print command in the session's own
  transcript after the start, and a filing whose own text has no `MISTAKES:` line is refused with
  nothing written. THOR checks that the list was printed and that the line is there. It cannot check
  the judgement itself: whether the assistant found the mistakes or stored the right rules. The machine
  section counts the messages, those that wait, whether the list was printed, the notes created or
  revised and the transcripts that could not be read. A cursor beside the store moves to the last
  message printed, only when a report that counts is filed. A copy (second machine) has its own
  evaluation path and has no such list.
- Why: verdicts given by script or another session settle nothing (205 verdicts in four minutes were
  given blind on 2026-10-01 and three were wrong). Only a report filed through THOR's own tool, validated
  at the next stop, counts.
- You notice: a few minutes of tidy-up. Nothing is needed from you.
- Refuse or change: see C5. If Claude Code changes the format of its session record, THOR cannot check
  filings, asks for none, and says so on every turn until THOR is updated.
- Old tool server: a session whose tool server (loaded when Claude Code starts) is an older BUILD than the
  installed one is fine as long as it renders the machine section and files evaluation reports the same way
  as the installed checker (both print a renderer number and a filing-format number on their `--version`
  line): its report counts, the check is asked as usual, and the Stop says once, as information, that a
  restart would pick up the new build. Only a different renderer or filing format would file a report that
  does not count: THOR then asks for no evaluation and holds no turn in that session, says so once, starts
  nothing for /thor-eval, and refuses to file a report up front ("this tool server renders the evaluation
  machine section in format ... Nothing was written"). The cure is a restart.
  Doctor's "tool server:" line is about OTHER sessions: it names the running tool servers that started
  before the program was replaced and the time of the swap; a session started after that time already runs
  the new program, and only the older sessions need a restart.
- The report id is the first free one: eval-<project>-<date>, then -2, -3 when an earlier evaluation of the
  day already holds it. The start note and the hold at the end of a turn name it, and a filing under an id
  that already holds an earlier evaluation's report is refused with the free id named, nothing written.
- A verdict item that fired only in another session says where: for a standing rule shown at session start
  the question is whether it still belongs at every session start (judged from its text), for a typed prompt
  the words that reached it, with a short excerpt when the record still holds it.
- Probable false blocks are listed worst first (the rule that refused the most real calls), at most 8, and
  the line that counts the rest names the command that lists them all: doctor --db "<store>" --full.
- The old rules the 20-second box did not reach lead the next start, in the order they were left, taken from
  the newest start of the project whose pass finished, so over successive evaluations every rule gets its
  turn.

### C6b. The last question of every evaluation: what would you change about THOR
- What: step 7 of the routine asks "What would you change about THOR, from what happened in this
  project?". Each answer is fixed now, a THOR-CHANGE line, or one-off (not allowed when the same point was
  in the previous report). A line reads `THOR-CHANGE: <change> | <what happened, with evidence> | <what it
  fixes>`, or `THOR-CHANGE: none`. A line that is not well formed is always refused when the report is
  filed, and the report of an evaluation with something to do needs at least one line. THOR checks that
  the line is there, not that it is true.
- Maintainers: `serve --db <store> thor-changes [--project P] [--all]` lists the points of all projects
  together, the same wish from several projects as one point, most reports first, with id, count,
  projects and dates. `--done <id> --note "..."` marks a point acted on (a later line that matches it is
  counted in the footer, so a point that comes back is noticed) and `--undo-done <id>` reopens it.
  Beside the store: thor-change-done.json, thor-change-listed.json and thor-maintainer-project.json.
  A project whose working copy holds thor2/core/Cargo.toml naming thor-core, or one named with
  `install --set-maintainer-project <name>` (`off` removes it), gets a line at session start, an
  informational paragraph under the evaluation start note and the Stop ask, and a doctor --eval line
  "THOR changes open:".
- Why: the people who maintain THOR can only fix what the sessions say, in one fixed form, across projects.
- You notice: a few more lines in the weekly report. None of the maintainer lines ever holds a turn.
- Refuse or change: install --set-maintainer-project off; the filing format itself is built in.

### C7. Open points and the owner's queue
- What: for things only the owner can lift (a project without a working copy, a mid-change checkout, a
  full place), THOR writes and closes its own "open points". Ones still open after a valid review go to
  the owner's queue; over 8 per project every new session there starts with a banner.
- Why: so the assistant is not asked to do what only you can do.
- You notice: one line at session start with a count.
- Refuse or change: you resolve the cause (register the folder, make room).

### C8. The stale-rule guard
- What: once per session, if a rule that could not prove it still holds was met when a file was
  written, the turn is held once to settle it (revise or retract that rule).
- Why: a rule that can no longer prove itself should not quietly go on being wrong.
- You notice: a single tidy-up line.
- Refuse or change: stale-guard-mode.json {"mode": "off"}.
- Also at a turn end: if a forbidden-text check of a rule held when the turn's first change-capable tool call ran and a change made during the
  turn by a script (not by an Edit or Write) broke it, the turn is held and names the rule, the file and
  the text. The way out is to undo the change; if the owner wants it, ask the owner first. It holds at
  most twice per violation, then says one line and leaves it to the owner. This is not a stale rule, so
  the stale-rule guard stays out of it.

### C9. Script files left outside any git repository (only when a tools folder is named)
- What: only when the owner has named a tools folder (F17). Before a Write, Edit, MultiEdit or
  NotebookEdit tool call runs, THOR notes the file when it is a script (.py .ps1 .psm1 .mjs .cjs .js .ts
  .sh .bat .cmd .vbs) that lies outside every git work tree, outside the tools folder and outside the
  temp-until-live folder. The note is kept per session in leftover-scripts.json beside the memory (a
  session's notes are forgotten after 14 days). At a turn end THOR lists the noted files that still exist
  and were last changed more than 30 minutes ago, and holds the turn once: move each reusable one into a
  new sub-folder of the tools folder with a README.txt whose first line says in one sentence what the tool
  does (a new version replaces the old tool there); a throwaway script may be deleted; anything usable or
  in doubt stays where it is, is named to the owner in one sentence, and is deleted only after the
  owner's own yes. Each file is asked about once per session, so a later turn end never
  holds for it again. Never for a subagent's stop (but a subagent's writes are noted for the main session),
  and never on a copy of the memory, which takes no state write and so could not remember having asked.
- Why: a helper script left in a scratch folder is found again by accident or never, and the next session
  writes the same script a second time.
- You notice: a single plain sentence from Claude Code ("Your assistant left a few helper scripts outside
  your projects... Nothing is needed from you"). Not covered: a script made by a shell redirect
  (echo ... > x.py) never passes through the file tools and is not noticed.
- Refuse or change: install --set-tools-folder off --db <memory>.

---

## D. What THOR refuses while the assistant works

### D1. A forbidden fragment in a command
- What: a rule with a "forbidden" check refuses a command containing its fragment as whole words
  (--force does not match inside --force-with-lease), in any part of the call: after cd, on a later
  line, inside ssh "...", bash -c, su -c, script -c, docker exec, $(...), behind a pipe, past a wrapper (timeout, env with -i and
  NAME=value, nice, ionice, stdbuf, time, sudo, doas, nohup, exec, setsid, wsl, parallel, xargs with its options,
  `find -exec` and `-execdir`: the wrapped command is read as a command of its own, so a requires or
  owner-approval rule binds to it too). Text that only mentions
  the command (echo, grep, a heredoc, a comment) is not a call.
- Why: a wrong change that does not land is the whole promise.
- You notice: the tool call is refused with "[THOR]", the rule id and the fragment.
- Refuse or change: remove or revise the rule (with a reason). A part of a call that runs in another project's folder
  (`cd ../other && git push`) is judged by that project's rules.
- Spellings: `--flag value` and `--flag=value` are one flag (a rule written `--visibility public` also
  catches `--visibility=public`; two flags in a row such as `--delete --force` are not one flag with a value).
  A single-letter flag in a rule (`-D`) is also found in a cluster of two or three letters after one dash
  (`-Df`, `-fD`) and with a value (`-D=x`, as in `git branch -D=x`), but not in `--Df` or a longer word
  such as `-eval`.
- What a search looks for is not looked at: the pattern of grep, rg, findstr, Select-String and
  `git log --grep` / `-S` / `-G` is left out, so `git log | grep -ci "co-authored"` is not a commit message
  with that word. The same word in any other part of the call (a message, a file name) still counts. Not
  covered: a search through another program (awk, sed, a one-line script), and `requires` triggers, which
  are still read in the pattern.

### D2. A forgotten required part (requires)
- What: a rule can demand that a call also contains one of a set of answers (for example every Agent
  call names a cheap model). A trigger may be a literal inside the command; end it with * for a family.
  On a tool call with no command (Agent, an MCP tool) an answer or a forbidden literal written as
  `model=fable` addresses that one top-level input field, not the word in a brief.
  A requires check on a tool can carry an exemption (`check_exempt`, `field=value` entries): a call
  holding only the listed values for the fields named passes without the answer (for example a mail
  only to the owner's own address); any other value, a missing field or a shell command is judged as
  before. Every exempt value must be named in the rule's text.
  A note (one without a check) can be bound to a tool only when a field of the call names a helper
  this session started: the target `SendMessage to=<helper>` is shown when `to` is an agent id found
  in the session's own transcript, not when it is a session name. With no readable transcript it is
  not shown.
- Why: forgetting leaves no text to look for, so "forbidden" cannot see it.
- You notice: the call is refused naming what is missing.
- Refuse or change: same as D1.

### D3. A file that must keep or avoid some text (contains, absent, absent_all, path_exists)
- What: a rule can block an edit that removes a required line or adds a banned one, and also a shell
  command that deletes, empties or overwrites the file (rm, truncate, sed -i, tee, redirects, mv or cp
  onto it). A folder can be named instead of a file (only the files directly in it).
- Why: since 2.2.0 (2026-09-02) edits through the shell count as the same wrong change.
- You notice: the tool call is refused.
- Refuse or change: the rule must be revised or retracted first; "keeping the text in a comment to get
  past the guard" is called out as wrong (thor2/README.md:349-352).

### D4. Calls that do nothing are never refused
- What: a forbidden, requires or owner-approval rule never refuses: a call that only asks for --help,
  -h, --version, -V, help; a call with --help as the first word after the command (or second, after one
  subcommand); a git push --dry-run or -n; a PowerShell -WhatIf. The flag has to be on the same command
  as the rule's, not on a later one joined by && or ;.
- Why: found by replaying 30 days of real calls; nothing the rule forbids happens.
- You notice: help and dry runs just work.
- Refuse or change: built in. A forbidden check is exempted too. --help counts only as the first word
  after the command (or after one subcommand word), not anywhere in the call.

### D5. Searching is never refused
- What: Grep or Glob that names a file or folder brings up the notes anchored there, only to inform. A
  plain memory lookup (the lookup tool, or `serve search`) leaves evaluation reports out and says "(N
  evaluation report(s) left out; pass kind: report or include_evaluations: true)", also when nothing
  else matched (on the command line `--kind report` or `--include-evaluations`). They stay with kind
  report, the flag, a query naming evaluation-report, an eval-... query or a whole id. Other Reports
  rank after rules, orientations and chunks; an exact id hit stays first; a project with no query lists
  everything.
- Why: a search is not a write.
- You notice: notes appear, nothing blocks.
- Refuse or change: built in.

### D6. A write to CLAUDE.md, BRAND.md, AGENTS.md or a decisions/ folder after an owed decision
- What: if a capture is owed and the assistant is about to write one of those mirror files, it gets a
  warning (a block only when a judge model is configured and ruled so).
- Why: those files are mirrors, never the source; the decision belongs in THOR first.
- You notice: a warning line with the matched phrase.
- Refuse or change: guard-capture-mode.json off.

### D7. If a check cannot run, nothing is blocked
- What: a check on a missing file, an unreadable rulebook, a store that will not open, or a hook with a
  missing program lets the call through; the first two are reported as needing a look.
- Why: an enforcement layer must never itself be the reason work cannot proceed. Doctrine: only a rule
  whose check runs and holds right now may block.
- You notice: silence; doctor names what rotted.
- Refuse or change: built in.

### D7b. Files only Claude Code and THOR write
- What: always on, no rule needed. A call that writes to a saved conversation (a `.jsonl` file under the
  `projects` folder of Claude Code's folder or `CLAUDE_CONFIG_DIR`), to THOR's memory and its state files
  (the folder the memory lives in; the files you edit by hand stay open), or to THOR's programs is
  refused with nothing done. Covered: the Write, Edit, MultiEdit and NotebookEdit tools (also a `filePath`
  key); redirects, tee, cp, mv, rm, Set-Content, Add-Content, Out-File, Tee-Object, Export-Csv, touch,
  New-Item, sed -i and sed `w`, truncate, dd, curl and wget (also `-sSLo f`, `-of`, `-qO f`), Invoke-WebRequest
  `-OutFile`, certutil `-urlcache`, bitsadmin, `git checkout --`, `git restore`, `git archive -o`,
  `git diff --output`, links; a whole tree copied or extracted into the memory's folder, THOR's programs or
  a folder of saved conversations (cp -r, robocopy, xcopy, rsync, Copy-Item -Recurse, tar -x -C, unzip -d,
  7z x, Expand-Archive, git clone, git checkout-index); a wildcard delete (`rm -rf <folder>/*`,
  `del <folder>\*.json`), a delete of a project folder under `projects`, `Get-ChildItem <folder> |
  Remove-Item`, `ls <folder> | xargs rm`, `find <folder> -delete`; a glob in a write or delete target that could match a
  protected file (`<folder>/owner-p*`, `<home>/.claude/proj*/p/x.js*`, `owner-prompts.json?`), judged against
  the protected folders and names and not against the disk; a PowerShell scriptblock or shell group
  (`& { Add-Content <file> x }`, `Start-Job {...}`, `ForEach-Object {...}`, `{ cmd; }`) read as commands, an
  `Add-Type -TypeDefinition` text checked for a .NET write (File.WriteAllText, StreamWriter, FileStream);
  `printf '<command>' | sh` and `echo <file> | xargs rm` read as that command; `Push-Location <folder>` and `cmd /c cd /d <folder> & ...` as a cd; `Remove-Item (Get-ChildItem <folder>)` and `Get-Item <file> | Set-Content`; a program given with a path (`/usr/bin/install`, `C:\Windows\System32\robocopy.exe`); `robocopy <folder> x /MOVE`; `ed`, `ex`, `vim -es`, `expand`, `makecab`, `forfiles ... /c "cmd /c del"`, cmd `rename`, `for ... do copy`, `WebClient.DownloadFile`; `(cd <folder> && echo x > f)`; `echo x >&file`; `iwr -o`;
  plain output flags and writers (sort -o, tar -cf, zip, 7z a, find -fprint, sqlite3 `.output`, sponge,
  busybox, xargs <writer>, patch, openssl -out, pandoc -o, gpg -o, Start-Transcript, fsutil hardlink,
  git rm and mv, git bundle create, git config --file, cp -l and -s of a protected file, uniq, script,
  ssh -E); a git command that rewrites the working
  tree there (`git -C <folder> reset --hard`, `clean`, `checkout`, `git checkout <rev> <file>`, `checkout-index`, a clone into the folder or a subfolder); a one-line program (python -c, node -e,
  perl -e, ruby -e, php -r, awk) only when its write is aimed at such a path (open for writing, write_text,
  unlink, remove, rmtree, rename, a copy onto it, writeFileSync, an awk redirect, perl -pi, a sqlite write
  on the memory, a shell command in a string); `powershell -EncodedCommand` (decoded and read), `iex`.
  Paths are compared without case, with either slash, with `~`, `%VAR%`, `$VAR`, `$env:VAR`, `${env:VAR}`,
  HOMEDRIVE and HOMEPATH and CLAUDE_CONFIG_DIR written out, `..` resolved, a trailing dot or space and
  `::$DATA` dropped, `\\?\`, `\\.\` and `\\localhost\c$` forms read as the drive path, and an 8.3 short
  name looked up when the folder exists, `/cygdrive/c/x` and `/mnt/c/x` read as `c:/x`. Reading, and copying
  a file away, stay free, and so does writing a file in the memory's folder that is not a state file
  (notes.txt).
- The two record files THOR keeps for the owner's words (the unpin go file and the owner prompts file) are
  kept by name, in the memory's folder only: an absolute path inside it, or a bare name while the command's
  `cd` or the working folder is that folder. A file of that name anywhere else (a test fixture) is free.
- Why: the owner's words are read from the saved conversation, and the guard that watches the assistant
  lives in these folders; if the assistant could write there it could forge what the owner said.
- You notice: the call is refused with "[THOR] That would change a file that only Claude Code and THOR write".
- What it cannot see (stated, not hidden): a script file that writes (`python script.py`, `.ps1`, `.bat`),
  a path built at run time (a variable, `sys.argv`, a command substitution, string pieces joined by the
  program), a drive made with `subst` or `New-PSDrive`, a drive-relative path (`C:name`), `wsl` and `ssh`
  commands (another machine), `schtasks /tr`, `eval`, a link or junction made in an earlier step and written through later, a hard link, a
  program started by another program, `Start-Process -ArgumentList`, a 8.3 name of a file that does not exist
  yet, a glob whose directory part is built at run time, a scriptblock written in a here-string and run
  later, `deno`, `bun` and `tclsh` one-liners, chmod, icacls, attrib, Clear-Item, Set-ItemProperty, compact,
  `git apply` and `git am` with the file named only inside the patch, `git worktree`, `git submodule`,
  `find -exec sh -c '...'` (the string is not read), `python -m json.tool` style modules that write, a name
  spelled with `$'...'` or split by a backslash, and a program that runs another through a wrapper this guard
  does not know (it knows `sudo`, `env`, `time`, `command`, `exec`, `nohup`, `busybox`, `xargs`).
  After a `cd` into the memory's folder, THOR's programs or a folder of saved conversations (also a bare
  `cd` or `cd ~` into the home folder and a relative path from there), a writer (cp, mv, rm, tee, a
  redirect, Copy-Item, Set-Content...) whose target is relative, or led by a variable such as `$n.new.exe`,
  is read as writing inside that folder; reading programs there (`./serve.exe --version`, `ls`, `cat`,
  `sha256sum *`) and a writer with an absolute target elsewhere are free. A line continuation between a
  redirect and its target is joined first. `Start-BitsTransfer <source> <destination>` and
  `expand <cab> <folder>` are read by position.
  A delete pipeline that starts at a protected folder is refused whatever filter stands between
  (`gci <folder> -Filter *.log | Remove-Item`, `Where-Object`, `-Include`): the filter is not read, so a
  harmless delete of the memory folder's own log files by pipeline is refused too (name the files instead).
  It is a guard against a wrong turn, not a security boundary against someone who is set on getting past it.
- Refuse or change: built in. To change a THOR setting use the matching option of the install program.

### D8. Starter notes never refuse
- What: the 14 workflow notes that are not about Windows console windows, the two helper-mode notes and the 22 pinned notes carry no check.
- Why: see A10.
- You notice: a note appears at its moment; no refusal.
- Refuse or change: you may hang a check on your own rules.

---

## E. What THOR does on its own

### E1. Session start: the pinned notes
- What: at session start the assistant is handed the pinned notes (this project's first, then heavy
  global ones, then house style), within about 9,500 bytes because Claude Code shows only the first 2 KB
  of a larger hook output.
- Why: the notes come back before any work.
- You notice: a "Standing rules for this session" block; a headless run (claude -p) leaves out notes tagged
  interactive-only and caps global notes at 8.
- Refuse or change: unpin, retract, or tag interactive-only.
- Never cut silently: the block is a place that can be full, like a file or command. A new pinned note
  (remember or revise adding Always, or pin), or a pinned note made longer, is refused when the block of
  that project (its own pinned notes plus the global ones; a global note is judged in every project)
  would no longer fit in 9,291 bytes (the 9,800 a start can carry, less 509 kept for two lines that must always be shown; the global-only block of a folder of no project gets 8,689, because it also keeps 602 for the no-project line), and nothing is stored. The refusal names the largest pinned notes
  and the steps in this order: fold pinned notes that say the same, unpin or retract those that no longer
  carry anything, and if none can go, ask the owner. An unpin, a retract or a shorter note is never
  refused.
  The start block is the owner's. An assistant cannot pin a note by itself: every write that adds Always
  (remember, revise or pin) is refused, with nothing written, unless `because` holds the owner's whole message
  between double quotes, checked in the hook against what he typed in his last two messages (the note's id must stand in
  that message or in the assistant message right before it). A note that is already pinned is revised as
  before. One quote also answers the two rules below. A subject's notes reach the conversation another way: a
  note bound to its own project (a target of kind project) comes up at a prompt typed in that subject's own
  folder when the message shares a word with it, four at most, once per conversation. That is read only in
  topic folders (plain folders without a code repository): measured on a copy of a real store, with every note
  of a big code project bound this way 72 to 88 percent of its prompts would have got notes.
  A subject that holds notes but has no folder of its own is reported: the prompt hook tells the assistant once
  per session when the message names it, a write under it says so in its reply, and the short summary of doctor
  names up to five of them.
  The block is only for rules that hold in every conversation. A write that adds Always to a rule that also
  names a place (a path, directory, command, symbol, route or host) is refused: a rule about one place binds
  to that place and arrives when it is needed. The way out is a reason in `because` (at least 20 characters)
  saying why it must hold in every conversation; the pin is then written, the reason stays in its history and
  doctor lists it under "pinned exceptions". Pins that already stand are not touched.
  The way out of a full block is the owner's own go: his whole message between double quotes in `because`,
  checked in the hook against what he typed in his last two messages (the same check as an unpin on his words). The note
  is then an overflow pin: not in the start block, delivered whole at the first prompt of each conversation,
  once, within a second budget of the same size; a pin that would not fit there either is refused with the
  same text. Doctor names the overflow pins per project. A memory that already overflows lists its cut notes first under the evaluation's crowded
  places, and the report is held until the block fits. A pinned note that is new, revised, unpinned or retracted while a session runs
  reaches that session at its next typed prompt: the session start records a fingerprint (a hash of the text) of each pinned note it handed
  over in pins-handed.json beside the memory (one entry per session, the 50 most recently active kept), and each prompt of the owner
  compares the pinned notes that apply now with it. A note that is new or changed is handed over once, whole, within the same size limit
  (what does not fit is named by id with the get tool); a note that no longer applies is named in one line ("no longer applies: <id>").
  Nothing is said, and nothing is written, when nothing changed. Not for a helper agent, a read-only copy or a run that records nothing.
  An instruction file that changes while a session runs reaches it the same way: the start records a fingerprint of each
  instruction file Claude Code loads (the user CLAUDE.md in its config folder; CLAUDE.md, CLAUDE.local.md, .claude/CLAUDE.md and
  AGENTS.md in the session's folder and each parent) in instruction-files-seen.json beside the memory, with a snapshot of its text
  (at most 64 KB) in the folder instruction-files-seen, and each prompt of the owner hands over, once, the lines removed ("- ") and
  added ("+ ") in each changed file, about 3000 characters per file at most, or says the file appeared or was removed. A larger file
  is only named, to be re-read with the Read tool. Snapshots no kept session refers to are removed. Same limits as the pinned notes.
  A fresh install's own notes fit with room left
  (a test checks it). The pinned notes take their room first. The other lines of a start get what is
  left, in this order when room is short: the compaction reminder and the no-project line (always shown;
  the no-project line has its reserve only in a folder of no project, and is at most 600 bytes and names up to 10 project folders THOR
  knows, so the assistant can propose one and ask the person yes or no; it is repeated once at the first
  message of a resumed conversation, and the end of the first turn of such a conversation is held once, whatever the turn did, never for an
  agent, a headless session, a copy or a new owner's first-session welcome, which proposes the folder itself; `{"mode": "off"}` in `no-project-ask-mode.json` beside the memory
  switches the repeat and the hold off), then the short lines someone must act on (a copy line,
  registration notice, open points, a missing program, a copy that does not answer), and last the tools overview, which gets
  shorter (fewer tool lines, the rest counted in "... and N more in <folder>", at the smallest one line
  with the number of tools) instead of disappearing. A line that does not fit at all is left out and one
  line says that lines were left out.

### E2. After a compaction: "the summary is not proof"
- What: a session that starts right after a compaction gets one extra line telling the assistant to
  re-check anything it calls done, tested, flashed, deployed or live.
- Why: a summary replaces what was verified with what was claimed.
- You notice: the assistant re-checks.
- Refuse or change: built in.

### E3. Notes on your prompt and right before a tool runs
- What: when you type a prompt that names a place or an action, and right before a file or command
  that a note is about, the relevant notes (at most four, 1200 characters) are put in front of the
  assistant, once per context (the main conversation, and each subagent on its own). A refusal is never
  hidden by this. When a command runs a script file, that one file is read too (a quarter of a second at
  most), and a note bound to a host or an MCP tool name the script holds is offered as well, marked as
  reached through the script. Those come after every note the command itself reaches, fill only free
  places (at most two in a block) and only inform: they never refuse a call.
- Why: not a search box to remember; a memory that shows up on time.
- You notice: nothing, unless something relevant appears.
- Refuse or change: edit or retract notes. A bare generic word (dev, src, test, docs) never fires a path.

### E4. It stamps each write to prove who wrote it
- What: the hook adds "[THOR] write attested: <id>" to writes it lets through; at the stop each write is
  checked against Claude Code's own record.
- Why: so verdicts and evaluation reports can only count when a real THOR call made them.
- You notice: that line in a tool result.
- Refuse or change: built in.

### E5. It records the turn's calls and replies (30 days, beside the memory)
- What: real-calls.jsonl and real-replies.jsonl (redacted like the log, size-capped: 144 MB and 32 MB).
- Why: so THOR can later test every rule against what really happened.
- You notice: nothing; the files are beside the memory file. Nothing leaves the machine.
- Refuse or change: yes, install --set-recording off|on --db <memory> (see F12); you can also delete the files.

### E6. The standing sweep for false blocks
- What: THOR replays every rule that can refuse, and every reply-rulebook entry, against that record and
  reports rules that would refuse real calls that ran fine. Seen in doctor, in the evaluation start note
  and when a rule is written ("this rule would refuse K of N real calls").
- Why: two one-off replays on 2026-10-09 found twelve rules with false blocks and 21 false reply-guard
  triggers that no review had shown.
- You notice: one doctor line when there is something; silent at zero.
- Refuse or change: it only informs; narrowing the rule is the fix.

### E7. Judging notes
- What: the mark tool says whether a note belonged where it fired. Two "noise" marks since the last useful
  mark stop it from being shown at session start and before a tool call (it stays findable). Two limits:
  a verdict judged the version it was given on, so a revision that changes the note's text, check or
  bindings clears the earlier marks; and a rule whose check can refuse is never hidden this way, because
  the guard refuses with it anyway and a refusal must not come from a rule you are never shown. A note
  you pinned is never asked about.
- Why: stale and misplaced notes should leave, not rot.
- You notice: only inside the evaluation.
- Refuse or change: you can mark or retract any time.

### E8. Machine pass: THOR tries old rules itself
- What: at an evaluation start (and via "serve retest") THOR tries the project's old rules, writes a RULE or
  NOTE verdict, and writes or closes its own open points. A new matcher build can demote a rule; those go
  to the batch with a reason, never silently.
- Why: older rules have no current verdict; the owner should not hunt for them.
- You notice: only the start note.
- Refuse or change: THOR_MACHINE_PASS_SECS (1 to 200) sets the time box.

### E9. THOR finds bugs in itself and may offer to report one
- What: from its own signals (a program that would not start, a report refused for THOR's own reasons, a
  starting note THOR's own gate rejected, a hook panic...) it keeps candidates and offers at most one per
  session as a nudge in the first message; it never holds a turn. In release mode the assistant asks you
  one yes/no question showing the exact text (paths, project names, computer names, addresses, keys
  stripped) and only after yes opens a GitHub issue; it is offered again once after a day, then dropped.
- Why: THOR is young and its users are its testers; only mistakes in THOR, never in your work.
- You notice: one question, in your language; "no" sends nothing.
- Refuse or change: say no; or remove thor-mode.json so nothing is offered.

### E10. Code index refreshed after a commit, a merge or pull, a rebase and a branch switch; the optional backup and sync
- What: the git hook (A7) refreshes the project's code reading after a commit, a merge or pull, a rebase and a branch switch. The backup runs only
  once you chose it (see A16); the sync program is started by you or your schedule. "sync ship" sends events to a copy;
  "doctor" names a copy or backup that has gone stale.
- Why: a stale code reading gave wrong line numbers for 83 percent of answers.
- You notice: nothing.
- Refuse or change: switch the git hook off by changing core.hooksPath.

### E11. Doctor: a read-only health check
- What: "doctor --db <memory>" prints a plain summary (OK or PROBLEM, each with one next step), then a long
  report: memory healthy, falsifiers, dead anchors, secrets in notes, how many rules can truly refuse
  (2 of 2999 when first measured on 2026-08-06), working copies, evaluation status, backup, the volume
  of what was shown. The summary also says PROBLEM when the memory cannot be written to, when THOR set
  one of its own state files aside as damaged in the last 7 days (it names the file), and when Claude
  Code could not start one of THOR's hooks. A memory file another program holds for a moment is tried
  again for up to two seconds first, and one on a drive or network place that is switched off is worded
  "could not be reached just now", never as damage. One line says whether search by meaning is on and,
  when it is not, why. A missing language model is not a problem: THOR works fully without it. The fast
  form (`doctor --eval`) also runs the chain check of the event log, and one doctor run reads that log
  once, not once per line.
- Why: a safety net nothing is attached to looks exactly like a safety net that works.
- You notice: nothing until you run it, or the assistant does.
- Refuse or change: it changes nothing.

### E12. Notices at session start
- What: for seven days after a working copy is registered or moved, one line names it; the open-points line
  and an owner-queue banner appear once a day per project; stop notices that did not hold the turn are
  queued (at most 3) and handed over at the next prompt.
- Why: so the owner sees what a first-come registration did.
- You notice: a line or two.
- Refuse or change: not for headless or subagent sessions.

### E12b. A silent change to a setting file is named
- What: a few files beside the memory stay editable by hand on purpose: `thor-mode.json`,
  `stale-guard-mode.json`, `no-project-ask-mode.json`, `work-folders.json` and every file whose name
  starts with `guard-` (the reply rules, the capture rules, the judge settings and the judge's wrapper
  script). The watch also holds every file the judge settings run (the `command` and any argument
  that names a file that exists) and every file of the `githooks` folder beside the memory. Each
  session start a person reads records a hash and the text of each (`mode-files-seen.json`). When one
  differs from the last session start, the next session start and `doctor` print one plain line naming
  the file and what changed in it (the changed part and where it starts, secrets blanked), and the
  assistant is told to tell the owner in one sentence unless he asked for it. Every Stop looks too, so a
  change made and put back inside one session is still named at the next session start
  (`mode-files-pending.json`). A change made with THOR's own installer (`install --set-language`,
  `--set-mode`, `--set-reply-rules`, `--set-helpers`, any other switch, or a plain install) is recorded
  by the installer with the hash it wrote (`mode-files-installer.json`) and gets one neutral line
  instead of the warning: "THOR's setting thor-mode.json was changed with install --set-language (now:
  ...)". A later hand edit differs from that hash and gets the warning. The line names the switch and
  does not claim the owner ran it, because an assistant can run the installer too; and a hand edit that
  writes exactly the bytes the installer wrote reads as the installer's. The first start only records. Not seen: a file the list does not
  name, a judge command that is only a program on the search path.
- Why: so a guard cannot be switched off by one small edit nobody sees.
- You notice: a line at the start of a session, or a NOTE in doctor's short summary.
- Refuse or change: nothing is blocked or undone; a headless or subagent session neither prints nor
  moves the record.

### E13. The personal library
- What: recipes, books, a training log: filed with shelve into a library file kept apart, never injected or
  ranked. A shelf is created only by the owner; the same entry twice is refused; nothing is deleted; a
  search that misses hands back the shelf to read.
- Why: it must never compete with a deploy rule for room.
- You notice: only when you ask.
- Refuse or change: you choose what goes there.

### E14. It notices a THOR program that has gone missing, and may offer one exclusion
- What: at every session start, and in doctor (which also reads the scheduled tasks), THOR checks that the
  program each THOR hook, the tool-server entry, a scheduled task and the memory's own sidecars (the ship
  and the backup) call is on disk. A missing one is named in one line with the likely cause, an antivirus
  quarantine, and the steps: open Windows Security > Virus and threat protection > Protection history,
  open the entry naming the file and choose Actions > Restore; or run THOR's install again. On Windows
  doctor also shows the THOR file names Windows Defender's own detection history gives, when Windows lets
  your user read it without administrator rights (read-only, no window).
- Why: on 2026-10-11 Windows Defender quarantined THOR's sync program as a false positive; the hourly ship
  failed for two days and nothing said why. The ship line is now three cases: never recorded, ran and
  failed (with the error; the example script thor2/deploy/ship-hourly.example.ps1 records every failure,
  a missing program included), and program missing.
- You notice: a line starting "PROBLEM: THOR program missing" (session start and doctor). Only then may
  your assistant OFFER, never unasked, to add a Defender exclusion for the THOR program folder. It must say
  what that does and its risk: Defender stops scanning every file in that folder, so a bad file placed
  there would not be caught. Windows shows one administrator prompt, and saying no is fine. Only after your
  clear yes it runs, in an elevated PowerShell: Start-Process powershell -Verb RunAs -WindowStyle Hidden
  -ArgumentList '-NoProfile -Command Add-MpPreference -ExclusionPath "<folder>"', and checks the result
  with (Get-MpPreference).ExclusionPath.
- Refuse or change: say no and nothing changes. THOR itself never changes a Windows security setting; the
  exclusion is yours to allow and yours to remove (Windows Security > Virus and threat protection >
  Manage settings > Exclusions).

### E15. It reads two folders the owner may name: a temp-until-live folder and a tools folder
- What: both are off until the owner names a folder (F17). THOR only reads them; it never deletes, moves
  or writes inside either.
  Temp-until-live: one sub-folder per production, named <YYYY-MM-DD>_<repo>_<subject>, each with a
  STATUS.txt whose first line starts with "STATUS:". A first line starting with "STATUS: live" (any letter
  case) means the production is live and may be deleted; a production whose date prefix is older than
  temp_max_age_days (30 unless the file says other) and that is not live is named as old. A session start
  says so at most once a day (one line naming the folders, capped; a day with nothing to say is not
  used up), and doctor has the same in its short version (a NOTE line) and in the detailed report.
  Tools: one sub-folder per helper tool, each with a README.txt or README.md whose first non-empty line says
  in one sentence what the tool does. EVERY session start hands the assistant "Helper tools available in
  <folder>:" and one line per tool ("<folder name> - <that first line>", cut to about 100 characters),
  about 2,000 bytes at most (then "... and N more in <folder>"), and one sentence: look here before writing
  a new helper script. When the pinned notes leave little room at a session start the overview is made
  shorter to fit, down to one line that says how many tools there are and where the folder is. The list is built from the folders, so nobody maintains it. It is kept in
  tools-overview-cache.json beside the memory with a fingerprint (folder names, README sizes and times)
  and built again only when the fingerprint changes. At most once a day it also names a tool folder with
  no README, a README with no first line, and script files lying loose in the tools folder.
  Copies of a tool: a tool's README may carry one line, "Copied into repos: <file>[, <file>...]", naming plain
  files of that tool folder that repos keep as copies. At a session start in a git repo (not headless, not a
  helper agent, not a read-only copy) every declared file that the repo root also holds, with other bytes than the
  tool's own, is named in one line: "[THOR] <file> in this repo differs from the shared tool '<tool>' (<folder>).
  Copy the tool's version over it, run it, and commit it with the repo's own flow." Only the repo root is looked at,
  only declared files that are there are opened, nothing is written, and a share that does not answer within what is
  left of the 1.5 second limit says nothing. The declarations are kept in the tools-overview cache and read again
  when a README changes.
  Network folders: every read runs on a worker thread with about 1.5 seconds in total, so a share that is
  switched off or unreachable can never hold a session start. On timeout or error the temp notice is
  silent and the tools list falls back to the cached copy (its first line then carries the date it was
  built and says the folder could not be reached just now), or is silent. A headless run gets the tools
  list but not the notices, so a headless run never uses up the day's showing. Not for a subagent.
- Why: finished jobs that nobody deletes pile up, and a helper script that nobody can find gets written
  again. A list built from the folders cannot go out of date the way a list somebody keeps does.
- You notice: up to three paragraphs at the start of a session; "NOTE: in your temp-until-live folder..." in
  doctor.
- Refuse or change: install --set-temp-folder off, install --set-tools-folder off (F17).

---

## F. What the user can switch off or change, and how

### F1. Starting notes (22 pinned, 17 workflow)
- What: any starting note.
- Why: they are ordinary notes.
- You notice: they stop arriving.
- Refuse or change: ask the assistant to unpin, revise or retract (retract needs a reason).

### F2. The reply rulebook
- What: guard-response-rulebook.json (six rules, A11).
- Why: the content is a neutral example.
- You notice: replies stop being held, or are held differently.
- Refuse or change: edit the reminder, delete an entry, delete the file. Optional fields (min_chars, none_of,
  tier warn or block, on_break hold or next_prompt, owner_reading_only...) are listed in thor2/README.md:475-549.

### F3. The capture guard
- What: guard-capture-mode.json beside the memory: "off", "self" (default) or "judge". guard-capture-
  rulebook.json replaces the built-in narrow phrase list.
- Why: it is the one place a false hold costs trust.
- You notice: fewer or no "record this decision" holds.
- Refuse or change: write the file; no setting by command.

### F4. The stale-rule guard
- What: stale-guard-mode.json {"mode": "off"} turns the once-per-session hold off; on by default.
- Why: documented only in the code (serve/src/stale_guard.rs:48-57).
- You notice: that hold disappears.
- Refuse or change: write the file.

### F5. Bug-report mode
- What: install --set-mode release|test, or delete thor-mode.json.
- Why: see A12 and E9.
- You notice: whether an offer appears at all.
- Refuse or change: yes.

### F6. Read-only memory
- What: install --no-mcp.
- Why: a memory the assistant can read but not write, on purpose.
- You notice: no tool server entry; status shows it.
- Refuse or change: yes, at install.

### F7. The evaluation
- What: the routine file (editable), extra command names in eval-command-names.txt, THOR_MACHINE_PASS_SECS.
- Why: the method is meant to be tuned.
- You notice: a different routine.
- Refuse or change: you cannot turn the ask off; the cadence is a code constant so an agent cannot edit it away.
  The hold ends only with a valid report.

### F8. Project name and folders
- What: --project, .thor-project, --topic, --register-root.
- Why: see A14, A15, B3.
- You notice: where notes land.
- Refuse or change: renaming an existing scope is refused.

### F9. Where the backup goes
- What: backup.exe --remote, a remote called "nas" in the backup folder, or the branch's remote.
- Why: see A16.
- You notice: doctor names the target.
- Refuse or change: you set it up and choose.

### F10. What goes to headless runs
- What: tag a note interactive-only so a headless session (claude -p) does not receive it.
- Why: some notes are for the owner's chat.
- You notice: a smaller start block there.
- Refuse or change: revise tags.

### F11. How to remove THOR
- What: `install --uninstall --db <memory>` removes THOR's own hook entries (every event, both forms, the
  backup one too), the "thor" tool server, the /thor-eval command and git's core.hooksPath when it is THOR's;
  `install --uninstall --finish --db <memory> [--delete-memory]` then refuses while a THOR program runs,
  removes the .bak copies, keeps the memory unless told, and names the program folder to delete. It never
  removes git, Python or the Visual C++ runtime. README.md has a "Remove THOR completely" section with the
  same steps by hand (ten). In short: remove its four entries
  in settings.json (plus the backup SessionStart entry if you chose a backup), the "thor" entry in
  ~/.claude.json, the /thor-eval command, unset git's core.hooksPath if it points to THOR's folder
  (the media gate, A7b, goes with it), then delete the memory folder, the programs folder and any
  .thor-project file.
- Why: nothing THOR put on the computer should be left behind unknowingly.
- You notice: THOR goes silent.
- Refuse or change: your call; a backup of both files exists as .bak from the install.

### F12. The record of real calls can be switched off
- What: install --set-recording off|on --db <memory>. Off writes "recording": "off" into thor-mode.json:
  nothing new is recorded in real-calls.jsonl or real-replies.jsonl, and the false-block sweep (E6) then
  says it has no data. What was already recorded disappears by itself after 30 days. On by default.
- Why: the record is what found twelve wrongly blocking rules (E6); it stays on this machine, and the
  first-session list (item 11) tells you it exists.
- You notice: with it off, the sweep reports no data instead of rules.
- Refuse or change: yes, with the command above.

### F13. A changelog and version numbers, asked once per code project (first-session item 12)
- What: when a code project (a git folder) gets its own memory, the assistant asks you ONE question,
  with its two reasons: shall it keep a changelog and version numbers for this project? A fault is found
  much faster because you can see in which version it came in, and it saves effort and cost because it
  reads the changelog instead of digging through the whole history. On yes the notes that know the flow
  hold in that project: a changelog line for every change a user can see, in the same commit
  (changelog-with-every-user-visible-change); a release opens with a changelog section written before the
  version number goes up (changelog-flow-release-opens-with-what-changed); versions move in small steps, a
  round of work is one step in the last digit and the middle or first digit moves only on your word
  (changelog-flow-versions-move-in-small-steps); the current version is read from git after a fetch, and a
  tag or release happens only when you ask (changelog-flow-read-the-version-from-git). With no CHANGELOG.md
  the assistant creates one (a "Changelog" heading with an "Unreleased" section, nothing invented); with
  no version number it proposes 0.1.0. The answer is kept per project (install --set-changelog-flow on|off,
  run from inside the project; a file beside the memory). A folder that is not a code project is never asked.
- Why: every later session knows what changed and which version runs, and finds a fault by version.
- You notice: one question, once per project; a project that has not answered is asked again by one line
  at its first commit of a session, until it does. It never blocks anything.
- Refuse or change: say no: the four notes are not shown in that project and the question is never raised
  there again; other projects are not affected. Say yes later with install --set-changelog-flow on.

### F14. Fixed on purpose (cannot be changed by setting)
- What: the 300-character limit, the four-per-place cap, the secret scan, the evaluation cadence, the
  need for a reason on a dispute or a weakening, who may name a new place.
- Why: each exists because a softer version was measured to be bypassed (CONTRACT.md R2, R9; the habit
  "every designed way out gets used within a day").
- You notice: refusals with a way on.
- Refuse or change: no.

### F15. Helper-agent mode (first-session item 6) is on in a new memory
- What: install --set-helpers on|off --db <memory>. A NEW memory also stores the five notes about helper
  assistants: the two that carry the mode (orchestrator-mode-saves-quota and an-agent-brief-stands-alone,
  bound to the Agent tool) and three of the starting set (name-a-model-on-every-agent,
  mechanical-brief-forbids-subagents-and-review, mid-task-message-does-not-redirect-an-agent); an existing
  memory is never touched. On stores exactly those five; off retracts them with a reason; running either twice
  changes nothing. A retracted id may be created again (the new note continues from the retraction), so on after off stores the note again:
  the log keeps created, retracted, created, and the id is live with one head.
- Why: measured at the maker, helpers were likely 12 to 62 percent cheaper and keep the chat free, but you do
  not see the work happen and cannot steer a helper halfway, each helper starts with a fixed context cost
  (small tasks cost more), it knows nothing of the conversation beyond its brief, parallel helpers can
  collide in the same files, and checking the result costs an extra turn. So it is on by default and yours to switch off.
- You notice: with it on, a reminder arrives right before a helper agent is started; with it off your
  assistant does the work itself in the main conversation.
- Refuse or change: say "helpers on" or "helpers off" to your assistant.

### F16. The media gate (A7b) can be tuned, allowed per file, or switched off
- What: all of it is plain git config, so it works per repository (no flag) or for the whole computer
  (`--global` right after `git config`). Raise the limit: `git config thor.mediagate.maxbytes 52428800`
  (50 MB; 104857600 is 100 MB; a plain number, a value like 50m is not understood and the default is used
  with a notice). Change the video endings: `git config thor.mediagate.extensions "mp4 mov mkv"`; an empty
  value (`""`) stops no file for its type, and the size limit still applies. Switch the whole gate off:
  `git config thor.mediagate.enabled false` (no, off and 0 count as false too). Allow one file on purpose:
  a line `<path> thor-media-ok` in .gitattributes, then `git add .gitattributes`. Suggest a parking
  folder in the refusal: `git config thor.mediagate.parkdir "D:/parked"`. Take a setting back with
  `git config --unset thor.mediagate.maxbytes` (add `--global` for a global one).
- Why: the defaults suit most projects; a project that really keeps a demo video or a large data file
  needs a way to say so that travels with the repository (the attribute) and a person needs a way to say so
  for their own computer (the config).
- You notice: the refusal message prints the same steps, and the exact lines for the files it refused.
- Refuse or change: yes, with the commands above. Removing THOR (F11) removes the gate with the hooks.

### F17. The temp-until-live folder and the tools folder: name them, change the age limit, switch them off
- What: work-folders.json beside the memory: {"temp_until_live": "<full path>", "temp_max_age_days": 30,
  "tools": "<full path>"}; every key is optional and a missing or malformed file means nothing is named.
  install --set-temp-folder <full path|off> --db <memory> and install --set-tools-folder <full path|off>
  --db <memory> write the keys (both may be given in one call). Each path must be a full path to a folder
  that exists and answers (a network path such as \\server\share\tools works); everything is checked before
  anything is written, a file somebody edited into invalid JSON is not overwritten, and the command prints in
  plain words what it set. Naming the temp folder also writes temp_max_age_days (30), so the knob is
  visible; change the number by hand to change the age limit. off removes only that folder's key.
- Why: both are the owner's own folders, so nothing about them can be guessed or defaulted.
- You notice: nothing at all until a folder is named.
- Refuse or change: yes, with the commands above; or delete work-folders.json.

---

