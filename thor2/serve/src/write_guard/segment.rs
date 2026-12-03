//! Judging one simple command: whether its words write a protected path.

use super::*;

pub(crate) fn segment_writes_protected(p: &Protected, words: &[String], cwd: Option<&str>, depth: usize, source: &str) -> bool {
    // PowerShell's `-Path:C:\x` is the two words `-Path` and `C:\x`.
    let normalized = forms::split_colon_params(words);
    let words: &[String] = &normalized;
    let Some((name, rest)) = leader_of(words) else { return false };
    let at = words.len() - rest.len() - 1;
    let is_windows_copier = matches!(name.as_str(), "xcopy" | "robocopy");
    let flag = |w: &String| {
        w.starts_with('-')
            || (w.starts_with('/') && w.len() <= 3 && !w.contains('.'))
            || (is_windows_copier && w.starts_with('/') && !w[1..].contains(['/', '\\', '.']))
    };
    let positionals: Vec<&String> = rest.iter().filter(|w| !flag(w)).collect();
    let any = |items: &[&String]| items.iter().any(|w| p.protects(w, cwd));
    let after_flag = |names: &[&str]| -> Vec<&String> {
        let mut found = Vec::new();
        for (i, w) in rest.iter().enumerate() {
            let lower = w.to_ascii_lowercase();
            if names.contains(&lower.as_str()) {
                if let Some(next) = rest.get(i + 1) {
                    found.push(next);
                }
            }
        }
        found
    };
    // Like `after_flag`, but a flag in `exact` is compared with its case (`cp -t dir` is not `cp -T`).
    let after_exact = |exact: &[&str], insensitive: &[&str]| -> Vec<&String> {
        let mut found = Vec::new();
        for (i, w) in rest.iter().enumerate() {
            if exact.contains(&w.as_str()) || insensitive.contains(&w.to_ascii_lowercase().as_str()) {
                if let Some(next) = rest.get(i + 1) {
                    found.push(next);
                }
            }
        }
        found
    };
    let has_flag = |names: &[&str]| rest.iter().any(|w| names.contains(&w.to_ascii_lowercase().as_str()));
    match name.as_str() {
        n if SHELLS.contains(&n) => {
            // `bash -c '...'`, `powershell -Command "..."`: read the quoted program too.
            // `cmd /c mklink ...` and `bash -c cp ...` carry the command as plain words.
            let inline = rest
                .iter()
                .position(|w| matches!(w.to_ascii_lowercase().as_str(), "/c" | "/k" | "-c" | "-lc" | "-command" | "-c:"))
                .is_some_and(|i| rest.len() > i + 1 && (depth >= MAX_NESTING_DEPTH || segment_writes_protected(p, &rest[i + 1..], cwd, depth + 1, source)));
            // `powershell -EncodedCommand <base64>`: the program is hidden in the text.
            let encoded = matches!(n, "powershell" | "pwsh")
                && rest.iter().enumerate().any(|(i, w)| {
                    forms::is_encoded_command_flag(w)
                        && rest.get(i + 1).and_then(|payload| forms::decode_encoded_command(payload)).is_some_and(|program| command_writes_protected(p, &program, cwd, depth + 1))
                });
            inline || encoded || rest.iter().any(|w| w.contains(' ') && command_writes_protected(p, w, cwd, depth + 1))
        }
        "iex" | "invoke-expression" => command_writes_protected(p, &rest.join(" "), cwd, depth + 1),
        "rm" | "del" | "erase" | "rmdir" | "rd" | "remove-item" | "ri" | "unlink" | "shred" => {
            positionals.iter().any(|w| p.removal_protects(w, cwd))
        }
        "tee" | "truncate" | "touch" | "tee-object" | "export-csv" | "export-clixml" | "export-alias" => any(&positionals),
        "mv" | "move" | "move-item" | "mi" | "rename-item" | "ren" | "rename" | "rni" => {
            // The source is removed and the destination is written.
            let named = after_flag(&["-destination"]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match (named.first(), positionals.split_last()) {
                (Some(d), _) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                (None, Some((last, init))) => (init.to_vec(), Some(*last)),
                (None, None) => (Vec::new(), None),
            };
            positionals.iter().any(|w| p.removal_protects(w, cwd)) || dest.is_some_and(|d| dest_receives(p, d, &sources, cwd))
        }
        "set-content" | "sc" | "add-content" | "ac" | "clear-content" | "clc" | "out-file" => {
            // The text being written (`-Value`) is data, not a target.
            let mut targets = Vec::new();
            let mut skip = false;
            for w in rest {
                if skip {
                    skip = false;
                } else if matches!(w.to_ascii_lowercase().as_str(), "-value" | "-inputobject") {
                    skip = true;
                } else if !flag(w) {
                    targets.push(w);
                }
            }
            any(&targets)
        }
        "cp" | "copy" | "copy-item" | "cpi" | "xcopy" | "robocopy" | "rsync" => {
            // Only the DESTINATION is written: the one named by -Destination or -t, else the last
            // (the second for xcopy and robocopy). A folder that receives a file named like a
            // protected one counts; so does a whole tree copied into a protected folder.
            let named = after_exact(&["-t", "--target-directory"], &["-destination"]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match named.first() {
                Some(d) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                None if is_windows_copier => (positionals.iter().take(1).copied().collect(), positionals.get(1).copied()),
                None => match positionals.split_last() {
                    Some((last, init)) => (init.to_vec(), Some(*last)),
                    None => (Vec::new(), None),
                },
            };
            let whole_tree = is_windows_copier
                || name == "rsync"
                || rest.iter().any(|w| {
                    let l = w.to_ascii_lowercase();
                    matches!(l.as_str(), "-r" | "--recursive" | "-a" | "--archive") || l.starts_with("-rec") || (l.starts_with('-') && !l.starts_with("--") && l[1..].contains(['r', 'a']) && l.len() <= 4 && name == "cp")
                });
            // `cp -l` and `cp -s` make a hard or symbolic link to the source: a way in later.
            // `robocopy <folder> x /MOVE` takes the files out of the source: that deletes them there.
            let moves = name == "robocopy" && has_flag(&["/move", "/mov"]);
            if moves && sources.iter().any(|s| p.removal_protects(s, cwd) || p.touches_dir(s, cwd)) {
                return true;
            }
            let linking = name == "cp"
                && rest.iter().any(|w| matches!(w.as_str(), "--link" | "--symbolic-link") || (w.starts_with('-') && !w.starts_with("--") && w[1..].contains(['l', 's'])));
            (linking && sources.iter().any(|s| p.protects(s, cwd) || p.touches_dir(s, cwd)))
                || dest.is_some_and(|d| dest_receives(p, d, &sources, cwd) || (whole_tree && p.receives_tree(d, cwd)))
        }
        "install" if is_the_unix_install(&words[at], rest) => {
            let named = after_exact(&["-t", "--target-directory"], &[]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match named.first() {
                Some(d) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                None => match positionals.split_last() {
                    Some((last, init)) => (init.to_vec(), Some(*last)),
                    None => (Vec::new(), None),
                },
            };
            dest.is_some_and(|d| dest_receives(p, d, &sources, cwd))
        }
        "dd" => rest.iter().any(|w| w.to_ascii_lowercase().strip_prefix("of=").is_some_and(|v| p.protects(v, cwd))),
        "curl" => {
            // `-o f`, `-sSLo f`, `-of`, `--output f`, `--output=f`, PowerShell's `-OutFile f`.
            let targets = after_flag(&["-o", "--output", "-outfile"]);
            let direct = rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd)));
            let clustered = forms::cluster_values(rest, &['o']).iter().any(|(_, v)| p.protects(v, cwd));
            direct || clustered || any(&targets) || after_flag(&["--output-dir"]).iter().any(|w| p.touches_dir(w, cwd))
        }
        "wget" => {
            let direct = rest.iter().any(|w| w.strip_prefix("--output-document=").is_some_and(|v| p.protects(v, cwd)));
            let clustered = forms::cluster_values(rest, &['O', 'o']).iter().any(|(_, v)| p.protects(v, cwd));
            let folders = forms::cluster_values(rest, &['P']).iter().any(|(_, v)| p.touches_dir(v, cwd));
            direct
                || clustered
                || folders
                || any(&after_flag(&["-o", "--output-document", "--output-file", "-outfile"]))
                || after_flag(&["-p", "--directory-prefix"]).iter().any(|w| p.touches_dir(w, cwd))
        }
        // `-OutFile` and its short forms (`-o`, `-out`, `-outf`...).
        "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" | "start-bitstransfer" => {
            let named = rest.iter().enumerate().filter(|(_, w)| {
                let l = w.to_ascii_lowercase();
                l == "-o" || l == "-destination" || (l.len() >= 3 && "-outfile".starts_with(l.as_str()))
            });
            // `Start-BitsTransfer <source> <destination>`: the second position is the destination.
            let by_position = name == "start-bitstransfer" && positionals.get(1).is_some_and(|d| p.protects(d, cwd));
            by_position || named.filter_map(|(i, _)| rest.get(i + 1)).any(|w| p.protects(w, cwd))
        }
        "start-transcript" => any(&after_flag(&["-path", "-literalpath", "-outputdirectory"])),
        "sponge" | "script" => any(&positionals),
        "uniq" | "split" => positionals.get(1).is_some_and(|a| p.protects(a, cwd)),
        "ssh" => any(&after_exact(&["-E"], &[])),
        "fsutil" => positionals.iter().any(|w| p.protects(w, cwd) || p.touches_dir(w, cwd)),
        "patch" => any(&positionals) || any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "sort" => any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "pandoc" | "gpg" | "gpg2" => any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "openssl" => any(&after_flag(&["-out"])),
        "zip" => positionals.first().is_some_and(|a| p.protects(a, cwd)),
        "ed" | "red" | "ex" => any(&positionals),
        "vi" | "vim" | "nvim" | "view" => has_flag(&["-es", "-s", "-e"]) && any(&positionals),
        "expand" => positionals.len() >= 2 && positionals.last().is_some_and(|d| p.protects(d, cwd) || p.receives_tree(d, cwd)),
        "makecab" => positionals.get(1).is_some_and(|d| p.protects(d, cwd)),
        // `forfiles /p <folder> /c "cmd /c del @file"`: a command run on every file of the folder.
        "forfiles" => {
            let command = after_flag(&["/c"]).first().map(|c| c.to_ascii_lowercase()).unwrap_or_default();
            let folder = after_flag(&["/p"]).first().map(|f| f.to_string()).or_else(|| cwd.map(str::to_string));
            let writes = ["del", "erase", "rd ", "rmdir", "move", "ren ", "rename", "copy", "xcopy", "robocopy", "type", ">"].iter().any(|m| command.contains(m));
            (writes && folder.is_some_and(|f| p.touches_dir(&f, cwd) || p.removal_protects(&f, cwd)))
                || (!command.is_empty() && command_writes_protected(p, &command, cwd, depth + 1))
        }
        "busybox" => !rest.is_empty() && (depth >= MAX_NESTING_DEPTH || segment_writes_protected(p, rest, cwd, depth + 1, source)),
        // A program that only carries another along (`xargs rm`, `timeout 5 cp`): the command it runs.
        n if model::shell::WRAPPER_PROGRAMS.contains(&n) => {
            let i = model::shell::skip_wrapper(n, words, at);
            i < words.len() && (depth >= MAX_NESTING_DEPTH || segment_writes_protected(p, &words[i..], cwd, depth + 1, source))
        }
        // Only the forms that write a file: `-hashfile` and `-dump` only read.
        "certutil" => {
            let writes = ["-urlcache", "-decode", "-decodehex", "-encode", "-encodehex", "-split", "-verifyctl"].iter().any(|f| has_flag(&[f]));
            writes && rest.iter().any(|w| p.protects(w, cwd))
        }
        "bitsadmin" => has_flag(&["/transfer", "/addfile"]) && rest.iter().any(|w| p.protects(w, cwd)),
        "sed" => {
            let in_place = rest.iter().any(|w| {
                w.starts_with("--in-place") || (w.starts_with('-') && !w.starts_with("--") && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') && w[1..].contains('i'))
            });
            (in_place && any(&positionals)) || rest.iter().any(|w| sed_script_writes_protected(p, w, cwd))
        }
        "find" => {
            // `find <store> -delete` and `find <store> -exec rm {} ;`, unless `-name` rules out state files.
            let paths: Vec<&String> = rest.iter().take_while(|w| !w.starts_with('-') && !matches!(w.as_str(), "(" | "!")).collect();
            let deletes = rest.iter().enumerate().any(|(i, w)| {
                w == "-delete"
                    || (matches!(w.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                        && rest.get(i + 1).is_some_and(|c| REMOVERS.contains(&command_name(c).as_str()) || matches!(command_name(c).as_str(), "mv" | "truncate")))
            });
            let names: Vec<String> = after_flag(&["-name", "-iname"]).iter().map(|n| n.to_ascii_lowercase()).collect();
            let could_match = |f: &String| p.pattern_could_match_state(f);
            let ruled_out = !names.is_empty() && !names.iter().any(could_match);
            let prints_to = rest.iter().enumerate().any(|(i, w)| {
                matches!(w.as_str(), "-fprint" | "-fprint0" | "-fprintf" | "-fls") && rest.get(i + 1).is_some_and(|f| p.protects(f, cwd))
            });
            prints_to || (deletes && !ruled_out && paths.iter().any(|w| p.touches_dir(w, cwd) || p.removal_protects(w, cwd)))
        }
        "tar" => {
            let letters_c = rest.first().is_some_and(|w| !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphabetic()) && w.contains(['c', 'r', 'u']) && !w.contains('x'));
            let letters_x = rest.first().is_some_and(|w| !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphabetic()) && w.contains('x'));
            let extracts = letters_x
                || rest.iter().any(|w| w == "--extract" || w == "--get" || (w.starts_with('-') && !w.starts_with("--") && w.contains('x')));
            let dirs = forms::cluster_values(rest, &['C']);
            let long = rest.iter().filter_map(|w| w.strip_prefix("--directory=")).chain(after_flag(&["--directory"]).into_iter().map(String::as_str));
            let creates = letters_c || rest.iter().any(|w| matches!(w.as_str(), "--create" | "--append" | "--update") || (w.starts_with('-') && !w.starts_with("--") && w[1..].contains(['c', 'r', 'u']) && !w[1..].contains('x')));
            let old_style = if letters_c && rest[0].contains('f') { rest.get(1).cloned() } else { None };
            if creates && !extracts && old_style.is_some_and(|a| p.protects(&a, cwd)) {
                return true;
            }
            let archive = forms::cluster_values(rest, &['f']).into_iter().map(|(_, v)| v).chain(rest.iter().filter_map(|w| w.strip_prefix("--file=")).map(str::to_string)).chain(after_flag(&["--file"]).into_iter().cloned());
            if creates && !extracts && archive.into_iter().any(|a| p.protects(&a, cwd)) {
                return true;
            }
            extracts && (dirs.iter().any(|(_, d)| p.receives_tree(d, cwd)) || long.into_iter().any(|d| p.receives_tree(d, cwd)))
        }
        "unzip" => forms::cluster_values(rest, &['d']).iter().any(|(_, d)| p.receives_tree(d, cwd)),
        "7z" | "7za" | "7zr" => match rest.first().map(String::as_str) {
            Some("x") | Some("e") => rest.iter().any(|w| w.strip_prefix("-o").is_some_and(|d| !d.is_empty() && p.receives_tree(d, cwd))),
            // `7z a <archive> files`: the archive is written.
            Some("a") | Some("u") | Some("d") => positionals.get(1).is_some_and(|a| p.protects(a, cwd)),
            _ => false,
        },
        "expand-archive" => {
            let dest = after_flag(&["-destinationpath"]);
            let dest: Vec<&String> = if dest.is_empty() { positionals.iter().skip(1).copied().collect() } else { dest };
            dest.iter().any(|d| p.receives_tree(d, cwd))
        }
        "compress-archive" => any(&after_flag(&["-destinationpath"])),
        "git" => git_writes_protected(p, rest, &positionals, cwd),
        // A link, a junction or a hard link to a protected folder opens it up to every later write.
        "ln" | "mklink" => positionals.iter().any(|w| p.touches_dir(w, cwd)),
        "sqlite3" => {
            let whole = words[at..].join(" ").to_ascii_lowercase();
            let dot_writes = [".output", ".once", ".backup", ".save", ".log", ".excel", ".recover"].iter().any(|m| whole.contains(m));
            (p.mentions_any(&whole) || p.mentions_a_locked_file(&whole)) && (SQL_WRITES.iter().any(|m| whole.contains(m)) || dot_writes)
        }
        n if INTERPRETERS.contains(&n) => {
            // `perl -pi -e ... <protected>` edits the file in place.
            let in_place = matches!(n, "perl" | "ruby")
                && rest.iter().any(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('i'))
                && positionals.iter().any(|w| p.protects(w, cwd));
            // `gawk -i inplace '...' <protected>` and `awk '{print > FILENAME}' <protected>`.
            let awk_in_place = matches!(n, "awk" | "gawk")
                && rest.windows(2).any(|w| w[0] == "-i" && w[1].eq_ignore_ascii_case("inplace") || w[0].eq_ignore_ascii_case("-iinplace"))
                && positionals.iter().any(|w| p.protects(w, cwd));
            let awk_to_its_input = matches!(n, "awk" | "gawk") && source.contains("FILENAME") && positionals.iter().any(|w| p.protects(w, cwd));
            in_place || awk_in_place || awk_to_its_input || interp::writes_protected(p, n, source, cwd, depth)
        }
        _ => {
            // A one-line.NET or `New-Item` write names its target inside a longer argument.
            let whole = words[at..].join(" ").to_ascii_lowercase();
            let links = ["symboliclink", "junction", "hardlink"].iter().any(|m| whole.contains(m));
            let text = words[at..].join(" ");
            let folders = DOTNET_FOLDER_WRITES.iter().any(|m| whole.contains(m));
            (DOTNET_WRITES.iter().any(|m| whole.contains(m) && !dotnet_call_only_reads(p, m, &text, cwd))
                || matches!(name.as_str(), "new-item" | "ni" | "set-item" | "si"))
                && (p.names_any(&words[at..].join(" "))
                    || (p.mentions_a_locked_file(&whole) && p.mention_in_lock_folder(&whole, cwd))
                    || ((links || folders) && p.mentions_any(&whole)))
        }
    }
}
