use super::*;

#[derive(Parser)]
#[command(
    name = "install",
    version = env!("CARGO_PKG_VERSION"),
    about = "Set THOR up: create the store, wire the hooks, register the tool server"
)]
pub(crate) struct Cli {
    /// The settings.json to install the hooks into. Backed up to <path>.bak
    /// first. Defaults to Claude Code's own per-user file
    /// (~/.claude/settings.json) - name one only to write somewhere else.
    #[arg(long)]
    pub(crate) settings: Option<PathBuf>,

    /// The file to register the tool server in. Backed up the same way.
    /// Defaults to Claude Code's per-user MCP config (~/.claude.json), so the
    /// agent can write its memory in every project. Name one to write
    /// elsewhere (a project's own .mcp.json, say).
    #[arg(long = "mcp-json")]
    pub(crate) mcp_json: Option<PathBuf>,

    /// Install the hooks WITHOUT registering the tool server. The agent will
    /// then be able to READ its memory but never write to it - only for the
    /// rare case where that is what you actually want.
    #[arg(long = "no-mcp")]
    pub(crate) no_mcp: bool,

    /// The `serve` binary the hooks will call. Defaults to the one next to
    /// this installer.
    #[arg(long = "serve-exe")]
    pub(crate) serve_exe: Option<PathBuf>,

    /// The `mcp` binary the agent writes through. Defaults to the one next to
    /// this installer.
    #[arg(long = "mcp-exe")]
    pub(crate) mcp_exe: Option<PathBuf>,

    /// Where the memory lives. Defaults to the per-user data directory, never
    /// next to the binaries: a store inside a build output directory is one
    /// `cargo clean` away from being gone.
    #[arg(long, value_parser = thor_core::app_data::parse_db_path)]
    pub(crate) db: Option<PathBuf>,

    /// A directory of code indexes, one per project. Defaults to `codeindex`
    /// beside the store.
    #[arg(long = "code-index-root")]
    pub(crate) code_index_root: Option<PathBuf>,

    /// Give the current folder its own memory scope under this key. Without
    /// one, everything stored while working here lands in the shared memory
    /// that every project sees.
    #[arg(long)]
    pub(crate) project: Option<String>,

    /// Give THIS plain folder - one subject, with its notes and files in it,
    /// no code and no git needed - a memory of its own, named after the
    /// folder. Run it from inside that folder. It adds one small hidden file,
    /// `.thor-project`, and touches nothing else in the folder.
    #[arg(long, conflicts_with = "project")]
    pub(crate) topic: bool,

