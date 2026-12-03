use super::*;

#[test]
fn a_command_derives_its_own_moments_and_becomes_a_command_target() {
    let mut input = ServeInput::default();
    input.add_command("git push --force origin main");
    assert!(input.moments.contains(&Action::Push));
    assert!(input.targets.contains(&(TargetKind::Command, "git push --force origin main".to_string())));
    assert!(input.context.contains("push"));
    assert_eq!(
        input.command.as_deref(),
        Some("git push --force origin main"),
        "the verbatim command must be kept as written"
    );
}

#[test]
fn a_file_derives_its_own_moments_and_becomes_a_path_target() {
    let mut input = ServeInput::default();
    input.add_file("app/.env");
    assert!(input.moments.contains(&Action::Credentials));
    assert!(input.targets.contains(&(TargetKind::Path, "app/.env".to_string())));
    assert_eq!(
        input.file.as_deref(),
        Some("app/.env"),
        "the verbatim path must be kept as written"
    );
}

/// THE READ-ONLY RULE, moment half: a call that only looks never pushes,
/// installs or deploys, whatever its text mentions - but reading live data
/// is still touching it.
#[test]
fn a_read_only_call_derives_no_moment_that_changes_things() {
    let mut input = ServeInput::default();
    input.add_command("grep -rn \"git push --force\" docs | head");
    assert!(!input.moments.contains(&Action::Push), "{:?}", input.moments);
    let mut input = ServeInput::default();
    input.add_command("git push --force origin main");
    assert!(input.moments.contains(&Action::Push));
    let mut input = ServeInput::default();
    input.add_command("echo x && git push origin main");
    assert!(input.moments.contains(&Action::Push), "a call that pushes is not read-only");
    let mut input = ServeInput::default();
    input.add_command("cat prod-orders.log");
    assert!(input.moments.contains(&Action::ProdData), "reading live data is still touching it: {:?}", input.moments);
}

#[test]
fn an_empty_input_is_empty() {
    assert!(ServeInput::default().is_empty());
}

#[test]
fn adding_the_same_moment_twice_is_not_duplicated() {
    let mut input = ServeInput::default();
    input.add_moment(Action::Publish);
    input.add_moment(Action::Publish);
    assert_eq!(input.moments.len(), 1);
}

// ------------------------------------------ files and hosts in a command

/// In one line: the same file, once as a file and
/// once inside a command, has to reach the same anchor.
#[test]
fn a_command_that_reads_a_file_names_that_file_as_a_target() {
    let paths = paths_in_command("grep -n Refusal thor2/model/src/gate.rs");
    assert_eq!(paths, vec!["thor2/model/src/gate.rs"]);

    let mut input = ServeInput::default();
    input.add_command("grep -n Refusal thor2/model/src/gate.rs");
    assert!(
        input.targets.contains(&(TargetKind::Path, "thor2/model/src/gate.rs".to_string())),
        "the file the command reads must be a Path doel: {:?}",
        input.targets
    );
    assert!(
        input.targets.iter().any(|(k, _)| *k == TargetKind::Command),
        "and the command itself must still be one"
    );
}

/// The exact case from the field report: a bare log filename, greped.
#[test]
fn a_bare_filename_with_an_extension_counts() {
    assert_eq!(paths_in_command("Select-String UP_DONE rebuild-prod.log"), vec!["rebuild-prod.log"]);
}

#[test]
fn windows_and_unc_paths_are_normalised_not_dropped() {
    assert_eq!(paths_in_command("type C:\\Users\\dev\\thor2\\thor.db"), vec!["C:/Users/dev/thor2/thor.db"]);
    assert_eq!(paths_in_command("cat \\\\server\\share\\deploy.log"), vec!["//server/share/deploy.log"]);
}

#[test]
fn a_flag_hands_over_its_value() {
    assert_eq!(paths_in_command("serve --db=/srv/thor/thor.db hook"), vec!["/srv/thor/thor.db"]);
}

#[test]
fn quotes_and_trailing_punctuation_come_off() {
    assert_eq!(paths_in_command("cat 'docs/1.0/SETUP.md';"), vec!["docs/1.0/SETUP.md"]);
}

/// Not a widened trigger: a glob names no one file, and a flag is not a
/// path. Either one turned into a doel would fire facts on commands that
/// never touched the file they are about.
#[test]
fn globs_and_flags_are_not_paths() {
    assert!(paths_in_command("rm -rf target/*.rs").iter().all(|p| !p.contains('*')));
    assert_eq!(paths_in_command("cargo test --all-targets"), Vec::<String>::new());
}

