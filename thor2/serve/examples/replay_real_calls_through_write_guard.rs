//! Replays real tool calls through the guard for the files only Claude Code and
//! THOR write, and lists every call it would refuse. It reads the real machine's
//! record of calls, so it is an example and not a test.
//!
//!   cargo run -p serve --example replay_real_calls_through_write_guard -- \
//!       --store <THOR's memory folder> --programs <THOR's program folder> \
//!       --claude <Claude Code's folder> (--db <thor.db> | --file <real-calls.jsonl>)
//!
//! With `--db` the calls of the last 5 days are loaded from that memory. With
//! `--file` the file holds one JSON row per call (`k`, `tool`, `in`, `cwd`, `ok`)
//! and the name lock of the memory's folder (`owner-prompts.jsonl`,
//! `unpin-owner-go.json`) is on as well. The output is one `REFUSED` line per
//! refused call, then the totals; a refused call that ran fine is a false block.
//!
//! Exits 0 after printing, 2 when an option is missing.

use serve::write_guard::{refusal, Protected};
use std::path::{Path, PathBuf};

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(store), Some(programs), Some(claude)) = (option(&args, "--store"), option(&args, "--programs"), option(&args, "--claude")) else {
        eprintln!("needs --store, --programs and --claude, and one of --db or --file; see the top of this example");
        std::process::exit(2);
    };
    let guard = Protected::new(Some(Path::new(&store)), Some(Path::new(&programs)), &[PathBuf::from(claude)]);
    let guard = if option(&args, "--file").is_some() && option(&args, "--db").is_none() {
        guard.and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"])
    } else {
        guard
    };
    let (mut total, mut refused, mut refused_ok) = (0usize, 0usize, 0usize);
    let mut judge = |tool: &str, input: Option<&serde_json::Value>, cwd: Option<&str>, ok: Option<bool>| {
        total += 1;
        if refusal(&guard, tool, input, cwd).is_some() {
            refused += 1;
            if ok == Some(true) {
                refused_ok += 1;
            }
            let shown: String = input.map(|i| i.to_string()).unwrap_or_default().chars().take(400).collect();
            println!("REFUSED ok={ok:?} {tool} {shown}");
        }
    };
    if let Some(db) = option(&args, "--db") {
        for call in serve::corpus::load_calls(Path::new(&db), serve::time::now_unix() - 5 * 86_400) {
            judge(&call.tool, Some(&call.input), None, call.ok);
        }
    } else if let Some(file) = option(&args, "--file") {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for line in text.lines().filter(|l| l.contains("\"k\":\"c\"")) {
            let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            judge(row["tool"].as_str().unwrap_or(""), row.get("in"), row["cwd"].as_str(), row["ok"].as_bool());
        }
    } else {
        eprintln!("needs --db or --file");
        std::process::exit(2);
    }
    println!("calls {total}, refused {refused}, of which ran fine {refused_ok}");
}