    /// Set ONLY the connection between THOR and Claude Code, `on` or `off`, and
    /// nothing else. `off` removes THOR's own entries from Claude Code's
    /// settings file (nothing else there is touched) and records your no
    /// beside the memory, so a later plain install does not wire them again
    /// and the health check calls it your choice, not a problem. `on` wires
    /// them again. Claude Code must be closed completely and opened again for
    /// either to take effect. Needs --db.
    #[arg(
        long = "set-connections",
        value_name = "on|off",
        conflicts_with_all = ["project", "topic", "register_root", "mcp_json", "no_mcp", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_changelog_flow", "set_git_hooks", "set_reply_rules", "copy_from"]
    )]
    pub(crate) set_connections: Option<String>,

    /// Set ONLY THOR's helpers in git, `on` or `off`, and nothing else. `off`
    /// tells git to stop using THOR's helper folder (only when it is THOR's;
    /// another tool's setting is left alone) and records your no beside the
    /// memory. The code of a project then stops being refreshed after a
    /// commit, and the check against video and very large files stops too.
    /// `on` wires them again. Needs --db.
    #[arg(
        long = "set-git-hooks",
        value_name = "on|off",
        conflicts_with_all = ["project", "topic", "register_root", "settings", "mcp_json", "no_mcp", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_changelog_flow", "set_connections", "set_reply_rules", "copy_from"]
    )]
    pub(crate) set_git_hooks: Option<String>,

    /// Set ONLY the reply rules (the small file next to the memory that keeps
    /// your assistant's replies short and tidy), `on` or `off`, and nothing
    /// else. `off` sets the whole file aside (your changes in it are kept) and
    /// records your no beside the memory; `on` puts it back. Needs --db.
    #[arg(
        long = "set-reply-rules",
        value_name = "on|off",
        conflicts_with_all = ["project", "topic", "register_root", "settings", "mcp_json", "no_mcp", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_changelog_flow", "set_connections", "set_git_hooks", "copy_from"]
    )]
    pub(crate) set_reply_rules: Option<String>,

    /// One THOR per computer account: when Claude Code is already connected to
    /// another memory, a plain install refuses. This moves the connection
    /// (its four entries) to the memory named with --db.
    #[arg(long = "move-to-this-store")]
    pub(crate) move_to_this_store: bool,

    /// Register ONLY: record the folder this is run from as its project's
    /// working copy, and nothing else - no settings, no hooks, no tool server,
    /// no code index. Run it from inside the checkout (or, for a plain topic
    /// folder, inside the folder: it is marked as a topic first). Needs --db,
    /// so it registers into the memory your assistant really uses. The project
    /// is the one the folder already resolves to (its .thor-project marker,
    /// else its folder name).
    #[arg(
        long = "register-root",
        conflicts_with_all = ["project", "topic", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root"]
    )]
    pub(crate) register_root: bool,

    /// With --register-root, for a project checked out on TWO machines at
    /// different paths (opt-in; leave it off on a one-machine setup): register
    /// this checkout for this machine only. A second checkout on this same
    /// machine is still refused. Add --ask-main on a machine that keeps a
    /// copy of the memory (a laptop): nothing is written, and the one command
    /// to run on the main machine is printed instead.
    #[arg(long = "per-machine", requires = "register_root")]
    pub(crate) per_machine: bool,

    /// With --per-machine: write nothing here and print the command for the
    /// main machine (the memory has one writer, so only the main machine can
    /// record a registration).
    #[arg(long = "ask-main", requires = "per_machine")]
    pub(crate) ask_main: bool,

    /// Main machine only: register the working copy of --project at --root for
    /// the machine named here (the id `--per-machine --ask-main` printed). The
    /// folder is on the other machine, so it is not looked at.
    #[arg(
        long = "register-machine-root",
        value_name = "MACHINE_ID",
        requires_all = ["project", "root_path"],
        conflicts_with_all = ["register_root", "topic"]
    )]
    pub(crate) register_machine_root: Option<String>,

    /// The checkout's absolute path on the other machine (see
    /// --register-machine-root).
    #[arg(long = "root", id = "root_path", value_name = "PATH")]
    pub(crate) root_path: Option<PathBuf>,

    /// Set ONLY the mode of the bug nudge, `release`, `test` or `off` (nothing is
    /// then offered or sent, ever, and a later install keeps it off), and nothing
    /// else. THOR finds some of its own bugs and offers one per session to
    /// the agent, to be written up for the public THOR repository. In
    /// `release` the agent asks you for a go and then opens the issue; in
    /// `test` (a development setup) it only shows the write-up to you and
    /// pushes nothing. A normal install picks `release` on every build,
    /// source builds included, and never changes a mode already set; only
    /// this flag makes `test`. Needs --db.
    #[arg(
        long = "set-mode",
        value_name = "MODE",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root"]
    )]
    pub(crate) set_mode: Option<String>,

    /// Set ONLY the plan THOR works by, `max` or `small` (Pro and anything
    /// smaller), and nothing else. THOR reads your plan from Claude Code's own
    /// settings file at install; this records YOUR answer when it is wrong or
    /// when the file does not say. On `max` the weekly check runs daily while
    /// something is found wrong; on `small` it runs strictly once a week, so
    /// your limit stays for your own work. Needs --db.
    #[arg(
        long = "set-plan",
        value_name = "PLAN",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_weekly_check"]
    )]
    pub(crate) set_plan: Option<String>,

    /// Set ONLY whether THOR's weekly check asks by itself, `on` or `off`, and
    /// nothing else. `off` stops the automatic ask at the end of a turn; you can
    /// still type /thor-eval yourself. Needs --db.
    #[arg(
        long = "set-weekly-check",
        value_name = "on|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan"]
    )]
    pub(crate) set_weekly_check: Option<String>,

    /// Set ONLY the backup of the memory, and nothing else: `local` (a git
    /// folder beside the memory, nothing leaves this machine), a place you name
    /// (a folder on a NAS or another computer, or a private repository address),
    /// or `off` (removes just the hook that runs the backup; copies already made
    /// stay). A fresh install wires NO backup: nothing is backed up until you
    /// choose here. It runs the backup once to prove it works. Needs --db.
    #[arg(
        long = "set-backup",
        value_name = "local|PLACE|off",
        conflicts_with_all = ["project", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_recording", "topic"]
    )]
    pub(crate) set_backup: Option<String>,

    /// Set ONLY whether THOR keeps the record of real tool calls and replies
    /// (`on` or `off`), and nothing else. The record stays on this machine,
    /// redacted, and lets THOR find rules that would wrongly block you. `off`
    /// stops all new recording and the sweep then says it has no data. Needs --db.
    #[arg(
        long = "set-recording",
        value_name = "on|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "topic"]
    )]
    pub(crate) set_recording: Option<String>,

    /// Set ONLY the language your assistant talks to you in (`nl`, `en`, `de`,
    /// `fr` or `es`), or `off`, and nothing else. Once a language is set, a
    /// reply meant for you that clearly reads as another language is sent back
    /// once to be rewritten. With none set, no language is checked. Running it
    /// twice changes nothing the second time. Needs --db.
    #[arg(
        long = "set-language",
        value_name = "CODE|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_helpers", "set_temp_folder", "set_tools_folder", "topic", "copy_from"]
    )]
    pub(crate) set_language: Option<String>,

    /// Set ONLY helper-agent mode, `on` or `off`, and nothing else. It is ON in
    /// a new memory. `off` retracts the five notes about helper agents (your
    /// assistant then does the work itself in the chat); `on` stores them again
    /// (your assistant hands work to cheaper helper agents and keeps the chat
    /// free). Running it twice changes nothing the second time. Needs --db.
    #[arg(
        long = "set-helpers",
        value_name = "on|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "topic"]
    )]
    pub(crate) set_helpers: Option<String>,

    /// Set ONLY the starter work rules, `on` or `off`, and nothing else. They
    /// are on in a new memory. `off` retracts the work-habit notes of the
    /// starting set (the reminders to run tests before saying done, never commit
    /// a secret, check your work, and so on) so your assistant is no longer
    /// reminded of them; `on` stores them again. The notes THOR itself needs,
    /// the helper notes and the changelog notes are not touched. Running it
    /// twice changes nothing the second time. Needs --db.
    #[arg(
        long = "set-starter-rules",
        value_name = "on|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_changelog_flow", "set_connections", "set_git_hooks", "set_reply_rules", "set_temp_folder", "set_tools_folder", "topic", "copy_from"]
    )]
    pub(crate) set_starter_rules: Option<String>,

    /// Set ONLY the answer to "shall I keep a changelog and version numbers for
    /// this project?", `on` or `off`, and nothing else. Run it from inside the
    /// project: the answer is kept for that project alone, beside the memory.
    /// `on` also makes sure the notes that know the flow are in the memory;
    /// `off` hides them in this project and the question is never raised there
    /// again. Running it twice changes nothing the second time. Needs --db.
    #[arg(
        long = "set-changelog-flow",
        value_name = "on|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_temp_folder", "set_tools_folder", "topic", "copy_from"]
    )]
    pub(crate) set_changelog_flow: Option<String>,

    /// Set ONLY the temp-until-live folder, and nothing else: the folder that
    /// holds one sub-folder per production, named <YYYY-MM-DD>_<repo>_<subject>,
    /// each with a STATUS.txt whose first line starts with "STATUS:" (a
    /// production that is finished has "STATUS: live" there and may be deleted).
    /// Give the full path, or `off` to switch it off. A session start then says,
    /// once a day, which productions may be deleted or are older than 30 days.
    /// THOR only reads the folder and deletes nothing. Needs --db.
    #[arg(
        long = "set-temp-folder",
        value_name = "PATH|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_helpers", "topic", "copy_from"]
    )]
    pub(crate) set_temp_folder: Option<String>,

    /// Set ONLY the tools folder, and nothing else: the folder that holds one
    /// sub-folder per reusable helper tool, each with a README.txt (or
    /// README.md) whose first line says in one sentence what the tool does.
    /// Give the full path, or `off` to switch it off. Every session start then
    /// lists the tools to your assistant, and a turn is held once to tidy up
    /// script files left outside any git repository. THOR only reads the
    /// folder. Needs --db.
    #[arg(
        long = "set-tools-folder",
        value_name = "PATH|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_helpers", "topic", "copy_from"]
    )]
    pub(crate) set_tools_folder: Option<String>,

    /// Set ONLY the project that maintains THOR itself, and nothing else. A
    /// project whose working copy holds THOR's own source needs no setup; this
    /// names one that does not (a project of its own that works on a THOR
    /// fork, say). Give its name, or `off` to remove the name. That project's
    /// sessions are then told about the THOR changes the evaluations of other
    /// projects asked for. Needs --db.
    #[arg(
        long = "set-maintainer-project",
        value_name = "NAME|off",
        conflicts_with_all = ["project", "settings", "mcp_json", "no_mcp", "serve_exe", "mcp_exe", "code_index_root", "register_root", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_temp_folder", "set_tools_folder", "topic", "copy_from"]
    )]
    pub(crate) set_maintainer_project: Option<String>,

    /// Put the person's loose files in order: carry out a plan (--plan) of
    /// `[{"folder": "<absolute path>", "files": ["<absolute path>", ...]}]`.
    /// Each folder is made if needed and given its own memory exactly as
    /// --topic does, and each file is moved into it. Never deletes, never
    /// overwrites (a taken name becomes "name (2)"), never touches a file
    /// outside the home folder or inside a git repository, and refuses the
    /// home folder, Desktop, Documents, Downloads, a drive root and a
    /// program's own folders. Every move is written to an undo log beside the
    /// memory. Needs --db.
    #[arg(
        long = "tidy",
        requires = "plan",
        conflicts_with_all = ["project", "mcp_exe", "no_mcp", "serve_exe", "code_index_root", "register_root", "topic", "copy_from", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_temp_folder", "set_tools_folder", "uninstall", "tidy_undo"]
    )]
    pub(crate) tidy: bool,

    /// With --tidy: the JSON file that holds the plan.
    #[arg(long = "plan", value_name = "FILE", requires = "tidy")]
    pub(crate) plan: Option<PathBuf>,

    /// Put the files of the newest tidy-up back where they were (never
    /// overwriting anything; the folders it made stay). Needs --db.
    #[arg(
        long = "tidy-undo",
        conflicts_with_all = ["project", "mcp_exe", "no_mcp", "serve_exe", "code_index_root", "register_root", "topic", "copy_from", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_temp_folder", "set_tools_folder", "uninstall"]
    )]
    pub(crate) tidy_undo: bool,

    /// Take THOR out again, step one (Claude Code may be running): removes only
    /// THOR's own connections from Claude Code's settings, THOR's note-saving
    /// connection, the /thor-eval command and git's global hooks folder when it
    /// is THOR's. It never removes git, Python, the Visual C++ runtime or any
    /// other program. Ends by saying to restart Claude Code. Needs --db.
    #[arg(
        long = "uninstall",
        conflicts_with_all = ["project", "mcp_exe", "no_mcp", "serve_exe", "code_index_root", "register_root", "topic", "copy_from", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_language", "set_helpers", "set_temp_folder", "set_tools_folder"]
    )]
    pub(crate) uninstall: bool,

    /// With --uninstall: step two, after Claude Code was closed and opened again.
    /// Refuses while a THOR program is still running, removes the saved copies
    /// of Claude Code's settings files, and keeps your memory unless you add
    /// --delete-memory. Ends by naming the program folder to delete.
    #[arg(long = "finish", requires = "uninstall")]
    pub(crate) finish: bool,

    /// With --uninstall --finish: also delete the memory and its side files
    /// (your safety copies in backup-repo stay). Without it the memory is kept.
    #[arg(long = "delete-memory", requires = "finish")]
    pub(crate) delete_memory: bool,

    /// SECOND MACHINE: set THOR up as a read-only COPY of another machine's
    /// memory, built from that machine's backup, in this one command. Give the
    /// backup as a folder (a share on a NAS), a bare repository or a git
    /// address. Connects the hooks, makes the copy, writes no tool server (a
    /// note written on a copy would fork the memory). The same value can be
    /// given as the environment variable THOR_COPY_FROM, which is how the
    /// one-line download command passes it on.
    #[arg(
        long = "copy-from",
        value_name = "BACKUP",
        conflicts_with_all = ["project", "mcp_json", "no_mcp", "mcp_exe", "register_root", "register_machine_root", "topic", "set_mode", "set_plan", "set_weekly_check", "set_backup", "set_recording", "set_helpers"]
    )]
    pub(crate) copy_from: Option<String>,

    /// With --copy-from: hold only this project (repeat the flag, or give
    /// THOR_COPY_SCOPES with commas). Without any, the project of the folder
    /// you run this in. Everything else stays out of the copy file.
    #[arg(long = "scope", value_name = "PROJECT")]
    pub(crate) scopes: Vec<String>,

    /// With --copy-from: also hold the general work rules (the items that
    /// belong to no project). Also read from THOR_COPY_GLOBAL=1.
    #[arg(long = "include-global")]
    pub(crate) include_global: bool,

    /// With --copy-from: hold the whole notes memory, not a selection (every
    /// project, and the records of what fired: use it only on a machine you
    /// trust; the personal library file is never copied). Also read from
    /// THOR_COPY_WHOLE=1. It wins over --scope and --include-global.
    #[arg(long = "whole-memory")]
    pub(crate) whole_memory: bool,
}

/// A value from the environment, ignoring an empty one.
pub(crate) fn env_value(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// A yes/no value from the environment: 1, true, yes or on.
pub(crate) fn env_flag(name: &str) -> bool {
    env_value(name).is_some_and(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}
