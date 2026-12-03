//! `mcp --db <path>`: serve the agent surface over stdio for one store.
//! Never creates the store (see `EventStore::open_existing`'s own doc comment)
//! - a typo'd `--db` is a plain startup error, not a fresh, healthy-looking
//!   empty memory.
//!
//! `--code-index-db` and `--repo` are optional and go together: without them
//! the `search_code` tool still exists and says plainly that no index is
//! configured, which is the honest answer. Silently returning no hits would
//! read as "your code does not contain that".

use clap::Parser;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "mcp",
    version = env!("CARGO_PKG_VERSION"),
    about = "Serve THOR's agent surface (remember/revise/retract/resolve/pin/unpin/get/lookup/history/mark/status/search_code/where_used/outline/library/shelve) over stdio or HTTP"
)]
struct Cli {
    /// Path to the core event-log database. Must already exist.
    #[arg(long, value_parser = thor_core::app_data::parse_db_path)]
    db: PathBuf,
    /// Path to a code index built with the `codeindex` command.
    #[arg(long, requires = "repo")]
    code_index_db: Option<PathBuf>,
    /// The git checkout that index was built from. Provenance on every code
    /// answer is measured against this, so it has to be the real one.
    #[arg(long, requires = "code_index_db")]
    repo: Option<PathBuf>,
    /// A DIRECTORY of code indexes, one per project, named `<project>.db`.
    /// Which one applies is resolved from the working directory this server
    /// was started in - the same resolution `serve` uses for everything else
    /// (`serve::project::resolve_project`: a marker file wins, else the git
    /// root's basename). This is the multi-project form: one registration,
    /// and every project gets its own index without naming any of them.
    /// Ignored when `--code-index-db` is given explicitly.
    #[arg(long)]
    code_index_root: Option<PathBuf>,
    /// Serve over HTTP on this address instead of stdio, e.g. 0.0.0.0:5557.
    /// Only for a replica connector that a session away from the main machine
    /// can reach, and only together with `--capture-inbox` - see
    /// `mcp::run_http` for why the port does not open without one.
    #[arg(long, requires = "capture_inbox")]
    http: Option<String>,
    /// Queue every write to this file instead of applying it, for the
    /// authority to drain later (`sync drain --from`). This is what makes a
    /// machine a replica; without it a write here would fork the log away
    /// from the main store.
    #[arg(long, requires = "http")]
    capture_inbox: Option<PathBuf>,
    /// A hostname or address clients will reach this connector at, repeatable.
    /// Required with `--http` on any bind beyond loopback: the transport
    /// refuses a request whose `Host` header is not listed, and its default
    /// list is loopback only. A bare host matches any port.
    #[arg(long = "allowed-host", requires = "http")]
    allowed_hosts: Vec<String>,
}

/// Which code index applies to the directory this process was started in.
/// `None` on anything unusual - not a git checkout, no index built for this
/// project yet - and the code tools then say so plainly rather than answering
/// from somebody else's repository, which would be worse than not answering.
fn resolve_code_index(root: &Path, cwd: Option<&Path>) -> Option<mcp::CodeIndexPaths> {
    let cwd = cwd?;
    // The index is named by the folder itself, not by the project it is filed
    // under: the git hook that refreshes it has no memory to ask.
    let project = serve::project::folder_own_name(cwd)?;
    serve::project::git_root(cwd)?;
    // The checkout the session stands in, a linked worktree included: the answer is measured
    // against the files it really works on, and says so when the index was read from the main
    // checkout, instead of measuring the main checkout and reading "checkout matches".
    let repo = serve::project::checkout_top(cwd);
    let index_db = root.join(format!("{project}.db"));
    index_db.exists().then_some(mcp::CodeIndexPaths { index_db, repo })
}

fn main() {
    // Answered before clap, like `serve`, so the line carries the build id: a
    // tool server older than the hook's checker prints another one.
    if std::env::args().any(|a| thor_core::is_version_flag(&a)) {
        println!("{}", serve::version_line("mcp"));
        return;
    }
    // First thing: the filing of an evaluation report compares this with the
    // installed program (`mcp::note_start`).
    mcp::note_start();
    let cli = Cli::parse();
    // Which report formats this tool server files with, for the Stop (see `mcp::note_build`).
    mcp::note_build(&cli.db);
    // The project of the folder this server runs in is spelled the way the
    // memory already spells it (case, spaces and hyphens do not make a second
    // project). Done once, here: the server's own thread resolves it.
    serve::project::load_known_scopes(&cli.db);
    // Resolved once at startup, the same assumption `resolve_code_index` makes about the working
    // directory. An HTTP connector has no meaningful working directory.
    let cwd = std::env::current_dir().ok();
    let code = match (cli.code_index_db, cli.repo) {
        (Some(index_db), Some(repo)) => Some(mcp::CodeIndexPaths { index_db, repo }),
        // clap's `requires` makes the half-given cases unreachable.
        _ => cli.code_index_root.as_deref().and_then(|root| resolve_code_index(root, cwd.as_deref())),
    };
    // The checkout this server was started in. Used for four things only: the write gate's
    // neighbourhood toll, the worktree-only check refusal, the code index, and as the session's
    // OWN checkout for THOR's trial. The trial itself always runs against the project's REGISTERED
    // working copy (`serve::project::registered_checkout`), never this folder: a server started in
    // one project tries another project's rule in that project's own checkout. A plain topic
    // folder is its own checkout (`plain_root`).
    let root = cwd.as_deref().and_then(|cwd| serve::project::git_root(cwd).or_else(|| serve::project::plain_root(cwd)));
    // When that directory is a linked worktree, `root` above is its MAIN
    // checkout; the worktree itself is kept too, so a check that holds only
    // here can be refused before it is written (see `mcp`'s own
    // `refuse_a_worktree_only_check`).
    let worktree = cwd.as_deref().and_then(serve::project::linked_worktree_root);

    let result = match cli.http {
        Some(bind) => mcp::run_http(&cli.db, &bind, code, cli.capture_inbox, cli.allowed_hosts),
        None => mcp::run_in(&cli.db, code, root, worktree),
    };
    if let Err(e) = result {
        eprintln!("mcp: fatal: {e}");
        std::process::exit(1);
    }
}