/// Whether a Host binding `binding` is reached by the command, the way the
/// hook compares them.
fn host_binding_reaches(binding: &str, command: &str) -> bool {
    let mut input = ServeInput::default();
    input.add_command(command);
    input.targets.iter().any(|(kind, value)| model::normalize::target_matches(TargetKind::Host, binding, *kind, value))
}

/// A Host binding that carries a port never fired: a URL lost its port and
/// a bare `host:port` token was skipped. Now a binding with a port is
/// reached by a call that names exactly that host and port.
#[test]
fn a_host_binding_with_a_port_is_reached_by_that_host_and_port_only() {
    let binding = "127.0.0.1:27182";
    assert!(host_binding_reaches(binding, "curl http://127.0.0.1:27182/x"), "a URL authority");
    assert!(host_binding_reaches(binding, "nc 127.0.0.1:27182"), "a bare host:port token");
    assert!(host_binding_reaches(binding, "curl -s http://user@127.0.0.1:27182/x?y=1"));
    assert!(!host_binding_reaches(binding, "curl http://127.0.0.1:9999/x"), "another port");
    assert!(!host_binding_reaches(binding, "nc 127.0.0.1:9999"), "another port, bare");
    assert!(!host_binding_reaches(binding, "curl http://127.0.0.1/x"), "no port at all");
    assert!(!host_binding_reaches(binding, "nc 10.0.0.9:27182"), "another host");
    // A binding with no port behaves as it always did.
    assert!(host_binding_reaches("quote.example.com", "curl https://quote.example.com/orders"));
    assert!(host_binding_reaches("quote.example.com", "curl https://quote.example.com:8443/orders"), "a portless binding still reaches the host on any port");
    assert!(host_binding_reaches("quote.example.com", "ssh quote.example.com"));
    assert!(!host_binding_reaches("quote.example.com", "curl https://other.example.com/"));
    // A bare address without a port is still not read as a host.
    assert_eq!(hosts_in_command("ping 127.0.0.1"), Vec::<String>::new());
    assert_eq!(hosts_in_command("nc 127.0.0.1:27182"), vec!["127.0.0.1", "127.0.0.1:27182"]);
    // A file with a colon-number tail is no host.
    assert_eq!(hosts_in_command("grep x src/main.rs:12"), Vec::<String>::new());
}

#[test]
fn a_url_yields_its_host() {
    assert_eq!(hosts_in_command("curl https://quote.example.com/orders?id=3"), vec!["quote.example.com"]);
    // `ssh admin@host` names a host too; the user half is not part of it.
    assert_eq!(hosts_in_command("ssh admin@files.example.com"), vec!["files.example.com"]);
}

#[test]
fn a_bare_hostname_yields_a_host() {
    assert_eq!(hosts_in_command("nslookup shop.example.com"), vec!["shop.example.com"]);
}

/// The hard case, and the reason the source-extension list is consulted:
/// `gate.rs` has exactly the shape of a hostname. Reading it as one would
/// put facts about a server in front of somebody editing a file.
#[test]
fn a_filename_is_never_read_as_a_host() {
    for cmd in ["grep foo model/src/gate.rs", "cat notes.md", "sh deploy.sh", "node build.js"] {
        assert_eq!(hosts_in_command(cmd), Vec::<String>::new(), "{cmd} must name no host");
    }
}

#[test]
fn a_command_naming_a_host_reaches_a_host_anchor() {
    let mut input = ServeInput::default();
    input.add_command("curl -I https://shop.example.com/");
    assert!(
        input.targets.contains(&(TargetKind::Host, "shop.example.com".to_string())),
        "a host anchor must be reachable from a command: {:?}",
        input.targets
    );
}

// ------------------------------------------------- shell_write_targets
//
// THE HOLE: `rm file`, `truncate -s 0 file`, `sed -i ... file`,
// `echo x > file`, `tee file`, `mv other file` and `cp other file` from
// Bash walk straight past a rule anchored at that exact file, because
// a rule that sees only Edit/Write counts only those as writes. Each case below is the one
// real shape a Bash tool call takes for it.

fn removed(path: &str) -> ShellWrite {
    ShellWrite { path: path.to_string(), effect: ShellWriteEffect::Removed }
}
fn emptied(path: &str) -> ShellWrite {
    ShellWrite { path: path.to_string(), effect: ShellWriteEffect::Emptied }
}
fn rewritten(path: &str) -> ShellWrite {
    ShellWrite { path: path.to_string(), effect: ShellWriteEffect::Rewritten }
}

