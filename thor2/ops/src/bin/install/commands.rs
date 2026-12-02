use super::*;

/// `install --tidy --plan <file>` and `install --tidy-undo`: see `ops::tidy`.
pub(crate) fn tidy_main(cli: &Cli) -> ExitCode {
    let Some(db) = cli.db.clone().filter(|d| d.is_file()) else {
        eprintln!("REFUSED: name the memory with --db (an existing thor.db). Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let Some(home) = serve::claude_dirs::home_dir() else {
        eprintln!("REFUSED: could not find your home folder. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    serve::project::load_known_scopes(&db);
    let result = if cli.tidy_undo {
        ops::tidy::undo(&db, &home)
    } else {
        let plan = cli.plan.clone().unwrap_or_default();
        match std::fs::read_to_string(&plan) {
            Ok(text) => ops::tidy::tidy(&db, &text, &home),
            Err(e) => Err(format!("cannot read the plan {}: {e}. Nothing was changed.", plan.display())),
        }
    };
    match result {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// `install --uninstall [--finish [--delete-memory]]`: see `ops::uninstall`.
pub(crate) fn uninstall_main(cli: &Cli) -> ExitCode {
    let Some(db) = cli.db.clone().or_else(|| default_data_dir().map(|d| thor_core::app_data::resolve(&d.join("thor.db")))) else {
        eprintln!("NOTHING WAS CHANGED: could not work out which memory to remove - name it with --db");
        return ExitCode::FAILURE;
    };
    let Some(targets) = ops::uninstall::Targets::found_in_environment(cli.settings.clone(), cli.mcp_json.clone(), db) else {
        eprintln!("NOTHING WAS CHANGED: could not find your home folder to find Claude Code's files");
        return ExitCode::FAILURE;
    };
    if cli.finish {
        let Some(bin_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else {
            eprintln!("NOTHING WAS CHANGED: could not work out where THOR's programs are");
            return ExitCode::FAILURE;
        };
        return match ops::uninstall::phase_two(&targets, &bin_dir, cli.delete_memory, &ops::uninstall::RealProcesses) {
            Ok(report) => {
                for line in report.plain_lines() {
                    println!("{line}");
                }
                if report.has_problems() {
                    ExitCode::FAILURE
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    match ops::uninstall::phase_one(&targets, &ops::uninstall::RealGit) {
        Ok(report) => {
            for line in report.plain_lines() {
                println!("{line}");
            }
            if report.has_problems() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("NOTHING WAS FULLY REMOVED: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The switch a run of the installer is, for the one neutral line a changed setting file gets
/// (`serve::mode_files`): `install --set-language` and its kin, else plain `install`.
pub(crate) fn switch_of(cli: &Cli) -> String {
    let switches: [(&str, bool); 20] = [
        ("--set-mode", cli.set_mode.is_some()),
        ("--set-plan", cli.set_plan.is_some()),
        ("--set-weekly-check", cli.set_weekly_check.is_some()),
        ("--set-recording", cli.set_recording.is_some()),
        ("--set-language", cli.set_language.is_some()),
        ("--set-helpers", cli.set_helpers.is_some()),
        ("--set-starter-rules", cli.set_starter_rules.is_some()),
        ("--set-changelog-flow", cli.set_changelog_flow.is_some()),
        ("--set-connections", cli.set_connections.is_some()),
        ("--set-git-hooks", cli.set_git_hooks.is_some()),
        ("--set-reply-rules", cli.set_reply_rules.is_some()),
        ("--set-temp-folder", cli.set_temp_folder.is_some()),
        ("--set-tools-folder", cli.set_tools_folder.is_some()),
        ("--set-backup", cli.set_backup.is_some()),
        ("--set-maintainer-project", cli.set_maintainer_project.is_some()),
        ("--uninstall", cli.uninstall),
        ("--tidy", cli.tidy),
        ("--tidy-undo", cli.tidy_undo),
        ("--copy-from", cli.copy_from.is_some()),
        ("--register-root", cli.register_root),
    ];
    switches.iter().find(|(_, on)| *on).map(|(name, _)| format!("install {name}")).unwrap_or_else(|| "install".to_string())
}
