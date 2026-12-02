use super::*;

/// `install --copy-from <backup>`: the whole second-machine setup.
pub(crate) fn copy_install(cli: &Cli, source: String) -> ExitCode {
    let scopes: Vec<String> = if cli.scopes.is_empty() {
        env_value("THOR_COPY_SCOPES").map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
    } else {
        cli.scopes.clone()
    };
    let include_global = cli.include_global || env_flag("THOR_COPY_GLOBAL");
    let Some(serve_exe) = cli.serve_exe.clone().or_else(|| sibling("serve")) else {
        eprintln!("could not work out where `serve` is - name it with --serve-exe");
        return ExitCode::FAILURE;
    };
    let Some(db) = cli.db.clone().or_else(|| default_data_dir().map(|d| thor_core::app_data::resolve(&d.join("thor.db")))) else {
        eprintln!("could not work out where to keep the copy - name it with --db");
        return ExitCode::FAILURE;
    };
    let Some(settings) = cli.settings.clone().or_else(default_settings_path) else {
        eprintln!("could not find your home directory to place settings.json - name it with --settings");
        return ExitCode::FAILURE;
    };
    // A program that is there but cannot start would make every hook fail open.
    if serve_exe.exists() {
        if let Some(problem) = ops::install::launch_problem(&serve_exe) {
            eprintln!("NOTHING WAS SET UP - refusing to write hooks that call a program that does not start. {problem}");
            return ExitCode::FAILURE;
        }
    }
    let request = ops::copy_setup::Request {
        db,
        source,
        scopes,
        include_global,
        whole: cli.whole_memory || env_flag("THOR_COPY_WHOLE"),
        folder: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        settings,
        serve_exe,
    };
    match ops::copy_setup::run(&request) {
        Ok(lines) => {
            lines.iter().for_each(|line| println!("{line}"));
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// The git helpers: write them beside the memory and tell git to use them
/// Only when we
/// know where the indexes live - without an index root there is nothing for a
/// refresh to update, and wiring a machine-wide git setting for nothing is
/// exactly the kind of surprise this installer must not spring. Someone who
/// only keeps notes about a topic may never have installed git, and does not
/// need it: say so, instead of reporting a failed git command.
pub(crate) fn wire_git_hooks(db: &Path, serve_exe: &Path, code_index_root: Option<&Path>) {
    if !githooks::git_available() {
        println!("= git is not installed on this computer. That is fine: it is only needed to keep programming projects searchable, not for topic folders.");
    } else if let Some(root) = code_index_root {
        let hooks_dir = db.parent().map(|d| d.join("githooks"));
        let codeindex_exe = serve_exe.with_file_name(if cfg!(windows) {
            "codeindex.exe"
        } else {
            "codeindex"
        });

        match (hooks_dir, codeindex_exe.exists()) {
            (Some(hooks_dir), true) => {
                let exe = codeindex_exe.display().to_string().replace('\\', "/");
                let index_root = root.display().to_string().replace('\\', "/");
                match githooks::install_git_hooks(&hooks_dir, &exe, &index_root) {
                    Ok(results) => {
                        let added = results.iter().filter(|(_, o)| *o != HookOutcome::AlreadyPresent).count();
                        // The media gate lives in the pre-commit helper: say so
                        // whenever that one was written or changed.
                        let gate_is_new = results
                            .iter()
                            .any(|(event, outcome)| event == "pre-commit" && *outcome != HookOutcome::AlreadyPresent);
                        let say_gate = || {
                            println!("+ git now also stops a commit that adds a video file or a file above 25 MB, in every repository");
                            println!("  its message says what to do instead; the README section \"The media gate\" tells how to allow one file or change the limit");
                        };
                        if added == 0 {
                            println!("= the helpers for programming projects were already in {}", hooks_dir.display());
                        } else {
                            println!("+ wrote {added} small helper(s) for programming projects (git) to {}", hooks_dir.display());
                        }
                        match githooks::wire_hooks_path(&hooks_dir) {
                            Ok(githooks::HooksPathOutcome::Set) => {
                                println!("+ told git to use them, so THOR can keep a programming project searchable after a commit, a merge or pull, a rebase and a branch switch");
                                println!("  your own git hooks keep working: each helper hands control back to them");
                                say_gate();
                            }
                            Ok(githooks::HooksPathOutcome::AlreadyOurs) => {
                                println!("= git was already told to use them");
                                if gate_is_new {
                                    say_gate();
                                }
                            }
                            Ok(githooks::HooksPathOutcome::Foreign(theirs)) => {
                                println!("! git is already set up to use {theirs}, so that was left alone.");
                                println!("  Searching the code of a programming project will not update by itself until that is sorted out. Topic folders are not affected.");
                            }
                            Err(e) => println!("! could not tell git about the helpers: {e}"),
                        }
                    }
                    Err(e) => println!("! could not write the git helpers: {e}"),
                }
            }
            (_, false) => println!(
                "! the program that reads code (codeindex) is not next to {} - skipped the git helpers",
                serve_exe.display()
            ),
            (None, _) => println!("! could not work out where to keep the git helpers - skipped"),
        }
    }
}