#[test]
fn rm_names_every_argument_as_removed() {
    assert_eq!(shell_write_targets("rm a b"), vec![removed("a"), removed("b")]);
}

#[test]
fn rm_skips_its_own_flags() {
    assert_eq!(shell_write_targets("rm -rf dir"), vec![removed("dir")]);
}

#[test]
fn truncate_s_zero_empties_the_file() {
    assert_eq!(shell_write_targets("truncate -s 0 f"), vec![emptied("f")]);
}

#[test]
fn truncate_a_nonzero_size_rewrites_rather_than_empties() {
    assert_eq!(shell_write_targets("truncate -s 100 f"), vec![rewritten("f")]);
}

#[test]
fn sed_in_place_rewrites_the_file_and_never_its_own_script() {
    assert_eq!(shell_write_targets("sed -i 's/a/b/' f"), vec![rewritten("f")]);
}

#[test]
fn sed_in_place_with_an_expression_or_script_file_names_every_non_flag_as_a_file() {
    assert_eq!(shell_write_targets("sed -i -e 's/a/b/' f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("sed -i --expression=s/a/b/ f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("sed -i --expression 's/a/b/' f g"), vec![rewritten("f"), rewritten("g")]);
    assert_eq!(shell_write_targets("sed -i -f script.sed f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("sed -i --file=script.sed f"), vec![rewritten("f")]);
    assert!(shell_write_targets("sed -i 's/a/b/'").is_empty(), "a script with no file names nothing");
}

#[test]
fn a_bare_redirect_with_a_producer_rewrites_the_file() {
    assert_eq!(shell_write_targets("echo x > f"), vec![rewritten("f")]);
}

#[test]
fn an_append_redirect_always_rewrites_even_with_a_producer() {
    assert_eq!(shell_write_targets("cat a >> f"), vec![rewritten("f")]);
}

#[test]
fn a_redirect_with_no_producer_empties_the_file() {
    assert_eq!(shell_write_targets("> f"), vec![emptied("f")]);
    assert_eq!(shell_write_targets(": > f"), vec![emptied("f")], "the shell no-op idiom names no producer either");
}

/// The redirect of `{ ...; } > f` and `( ... ) > f`
/// belongs to the group, not to a command of its own, and the group's
/// commands are what write the file - it is rewritten, never emptied.
#[test]
fn a_redirect_from_a_group_with_commands_rewrites_the_file() {
    assert_eq!(shell_write_targets("{ cat n; } > f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("( cat n ) > f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("{ sed -n 1,10p old; cat n; sed -n '11,$p' old; } > f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("{ { cat a; }; cat b; } > f"), vec![rewritten("f")], "a nested group counts");
    assert_eq!(shell_write_targets("( { cat a; } ) > f"), vec![rewritten("f")]);
    assert_eq!(shell_write_targets("{ for x in a b; do cat $x; done; } > f"), vec![rewritten("f")]);
}

#[test]
fn a_redirect_from_a_group_that_produces_nothing_still_empties_the_file() {
    assert_eq!(shell_write_targets("{ :; } > f"), vec![emptied("f")]);
    assert_eq!(shell_write_targets("( : ) > f"), vec![emptied("f")]);
    assert_eq!(shell_write_targets("{ { :; }; } > f"), vec![emptied("f")]);
    assert_eq!(shell_write_targets("{ cat n; }; > f"), vec![emptied("f")], "a redirect after the group, on its own");
    assert_eq!(shell_write_targets("( cat n ) && > f"), vec![emptied("f")]);
    assert_eq!(shell_write_targets("{ cat n; } > a; > b"), vec![rewritten("a"), emptied("b")]);
}

#[test]
fn tee_rewrites_the_file_it_names() {
    assert_eq!(shell_write_targets("tee f"), vec![rewritten("f")]);
}

#[test]
fn a_piped_tee_is_still_found_in_its_own_segment() {
    assert_eq!(shell_write_targets("cat notes.md | tee f"), vec![rewritten("f")]);
}

#[test]
fn mv_removes_its_sources_and_rewrites_the_destination() {
    assert_eq!(shell_write_targets("mv a b"), vec![removed("a"), rewritten("b")]);
    assert_eq!(shell_write_targets("mv a b dir/"), vec![removed("a"), removed("b"), rewritten("dir/a"), rewritten("dir/b")]);
    assert_eq!(shell_write_targets("mv -f a b"), vec![removed("a"), rewritten("b")]);
}

#[test]
fn mv_and_cp_with_a_target_directory_write_into_that_directory() {
    assert_eq!(shell_write_targets("mv -t dir a b"), vec![removed("a"), removed("b"), rewritten("dir/a"), rewritten("dir/b")]);
    assert_eq!(shell_write_targets("cp --target-directory=dir src/a"), vec![rewritten("dir/a")]);
    assert_eq!(shell_write_targets("cp -tdir a"), vec![rewritten("dir/a")]);
}

#[test]
fn a_glob_source_is_not_guessed_at() {
    assert_eq!(shell_write_targets("mv *.log b"), vec![rewritten("b")]);
}

#[test]
fn cp_names_only_the_destination_as_rewritten() {
    assert_eq!(shell_write_targets("cp a b"), vec![rewritten("b")]);
}

#[test]
fn git_rm_is_removed_the_same_as_a_bare_rm() {
    assert_eq!(shell_write_targets("git rm f"), vec![removed("f")]);
}

#[test]
fn a_quoted_path_with_a_space_is_read_whole() {
    assert_eq!(shell_write_targets("rm \"my file.txt\""), vec![removed("my file.txt")]);
}

#[test]
fn a_glob_is_ignored_rather_than_guessed_at() {
    assert_eq!(
        shell_write_targets("rm *.log"),
        Vec::<ShellWrite>::new(),
        "a glob names nothing until the shell expands it"
    );
}

#[test]
fn a_sh_c_wrapper_is_unwrapped_to_the_real_command() {
    assert_eq!(shell_write_targets("sh -c \"rm file.txt\""), shell_write_targets("rm file.txt"));
    assert_eq!(shell_write_targets("sh -c \"rm file.txt\""), vec![removed("file.txt")]);
}

#[test]
fn a_bash_lc_wrapper_is_also_unwrapped() {
    assert_eq!(shell_write_targets("bash -lc \"rm file.txt\""), vec![removed("file.txt")]);
}

#[test]
fn a_powershell_command_wrapper_is_unwrapped_to_the_posix_verb_inside() {
    assert_eq!(shell_write_targets("powershell -Command \"rm file.txt\""), vec![removed("file.txt")]);
}

#[test]
fn a_powershell_verb_that_is_not_a_posix_verb_yields_nothing() {
    // The inner text is not one of the POSIX verbs this function knows, which
    // is an acceptable missed case, not a wrong answer - see
    // `shell_write_targets`'s own doc comment.
    assert_eq!(shell_write_targets("powershell -Command \"Remove-Item file.txt\""), Vec::<ShellWrite>::new());
}

#[test]
fn a_plain_read_yields_nothing() {
    assert_eq!(shell_write_targets("cat f"), Vec::<ShellWrite>::new());
}

#[test]
fn a_status_check_yields_nothing() {
    assert_eq!(shell_write_targets("git status"), Vec::<ShellWrite>::new());
}

// ------------------------------------- the same segments as every tooth
//
// Writes are read from the same segments every command tooth reads: a write
// on its own line, inside `$(...)`, and inside a wrapper that is not at the
// head of the line are all found, and what is only data stays data.

/// sh form: a newline ends a command, so `rm` is the head of its own line.
#[test]
fn a_write_on_its_own_line_after_a_cd_is_found() {
    assert_eq!(shell_write_targets("cd x\nrm CLAUDE.md"), vec![removed("CLAUDE.md")]);
}

/// sh form: command substitution `$(...)` runs its command.
#[test]
fn a_write_inside_a_command_substitution_is_found() {
    assert_eq!(shell_write_targets("x=$(rm CLAUDE.md)"), vec![removed("CLAUDE.md")]);
}

/// sh form: `bash -lc '...'` after `&&`, not at the head of the line.
#[test]
fn a_wrapper_that_is_not_at_the_head_of_the_line_is_read() {
    assert_eq!(shell_write_targets("cd x && bash -lc 'rm CLAUDE.md'"), vec![removed("CLAUDE.md")]);
}

/// sh form: a heredoc body fed to `cat` is data, never a command.
#[test]
fn a_heredoc_body_is_never_a_write() {
    assert_eq!(shell_write_targets("cat > notes.md <<'EOF'\nrm CLAUDE.md\nEOF"), vec![rewritten("notes.md")]);
}

/// sh form: `ssh host 'cmd'` runs on another machine.
#[test]
fn a_write_sent_over_ssh_is_never_a_local_write() {
    assert_eq!(shell_write_targets("ssh nas 'rm /srv/CLAUDE.md'"), Vec::<ShellWrite>::new());
    assert_eq!(shell_write_targets("ssh nas bash -s <<'EOF'\nrm CLAUDE.md\nEOF"), Vec::<ShellWrite>::new());
}

/// sh form: a mention in an echo or a search pattern writes nothing.
#[test]
fn a_mention_of_a_write_is_not_a_write() {
    assert_eq!(shell_write_targets("echo 'rm CLAUDE.md'"), Vec::<ShellWrite>::new());
    assert_eq!(shell_write_targets("grep -n 'rm CLAUDE.md' notes.md"), Vec::<ShellWrite>::new());
}

/// sh form: `: > f` on its own line after a cd empties the file.
#[test]
fn an_emptying_redirect_on_its_own_line_is_found() {
    assert_eq!(shell_write_targets("cd x\n: > CLAUDE.md"), vec![emptied("CLAUDE.md")]);
}

/// sh form: `sudo rm` and `/bin/rm` are the same write as `rm`.
#[test]
fn a_write_under_sudo_or_by_full_path_is_found() {
    assert_eq!(shell_write_targets("sudo rm CLAUDE.md"), vec![removed("CLAUDE.md")]);
    assert_eq!(shell_write_targets("/bin/rm CLAUDE.md"), vec![removed("CLAUDE.md")]);
}

/// sh form: a redirect target is a write of its own (the file it names is
/// rewritten) and never a word of the verb it follows, while an fd
/// duplication (`2>&1`) names no file at all.
#[test]
fn a_redirect_target_is_not_an_argument_of_the_verb() {
    assert_eq!(shell_write_targets("rm a 2>/dev/null"), vec![removed("a"), rewritten("/dev/null")]);
    assert_eq!(shell_write_targets("rm a 2>&1"), vec![removed("a")]);
}

/// Each write carries the folder its segment runs in: the cd chain, or a
/// git call's own `-C`.
#[test]
fn each_write_carries_the_folder_of_its_segment() {
    let at = |c: &str| {
        shell_writes_in(&crate::shell::segments(c, crate::shell::Dialect::Sh))
            .into_iter()
            .map(|w| (w.write.path, w.dir.as_deref().map(str::to_string)))
            .collect::<Vec<_>>()
    };
    assert_eq!(at("cd x && rm other.md"), vec![("other.md".to_string(), Some("x".to_string()))]);
    assert_eq!(at("cd x\ncd y\nrm a"), vec![("a".to_string(), Some("x/y".to_string()))]);
    assert_eq!(at("git -C sub rm a"), vec![("a".to_string(), Some("sub".to_string()))]);
    assert_eq!(at("rm a"), vec![("a".to_string(), None)]);
}

/// A `cd` the shell refuses moves nothing (an operand too many, an
/// option bash does not know, a `chdir` bash does not have): the write
/// lands where the call already was, and is judged there.
#[test]
fn a_write_after_a_cd_the_shell_refuses_stays_where_it_was() {
    let at = |c: &str| {
        shell_writes_in(&crate::shell::segments(c, crate::shell::Dialect::Sh))
            .into_iter()
            .map(|w| (w.write.path, w.dir.as_deref().map(str::to_string)))
            .collect::<Vec<_>>()
    };
    for c in ["cd x extra; rm a", "cd -x x; rm a", "chdir x; rm a", "sudo cd x; rm a"] {
        assert_eq!(at(c), vec![("a".to_string(), None)], "{c}");
    }
    assert_eq!(at("cd -P x; rm a"), vec![("a".to_string(), Some("x".to_string()))]);
}

/// sh form: arithmetic is no heredoc. A `<<` in `(( ... ))` or `$[ ... ]`
/// is a shift, so the write on the next line is read; a command inside
/// arithmetic runs, so its write is read too.
#[test]
fn a_write_after_or_inside_arithmetic_is_read() {
    assert_eq!(shell_write_targets("(( y = 1 << 2 ))
rm CLAUDE.md"), vec![removed("CLAUDE.md")]);
    assert_eq!(shell_write_targets("echo $[1<<2]
rm CLAUDE.md"), vec![removed("CLAUDE.md")]);
    assert_eq!(shell_write_targets("for ((i=0; i<<1; i++)); do :; done
rm CLAUDE.md"), vec![removed("CLAUDE.md")]);
    assert_eq!(shell_write_targets("(( $(rm CLAUDE.md) ))"), vec![removed("CLAUDE.md")]);
}
