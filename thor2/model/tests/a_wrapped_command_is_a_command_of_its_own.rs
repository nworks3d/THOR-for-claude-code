//! A command behind a wrapper (`timeout 5 deploy-prod`, `env -i FOO=1 deploy-prod`, `echo x |
//! xargs deploy-prod`, `find . -exec deploy-prod {} \;`) is seen as a command of its own, so a rule
//! about `deploy-prod` binds to it exactly as if it ran bare. Ordinary look-alikes that only carry or
//! mention other programs stay free.

use model::shell::{anchor_reaches, call_segments, WRAPPER_PROGRAMS};

fn reaches(command: &str, anchor: &str) -> bool {
    call_segments("Bash", command).iter().any(|s| anchor_reaches(anchor, s))
}

#[test]
fn the_wrapped_forms_are_caught() {
    for command in [
        "deploy-prod --now",
        "timeout 5 deploy-prod --now",
        "timeout -s KILL -k 3 5 deploy-prod --now",
        "env -i FOO=1 BAR=2 deploy-prod --now",
        "env FOO=1 deploy-prod --now",
        "nice -n 10 deploy-prod --now",
        "ionice -c 2 -n 5 deploy-prod --now",
        "stdbuf -oL deploy-prod --now",
        "stdbuf -o L -e 0 deploy-prod --now",
        "time deploy-prod --now",
        "sudo -u bob deploy-prod --now",
        "doas -u bob deploy-prod --now",
        "nohup deploy-prod --now",
        "exec deploy-prod --now",
        "setsid deploy-prod --now",
        "echo x | xargs deploy-prod --now",
        "echo x | xargs -n1 -I{} deploy-prod {}",
        "echo x | xargs -0 -P 4 deploy-prod",
        "echo x | xargs -d '\\n' deploy-prod",
        "find . -exec deploy-prod {} \\;",
        "find . -name x -execdir deploy-prod --now {} +",
        "find . -ok deploy-prod {} \\;",
        "timeout 5 env -i nice -n 1 sudo deploy-prod --now",
        "cd /srv && echo x | xargs deploy-prod",
        "bash -c 'echo x | xargs deploy-prod'",
    ] {
        assert!(reaches(command, "deploy-prod"), "{command}");
    }
}

#[test]
fn the_look_alikes_stay_free() {
    for command in [
        "timeout 5 cargo test",
        "env FOO=1 npm test",
        "find . -name x -exec grep y {} \\;",
        "find . -name deploy-prod",
        "xargs grep deploy-prod",
        "echo deploy-prod | xargs grep y",
        "time git status",
        "grep deploy-prod notes.txt",
        "echo deploy-prod",
        "stdbuf -oL cat deploy-prod.log",
        "nice -n 5 make",
    ] {
        assert!(!reaches(command, "deploy-prod"), "{command}");
    }
    // The wrapped program is its own command: the wrapper itself is no longer the head.
    assert!(reaches("timeout 5 cargo test", "cargo test"));
    assert!(reaches("env FOO=1 npm test", "npm test"));
    assert!(reaches("time git status", "git status"));
    assert!(reaches("find . -name x -exec grep y {} \\;", "grep y"));
}

/// `su -c`, `script -qc`, `wsl`, `parallel` and `docker exec` carry a command past every rule bound
/// to it unless they are looked through.
#[test]
fn su_script_wsl_parallel_and_docker_exec_carry_the_command() {
    for command in [
        "su -c 'deploy-prod --now'",
        "su - root -c 'deploy-prod --now'",
        "su -c 'cd /srv && deploy-prod' bob",
        "script -qc 'deploy-prod --now' /dev/null",
        "script -c 'deploy-prod --now' out.log",
        "wsl -- deploy-prod --now",
        "wsl deploy-prod --now",
        "wsl -d Ubuntu -u root -- deploy-prod --now",
        "parallel deploy-prod ::: a b",
        "parallel -j4 deploy-prod {} ::: a b",
        "docker exec c deploy-prod --now",
        "docker exec -it -e A=1 -w /srv c deploy-prod --now",
        "docker exec -u root c sh -c 'deploy-prod --now'",
    ] {
        assert!(reaches(command, "deploy-prod"), "{command}");
    }
    for command in [
        "su - root",
        "script -q out.log",
        "wsl --list",
        "docker exec c ls",
        "docker ps deploy-prod",
        "parallel gzip ::: deploy-prod",
        "wsl -d deploy-prod -- ls",
    ] {
        assert!(!reaches(command, "deploy-prod"), "{command}");
    }
    assert!(reaches("wsl -- git push origin main", "git push"));
    assert!(reaches("su -c 'git push'", "git push"));
    assert!(reaches("docker exec c git push", "git push"));
}

/// The list the scanner looks through holds the everyday wrappers; each is also caught by the
/// behaviour tests above.
#[test]
fn the_wrapper_list_holds_the_common_wrappers() {
    for name in ["timeout", "env", "nice", "stdbuf", "time", "sudo", "doas", "nohup", "exec", "xargs"] {
        assert!(WRAPPER_PROGRAMS.contains(&name), "{name}");
    }
}

/// `time -p` and `command -p` carry their own flag; the program is the word after it.
#[test]
fn time_and_command_flags_are_not_the_program() {
    for command in ["time -p git push --force", "command -p git push --force", "time -p -v git push --force", "sudo time -p git push --force"] {
        assert!(reaches(command, "git push"), "{command}");
    }
    assert!(!reaches("time -p git status", "git push"));
}

/// `docker exec` hands its words to the program as they are, so an inner script string stays one
/// word and is read as the script it is.
#[test]
fn docker_exec_keeps_a_shell_script_string_whole() {
    for command in [
        "docker exec c sh -c 'git push --force'",
        "docker exec -u root c bash -c 'cd /srv && git push --force'",
        "docker exec c sh -c \"git push --force\"",
    ] {
        assert!(reaches(command, "git push"), "{command}");
    }
    assert!(!reaches("docker exec c sh -c 'git status'", "git push"));
}
