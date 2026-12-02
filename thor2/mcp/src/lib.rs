//! The MCP surface: the door an agent uses to read and write THOR 2.0's
//! memory directly, over stdio (`rmcp`, mirroring the running 1.0 server's
//! own recipe in `thor/src/mcp.rs` - same crate, same stdio transport, a much
//! smaller tool set because 2.0 has a much smaller model: five kinds and one
//! write gate instead of one kind doing three jobs).
//!
//! Sixteen tools, and deliberately no more. Six keep a fact honest, two make
//! or unmake a standing rule, three read, three answer questions about the
//! code, and two open a second, fully separate lane for the owner's everyday
//! knowledge:
//!
//!   remember declare a NEW item, through `model::store::declare` - the
//!             write gate's refusal grounds apply unconditionally, and a
//!             refusal comes back as a loud, reasoned reply, never silence
//!             and never a partial write.
//!   revise correct an EXISTING item, through `model::store::revise` -
//!             the same gate, plus its own field-preservation check (no
//!             field the item already carried may silently vanish).
//!   retract take a wrong item OUT (`model::store::retract`). A reason is
//!             required. Nothing is deleted: the log keeps every step.
//!   resolve settle an entity with more than one head
//!             (`model::store::resolve`), the state `get` calls DIVERGED.
//!   pin add the Always binding (`model::store::revise`) so an item is
//!             served in full at every session start - idempotent, and
//!             refused (loudly) when this kind may carry no binding at all.
//!   unpin remove the Always binding (`model::store::revise`) -
//!             idempotent, and refused (loudly) when that would leave the
//!             item with no binding left to ever fire on.
//!   get show one item whole, by id, through `model::store::show`.
//!   history walk one item's whole life (`model::store::history`), oldest
//!             first, retractions included.
//!   lookup search - every project, archive kinds included, exactly the
//!             doctrine `serve::lookup` documents for surface 4 (OPZOEKEN);
//!             also the only door onto a `Lookup` item's own key.
//!   search_code substring search over the indexed SOURCE
//!             (`serve::lookup::search_code`).
//!   where_used who defines and who uses one symbol name
//!             (`serve::lookup::where_used`) - the blast radius of a change.
//!   outline what one file declares, in line order
//!             (`serve::lookup::outline`).
//!   mark record that an item actually helped
//!             (`serve::mark::record_useful`) - recorded and reported, but
//!             it decides nothing about what fires.
//!   status what the store holds right now: counts per kind, how many
//!             fireable items never fired, how many were served repeatedly, how many
//!             carry no falsifier (`serve::status::store_status`).
//!   library read the second lane: the owner's everyday knowledge - recipes,
//!             books, a training log and the like - through the `library`
//!             crate, which depends on nothing from the code side at all.
//!   shelve write into that same second lane. Different in kind from the
//!             fourteen above, not just a fourteenth-and-fifteenth: nothing
//!             filed here can ever be injected, ranked against a standing
//!             rule, or counted toward any cap - see `library`'s own
//!             Cargo.toml for why that is a dependency-graph guarantee, not
//!             a promise kept by care.
//!
//! Every code answer carries the commit its index was read at and whether the
//! checkout has moved on since, so a stale line number is always a LABELLED
//! stale line number.
//!
//! Why retract, resolve and history are here and were not before: without
//! them an agent can fill this memory but cannot maintain it. A fact that is
//! simply wrong has no way out, a diverged entity stays stuck forever, and
//! nobody can see what a fact said before. All three read and write through
//! `model`, so the write gate still governs everything that lands.
//!
//! Why pin and unpin are here and were not before: a standing rule in 2.0 is
//! an item bound `Always` (served in full at every session start, by the
//! hook that selects only `Always`-bound items - see this crate's own note
//! below on why that hook has no tool of its own here) - but nothing in this
//! crate could add or remove that binding during a session.
//! 1.0 had `pin`/`unpin`; 2.0 simply had no tool onto the same capability, so
//! an agent could notice a rule ought to stand (or ought to stop standing)
//! and have no way to act on it. Both go through `model::store::revise`, so
//! the same write gate that governs `revise` governs these two as well.
//!
//! What is NOT here, on purpose: a tool for session start, the moment of
//! action, or the prompt surface. Those three are hooks (CONTRACT.md) - they
//! fire on their own, unprompted, at the moment they apply. Handing an agent
//! a tool that calls them itself would recreate exactly the "one ranked pool
//! an agent chooses from" that 2.0 was built to remove. A companion test
//! under this crate's own `tests/` directory greps this crate's source for
//! each of those three surfaces' own entry points and fails if any of them
//! is ever named in this crate's code.
//!
//! Failure policy at this boundary (CONTRACT.md's two policies, applied to
//! an MCP tool rather than a CLI): `remember`/`revise`/`pin`/`unpin`/`mark`
//! are write and declare, so a refusal is always prose with the reason and
//! the fix, never swallowed. `get`/`lookup`/`status` are read, so a broken or
//! missing store comes back as a plain, honest error text - never a panic,
//! and never an empty reply that could be mistaken for "nothing found".

use model::item::{Binding, Item, Kind, Severity, TargetKind};
use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, Meta, ServerCapabilities, ServerInfo};
use rmcp::{tool, tool_handler, tool_router, ServerHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use thor_core::event_store::EventStore;
use thor_core::inbox::{self, InboxOp};

#[macro_use]
mod secret;
mod arg_shapes;
mod args;
mod capture;
mod checker;
mod collections;
mod failed_call;
mod filing;
mod handler;
mod pins;
mod refusals;
mod render;
mod revise_plan;
mod run;
mod server;
mod shelf;
mod stamp;
mod tools_code;
mod tools_declare;
mod tools_library;
mod tools_mark;
mod tools_read;
mod tools_standing;
mod verdicts;
mod warnings;

pub use arg_shapes::*;
pub use args::*;
pub use capture::*;
pub use checker::*;
pub use failed_call::*;
pub use run::*;
pub use secret::*;
pub use server::*;
pub use warnings::*;
use collections::*;
use filing::*;
use pins::*;
use refusals::*;
use render::*;
use revise_plan::*;
use shelf::*;
use stamp::*;
use verdicts::*;

#[cfg(test)]
mod tests {
    use super::*;
    use model::item::{Check, Kind as ItemKind, Severity as ItemSeverity};

    /// A Claude Code session id, the shape `serve::attest` requires of a
    /// session whose refusals count as field evidence.
    const FIXTURE_SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

    /// A token in what a call says beside the note (a reason, a disputed call, a place) is
    /// refused and never said back; the arguments the write gate reads itself are left to it.
    #[test]
    fn a_secret_in_an_argument_beside_the_note_is_refused() {
        let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
        for raw in [
            serde_json::json!({"id": "x", "because": format!("the deploy logs in with {token}")}),
            serde_json::json!({"id": "x", "reason": format!("wrong since {token} was rotated")}),
            serde_json::json!({"id": "x", "kind": "rule", "text": "t", "legitimate_calls": [format!("curl -H {token} https://a.example")]}),
            serde_json::json!({"id": "x", "place": {"command": format!("gh auth login --with-token {token}")}}),
        ] {
            let refused = secret_in_arguments(&RawArgs(raw)).expect("a token in an argument is refused");
            assert!(refused.starts_with("REFUSED:") && refused.contains("GitHub token") && refused.contains("Nothing was written"), "{refused}");
            assert!(!refused.contains(&token) && !refused.contains("ghp_Q"), "never says the value back: {refused}");
        }
        for raw in [
            serde_json::json!({"id": "x", "because": "the version line moves with every release"}),
            serde_json::json!({"id": "x", "replace_from": token.clone(), "replace_to": "the GH_TOKEN variable in .env"}),
            serde_json::json!({"id": "x", "text": format!("left to the gate: {token}"), "tags": [token.clone()]}),
        ] {
            assert_eq!(secret_in_arguments(&RawArgs(raw)), None);
        }
    }

    /// A code answer whose index came from another checkout says so, and a list the limit cut
    /// says how many there are in all.
    #[test]
    fn a_code_answer_names_another_checkout_and_a_cut_list() {
        let mut p = serve::lookup::CodeProvenance {
            indexed_commit: "abc1234".to_string(),
            current_commit: Ok("abc1234".to_string()),
            files_differ: Some(0),
            uncommitted_changed: Some(0),
            other_checkout: None,
        };
        assert_eq!(drift_line(&p), "indexed at commit abc1234, checkout matches.");
        p.other_checkout = Some(("C:/work/repo".to_string(), "C:/work/repo-worktree".to_string()));
        let line = drift_line(&p);
        assert!(line.contains("another checkout") && line.contains("C:/work/repo-worktree") && line.contains("open the real file"), "{line}");
        assert_eq!((shown_of(3, 3), shown_of(3, 12)), ("3".to_string(), "3 of 12".to_string()));
    }

    /// Defect 63: `targets` given as a plain string names the shape wanted.
    #[test]
    fn a_wrong_targets_shape_names_the_shape_wanted() {
        let remember = |targets: serde_json::Value| {
            serde_json::from_value::<RememberArgs>(serde_json::json!({"id": "x", "kind": "rule", "text": "t", "targets": targets}))
        };
        let revise = |targets: serde_json::Value| serde_json::from_value::<ReviseArgs>(serde_json::json!({"id": "x", "targets": targets}));
        for err in [
            remember(serde_json::json!("git push")).err().unwrap().to_string(),
            remember(serde_json::json!(["git push"])).err().unwrap().to_string(),
            remember(serde_json::json!([{"value": "git push"}])).err().unwrap().to_string(),
            revise(serde_json::json!("git push")).err().unwrap().to_string(),
        ] {
            assert!(err.contains("\"kind\": \"path\"|\"dir\"|\"symbol\"|\"command\"|\"project\"|\"route\"|\"host\""), "{err}");
            assert!(err.contains("\"value\""), "{err}");
        }
        let ok = remember(serde_json::json!([{"kind": "command", "value": "git push"}])).unwrap();
        assert_eq!(ok.targets.len(), 1);
        assert!(remember(serde_json::Value::Null).unwrap().targets.is_empty());
        assert!(revise(serde_json::Value::Null).unwrap().targets.is_none());
    }

    /// A list given as one string, or an entry that is not a string, names the
    /// field and the shape wanted, the same way `targets` does.
    #[test]
    fn a_wrong_list_shape_names_the_field_and_the_shape_wanted() {
        let remember = |field: &str, value: serde_json::Value| {
            let mut args = serde_json::json!({"id": "x", "kind": "rule", "text": "t"});
            args[field] = value;
            serde_json::from_value::<RememberArgs>(args)
        };
        let revise = |field: &str, value: serde_json::Value| {
            let mut args = serde_json::json!({"id": "x"});
            args[field] = value;
            serde_json::from_value::<ReviseArgs>(args)
        };
        for field in ["moments", "tags", "check_literals", "legitimate_calls", "may_change", "accept_refusing"] {
            let err = remember(field, serde_json::json!("push")).err().unwrap().to_string();
            assert!(err.contains(&format!("{field} was given a string")) && err.contains(&format!("{field}: [\"push\"]")), "{err}");
            assert!(!err.contains("invalid type"), "serde's bare wording must not be what the caller reads: {err}");
            let err = revise(field, serde_json::json!("push")).err().unwrap().to_string();
            assert!(err.contains(&format!("{field} was given a string")) && err.contains("list of strings"), "{err}");
            let err = revise(field, serde_json::json!(["ok", 7])).err().unwrap().to_string();
            assert!(err.contains(&format!("{field}[1] is a number")) && err.contains("must be a string"), "{err}");
            let ok = remember(field, serde_json::json!(["a", "b"]));
            assert!(ok.is_ok(), "{field}: a real list still parses");
            assert!(remember(field, serde_json::Value::Null).is_ok(), "{field}: null reads as no list");
        }
        let err = remember("always", serde_json::json!("true")).err().unwrap().to_string();
        assert!(err.contains("always was given the string \"true\"") && err.contains("always: true"), "{err}");
        let err = revise("always", serde_json::json!(1)).err().unwrap().to_string();
        assert!(err.contains("always was given a number"), "{err}");
        assert!(remember("always", serde_json::json!(true)).unwrap().always);
        assert_eq!(revise("always", serde_json::json!(false)).unwrap().always, Some(false));
        assert_eq!(revise("always", serde_json::Value::Null).unwrap().always, None);
        assert_eq!(revise("moments", serde_json::json!(["push"])).unwrap().moments, Some(vec!["push".to_string()]));
        assert_eq!(revise("tags", serde_json::json!([])).unwrap().tags, Some(Vec::new()));
        assert_eq!(revise("tags", serde_json::Value::Null).unwrap().tags, None);
    }

    /// Field case: `append` together with `replace_from` was refused with a
    /// sentence that did not say what to do, and the tool description did not
    /// say that the two cannot be combined.
    #[tokio::test]
    async fn append_with_replace_from_is_refused_and_says_what_to_do() {
        let srv = server();
        stored(&srv, "combo-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                append: Some("and more".to_string()),
                replace_from: Some("CHANGELOG.md".to_string()),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("append and replace_from together"), "it names what was combined: {reply}");
        assert!(reply.contains("two revise calls") && reply.contains("Nothing was changed"), "it names the way on: {reply}");
        assert_eq!(body(&srv, "combo-1").await, "the changelog lives in CHANGELOG.md at the repo root");

        // The two steps it suggests each work on their own.
        let first = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                replace_from: Some("CHANGELOG.md".to_string()),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(first.starts_with("revised"), "{first}");
        let second = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(second.starts_with("revised"), "{second}");
        assert_eq!(body(&srv, "combo-1").await, "the changelog lives in HISTORY.md at the repo root and more");
    }

    #[tokio::test]
    async fn replace_to_without_replace_from_is_refused_instead_of_ignored() {
        let srv = server();
        stored(&srv, "combo-2", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-2".to_string(),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED") && reply.contains("replace_to was given without replace_from"), "{reply}");
        assert!(reply.contains("Nothing was changed"), "{reply}");
    }

    #[test]
    fn the_revise_description_says_the_body_changes_one_way_per_call() {
        let description = ThorMcpServer::tool_router()
            .list_all()
            .into_iter()
            .find(|tool| tool.name == "revise")
            .and_then(|tool| tool.description.map(|d| d.to_string()))
            .expect("revise has a description");
        assert!(description.contains("exactly ONE way per call") && description.contains("never two of them together"), "{description}");
    }

    // ----------------------------------------------- the lookup answer's size cap

    fn big_report(id: &str, text: String) -> RememberArgs {
        RememberArgs { text, expires: Some("2027-01-01".to_string()), ..blank_report(id) }
    }

    /// Field case: a lookup returned 115k to 175k characters and Claude Code
    /// refused it. Long Report bodies are cut with their id and the way to read
    /// the rest; a short rule stays whole and keeps its rank.
    #[tokio::test]
    async fn a_lookup_answer_is_capped_and_a_short_rule_is_never_pushed_out_by_a_long_report() {
        let srv = server_knowing(&["test-project"]);
        for n in 0..12 {
            let words: Vec<String> = (0..900).map(|i| format!("w{n}x{i}")).collect();
            let text = format!("zebrafish evaluation report {n}: {}", words.join(" "));
            let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report(&format!("long-report-{n:02}"), text))).await;
            assert!(stored.starts_with("stored"), "{stored}");
        }
        stored(&srv, "short-zebrafish-rule", "A zebrafish rule that is short and must stay whole.").await;

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("zebrafish".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.chars().count() <= 20_000, "{} characters", reply.chars().count());
        assert!(reply.contains("A zebrafish rule that is short and must stay whole."), "the short rule stays whole: {reply}");
        assert!(reply.contains("short-zebrafish-rule"), "{reply}");
        assert!(reply.contains("use get with id long-report-"), "a cut hit names its id and get: {reply}");
        let cut_line = reply.lines().last().unwrap_or("");
        assert!(cut_line.contains("12 result(s) above were cut"), "the reply ends with how many were cut: {reply}");
    }

    #[tokio::test]
    async fn a_lookup_answer_that_fits_is_not_changed_and_says_nothing_about_cuts() {
        let srv = server_knowing(&["test-project"]);
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report("small-1", "a short octopus note".to_string()))).await;
        assert!(stored.starts_with("stored"), "{stored}");
        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("octopus".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("small-1 (Report): a short octopus note\n"), "{reply}");
        assert!(!reply.contains("cut"), "{reply}");
    }

    #[test]
    fn the_cap_cuts_only_what_it_must() {
        let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
        // Fits whole: nothing is cut.
        let (lines, cut) = lookup_hit_lines(&[hit("a", 100), hit("b", 200)], 18_500);
        assert_eq!(cut, 0);
        assert!(!lines.contains("cut"), "{lines}");
        // Two long, one short: only the long ones are cut, the short one is whole.
        let hits = [hit("long-1", 50_000), hit("short", 80), hit("long-2", 50_000)];
        let (lines, cut) = lookup_hit_lines(&hits, 18_500);
        assert_eq!(cut, 2);
        assert!(lines.chars().count() <= 18_500, "{} characters", lines.chars().count());
        assert!(lines.contains(&format!("short (Report): {}\n", "x".repeat(80))), "the short hit is whole");
        assert!(lines.contains("use get with id long-1 for the rest") && lines.contains("use get with id long-2 for the rest"));
        assert!(lines.find("long-1").unwrap() < lines.find("short").unwrap() && lines.find("short").unwrap() < lines.find("long-2").unwrap(), "order is kept");
        // The cut keeps the first part, on a character boundary.
        let (lines, _) = lookup_hit_lines(&[("e".to_string(), "e (Report): ".to_string(), "\u{e9}".repeat(40_000))], 1_000);
        assert!(lines.starts_with("e (Report): \u{e9}\u{e9}"), "{}", &lines[..40]);
        // Even 25 huge hits keep a readable first part each.
        let many: Vec<_> = (0..25).map(|n| hit(&format!("r{n:02}"), 100_000)).collect();
        let (lines, cut) = lookup_hit_lines(&many, 18_500);
        assert_eq!(cut, 25);
        assert!(lines.chars().count() <= 20_000, "{} characters", lines.chars().count());
    }

    fn server() -> ThorMcpServer {
        ThorMcpServer::new(EventStore::in_memory().unwrap())
    }

    /// A server whose store already holds these collections, seeded through the
    /// OWNER'S path rather than the agent's door.
    ///
    /// Since `refuse_a_new_collection`, filing into a collection nobody has
    /// named is refused at the agent door on purpose, so a fixture that needs a
    /// scope can no longer conjure one by writing into it - which is the whole
    /// point of that door and would otherwise be quietly untested.
    fn server_knowing(scopes: &[&str]) -> ThorMcpServer {
        let mut store = EventStore::in_memory().unwrap();
        for scope in scopes {
            let seed = model::item::Item {
                id: format!("seed-{scope}"),
                kind: Kind::Report,
                text: format!("the owner named the collection '{scope}'"),
                bindings: Vec::new(),
                severity: None,
                project: Some(scope.to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        ThorMcpServer::new(store)
    }

    /// One real firing of `id`, recorded the way the hook records it - a
    /// verdict needs something it fired on (see `mark`'s never-served
    /// refusal).
    fn fired_once(srv: &ThorMcpServer, id: &str) {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            "s",
            "l",
            "hook",
            "2026-09-26T00:00:00Z",
            &[id.to_string()],
            Some("a test call"),
        );
    }

    // --------------------------------------------- two-track fixtures

    /// `tags` without THOR's own `teeth:` label - the label every tried
    /// Rule/Orientation carries which a test about the
    /// writer's own tags does not care about.
    fn teeth_free(tags: &[String]) -> Vec<String> {
        tags.iter().filter(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX)).cloned().collect()
    }

    /// The check the roadmap fixtures carry: a forbidden marker on an Always
    /// rule, named in the text (A4) and biting through THOR's own trial (a
    /// write carrying it is refused, an empty one is not) - so these tests
    /// about check PLUMBING keep a real, stored check with no working copy.
    fn roadmap_check() -> Check {
        Check::Forbidden { literals: vec!["zz-roadmap-marker".to_string()] }
    }

    fn roadmap_rule(id: &str) -> RememberArgs {
        let mut args = base_remember(id);
        // A check that refuses and a reason tag saying nothing can catch the
        // mistake are never introduced together (the gate refuses it).
        args.tags = vec!["roadmap".to_string()];
        args.text = "the roadmap lives in ROADMAP.md at the repo root; never write zz-roadmap-marker".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["zz-roadmap-marker".to_string()];
        args
    }

    /// A git checkout of project `key` holding `files`, registered as that
    /// project's working copy the way the installer writes it (raw: a test
    /// holds no `SystemActor`). Its own empty hooks path (builder rule 11).
    fn registered_checkout(srv: &ThorMcpServer, key: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(key);
        std::fs::create_dir_all(&root).unwrap();
        let hooks = dir.path().join("no-hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        for args in [vec!["init", "-q"], vec!["config", "core.hooksPath", hooks.to_str().unwrap()]] {
            let out = std::process::Command::new("git").arg("-C").arg(&root).args(&args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        std::fs::write(root.join(".thor-project"), format!("{key}\n")).unwrap();
        for (rel, content) in files {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let top = serve::project::checkout_top(&root);
        let record = Item {
            id: model::store::project_opened_id(key),
            kind: Kind::Report,
            text: format!("Project {key}: a fixture record."),
            bindings: vec![],
            severity: None,
            project: Some(key.to_string()),
            tags: vec!["project-record".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let body = model::store::canonical_body(&record).unwrap();
        let body = format!(
            "{},\"root\":{},\"root_at\":\"2026-09-28T10:00:00Z\"}}",
            &body[..body.len() - 1],
            serde_json::to_string(&top.to_string_lossy()).unwrap()
        );
        srv.store
            .lock()
            .unwrap()
            .append_event("install", "install", "installer", thor_core::event_store::EventKind::FactCreated, &record.id, None, &body)
            .unwrap();
        assert!(serve::project::registered_checkout(&srv.store.lock().unwrap(), Some(key)).is_ok(), "fixture: registered");
        dir
    }

    /// An item written straight into the log, the way an older build wrote
    /// it - for a test about what the log already holds (a check that went
    /// false), which the trial would refuse to write today.
    fn seed_raw(srv: &ThorMcpServer, item: &Item) {
        let body = serde_json::to_string(item).unwrap();
        srv.store
            .lock()
            .unwrap()
            .append_event("legacy", &item.id, "migration", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body)
            .unwrap();
    }

    fn base_remember(id: &str) -> RememberArgs {
        RememberArgs {
            // These fixtures pin rules that also name a place; the owner's pin rule asks a reason for that.
            because: Some("fixture: this note must hold in every conversation".to_string()),
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: id.to_string(),
            kind: "rule".to_string(),
            text: "never force-push to main".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            // Gate ground 11 asks every heavy rule whether it can refuse. This
            // one is bound Always, so there is no literal to forbid: banning
            // "--force" everywhere would refuse the sentence that documents the
            // rule. The tag is the honest answer, not a way around the gate.
            // Carries BOTH teeth answers on purpose: the tests below rebind this
            // fixture to a command target, and a heavy command-anchored item needs
            // the sharper answer (ground 11, continued) while the unbound form needs
            // the generic one. Saying both keeps one fixture usable for either shape.
            tags: vec![
                format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX),
                format!(
                    "{}a test fixture where 'the same command' is also the legitimate one",
                    model::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
                ),
            ],
            expires: None,
            key: None,
            falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![],
            always: true,
        }
    }

    // ----------------------------------------------------- refusal is loud

    /// The tool says an Orientation with no binding is refused, so it is: the
    /// same call that a Rule gets refused for.
    #[tokio::test]
    async fn an_orientation_with_no_binding_is_refused_through_the_tool() {
        let srv = server();
        let mut args = base_remember("unbound-orientation");
        args.kind = "orientation".to_string();
        args.severity = None;
        args.always = false;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("Orientation with no binding"), "{reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "nothing is written on a refusal");
    }

    /// A tool server pointed at a read-only copy writes nothing, whichever
    /// writing tool is called, and says so in one plain line.
    #[tokio::test]
    async fn every_writing_tool_on_a_read_only_copy_answers_with_one_plain_line_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("copy.db");
        let before = {
            let store = EventStore::new(&db).unwrap();
            store.get_all_events().unwrap().len()
        };
        thor_core::copy_mode::write_marker(&db, &thor_core::copy_mode::Marker::default()).unwrap();
        let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());

        let mut args = base_remember("copy-note");
        args.project = None;
        args.always = false;
        let replies = vec![
            srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await,
            srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "x".to_string(), reason: "no longer true here".to_string() })).await,
            srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "x".to_string(), noise: false, place: None })).await,
        ];
        for reply in replies {
            assert_eq!(reply, READ_ONLY_COPY_LINE);
            assert!(reply.contains("read-only copy") && reply.contains("main computer"), "{reply}");
        }
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "a copy's log is never appended to");
    }

    /// A costly rule bound only to a project name reaches no tool call.
    #[tokio::test]
    async fn a_costly_rule_bound_only_to_a_project_is_refused_through_the_tool() {
        let srv = server_knowing(&["acme"]);
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let mut args = base_remember("project-only-costly");
        args.severity = Some("costly".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "project".to_string(), value: "acme".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("only binding is the project name"), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");
    }

    /// A token in a note is refused for remember and for revise, the reply
    /// never says it back, and nothing is written.
    #[tokio::test]
    async fn a_token_in_a_note_is_refused_through_remember_and_revise_and_never_echoed() {
        let srv = server_knowing(&["acme"]);
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));

        let mut args = base_remember("leaky-remember");
        args.kind = "report".to_string();
        args.project = Some("acme".to_string());
        args.severity = None;
        args.always = false;
        args.tags = vec![];
        args.falsifier = None;
        args.text = format!("deploys log in with {token}");
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
        assert!(!reply.contains(&token), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");

        stored(&srv, "clean-note", "the deploy token lives in the GH_TOKEN variable").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clean-note".to_string(),
                append: Some(format!("it is {token}")),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
        assert!(!reply.contains(&token), "{reply}");
        assert_eq!(body(&srv, "clean-note").await, "the deploy token lives in the GH_TOKEN variable");
    }

    #[tokio::test]
    async fn a_refused_remember_is_loud_and_writes_nothing() {
        // Named after the defect it prevents: a Rule with no falsifier must
        // be refused with the reason visible in the reply, and the store
        // must stay completely empty - never a silent partial write.
        let srv = server();
        let mut args = base_remember("no-falsifier-1");
        args.falsifier = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("falsifier"), "expected the reason to name the missing field: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    /// A heavy Orientation with no check and no reason tag is no
    /// longer refused for lacking an answer to the old teeth question - it is
    /// TRIED like every Rule/Orientation, and with nothing to build a tooth
    /// from it lands as a note. Proven at the MCP surface, the door a session
    /// really writes through.
    #[tokio::test]
    async fn a_heavy_orientation_with_no_check_is_tried_and_stored_as_a_note() {
        let srv = server();
        let mut args = base_remember("heavy-orientation-no-check-1");
        args.kind = "orientation".to_string();
        args.tags = vec![];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: note - "), "{reply}");
        assert!(!reply.contains(model::store::NO_LITERAL_REASON_PREFIX), "no reason tag is asked for: {reply}");
    }
    #[tokio::test]
    async fn a_refused_revise_that_drops_a_field_is_loud_and_writes_nothing() {
        // `tags` is not the fixture field for this test: it
        // carries the same "omit keeps, empty clears" convention as
        // severity/project/expires/key/falsifier/check - see the
        // tags-clearing tests below - so an explicit empty list is a
        // deliberate clear, not a silent drop, and there is no way to reach ground 9
        // through `tags` from this crate at all.
        // `bindings` is the one field with no legitimate clear (an
        // item with zero bindings can never fire, so there is nothing a
        // deliberate empty would even mean), so this test uses it.
        //
        // The fixture is an Orientation, not a Rule: `gate::declare`'s own
        // "a Rule with no binding can never fire" ground would refuse a
        // bindings-empty RULE before ground 9 ever got a turn, proving the
        // wrong ground fired.
        let srv = server();
        let mut args = base_remember("drop-bindings-1");
        args.kind = "orientation".to_string();
        // Ground 9 is what this test is about, so keep ground 11 out of it: a
        // heavy rule that loses its no-literal tag is refused for the teeth
        // question first, and the bindings message never gets a turn.
        args.severity = Some("house_style".to_string());
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored"), "fixture setup must succeed: {stored}");

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "drop-bindings-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            // Naming any one of the three replaces the WHOLE binding list
            // (see `moments`' own doc comment on `ReviseArgs`) - all three
            // empty/false drops the fixture's only binding (Always),
            // exactly the ground-9 shape this test is about.
            moments: Some(vec![]),
            targets: Some(vec![]),
            always: Some(false),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "a refused revise must append nothing beyond the original declare");
    }

    // ------------------------------------------------- notes that read a file

    fn item_with_contains(path: &str, literal: &str) -> Item {
        let mut item = model::item::Item {
            id: "probe".to_string(),
            kind: model::item::Kind::Rule,
            text: "some rule about this file".to_string(),
            bindings: vec![model::item::Binding::Always],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the file stops saying it".to_string()),
            check: None,
        };
        item.check =
            Some(model::item::Check::Contains { path: path.to_string(), literal: literal.to_string() });
        item
    }

    /// The measured defect: a check matched a passing remark in a comment
    /// while the behaviour it claimed to guard lived in another file, so the
    /// rule looked enforced and reached nobody editing the real code.
    #[test]
    fn a_literal_only_in_a_comment_is_flagged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn real() {}\n// mentions handleCreated in passing\n").unwrap();
        let notes = file_aware_warnings(&item_with_contains("a.rs", "handleCreated"), dir.path());
        assert!(notes.iter().any(|n| n.contains("only inside comments")), "{notes:?}");
    }

    /// The blind spot that had to be corrected by hand: reading a leading
    /// hash as a comment marker turns a Markdown heading and a C `#define`
    /// into commentary. That over-reported 28 hollow checks where 6 were
    /// real.
    #[test]
    fn a_markdown_heading_and_a_define_are_content_not_commentary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README.md"), "# How it works\nplain text\n").unwrap();
        std::fs::write(dir.path().join("pins.h"), "#define PANEL_R0 8\n").unwrap();

        let heading = file_aware_warnings(&item_with_contains("README.md", "# How it works"), dir.path());
        assert!(heading.is_empty(), "a heading is content: {heading:?}");
        let define = file_aware_warnings(&item_with_contains("pins.h", "#define PANEL_R0"), dir.path());
        assert!(define.is_empty(), "a preprocessor directive is code: {define:?}");
    }

    #[test]
    fn a_literal_that_is_everywhere_is_flagged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.js"), "setTimeout();\n".repeat(30)).unwrap();
        let notes = file_aware_warnings(&item_with_contains("a.js", "setTimeout"), dir.path());
        assert!(notes.iter().any(|n| n.contains("occurs 30 times")), "{notes:?}");
    }

    #[test]
    fn a_file_that_is_not_there_produces_no_note_rather_than_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        assert!(file_aware_warnings(&item_with_contains("gone.rs", "anything"), dir.path()).is_empty());
    }

    /// A rule with no check whose own falsifier names a real file: the check
    /// nearly writes itself, and nobody thought to ask for one.
    #[test]
    fn a_falsifier_naming_a_real_file_suggests_a_check() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

        let mut item = item_with_contains("x", "y");
        item.check = None;
        item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
        let notes = suggested_check(&item, dir.path());
        assert!(notes.iter().any(|n| n.contains("src/gate.rs")), "{notes:?}");
    }

    #[test]
    fn nothing_is_suggested_when_a_check_is_already_there() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

        let mut item = item_with_contains("src/gate.rs", "fn gate");
        item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
        assert!(suggested_check(&item, dir.path()).is_empty());
    }

    /// It never guesses: a falsifier naming a file that is not there says
    /// nothing at all, because a suggested proof nobody can verify is worse
    /// than no suggestion.
    #[test]
    fn a_falsifier_naming_a_missing_file_suggests_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut item = item_with_contains("x", "y");
        item.check = None;
        item.falsifier = Some("src/never-existed.rs changes".to_string());
        assert!(suggested_check(&item, dir.path()).is_empty());
    }

    // ------------------------------------------------------- small edits

    async fn stored(srv: &ThorMcpServer, id: &str, text: &str) {
        let mut args = base_remember(id);
        args.text = text.to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
    }

    async fn body(srv: &ThorMcpServer, id: &str) -> String {
        let raw = srv.get(Parameters(GetArgs { id: id.to_string(), fired: None })).await;
        serde_json::from_str::<Item>(&raw).unwrap_or_else(|e| panic!("get must return JSON: {raw}: {e:?}")).text
    }

    #[tokio::test]
    async fn append_adds_to_the_end_without_retyping_the_body() {
        let srv = server();
        stored(&srv, "app-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "app-1".to_string(),
                append: Some("and nowhere else".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert_eq!(body(&srv, "app-1").await, "the changelog lives in CHANGELOG.md at the repo root and nowhere else");
    }

    #[tokio::test]
    async fn replace_patches_one_place_and_leaves_the_rest() {
        let srv = server();
        stored(&srv, "rep-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-1".to_string(),
            replace_from: Some("the repo root".to_string()),
            replace_to: Some("docs/".to_string()),
            ..Default::default()
        }))
        .await;
        assert_eq!(body(&srv, "rep-1").await, "the changelog lives in CHANGELOG.md at docs/");
    }

    /// The defect this prevents, and it is the quiet one: a substring that is
    /// not in the body would replace nothing and still report success, so the
    /// caller walks away believing the correction landed.
    #[tokio::test]
    async fn replacing_something_that_is_not_there_is_refused_not_silently_ignored() {
        let srv = server();
        stored(&srv, "rep-2", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-2".to_string(),
                replace_from: Some("never written".to_string()),
                replace_to: Some("x".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("nothing to replace"), "the refusal must say why: {reply}");
        assert_eq!(
            body(&srv, "rep-2").await,
            "the changelog lives in CHANGELOG.md at the repo root",
            "a refused edit must change nothing"
        );
    }

    #[tokio::test]
    async fn two_edit_modes_at_once_are_refused() {
        let srv = server();
        stored(&srv, "rep-3", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-3".to_string(),
                text: Some("a whole new body that says something else entirely".to_string()),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
    }

    #[tokio::test]
    async fn replace_from_without_replace_to_is_refused() {
        let srv = server();
        stored(&srv, "rep-4", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-4".to_string(),
                replace_from: Some("CHANGELOG.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
    }

    /// The property that makes the small edits safe: they are a convenience
    /// for TYPING, never a way past the gate. An append whose result breaks a
    /// rule is refused exactly as if the whole body had been retyped.
    #[tokio::test]
    async fn a_small_edit_still_faces_the_whole_gate() {
        let srv = server();
        stored(&srv, "rep-5", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-5".to_string(),
                append: Some("x".repeat(400)),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "an over-long result must be refused: {reply}");
        assert_eq!(
            body(&srv, "rep-5").await,
            "the changelog lives in CHANGELOG.md at the repo root",
            "and nothing may have been written"
        );
    }

    // ------------------------------------------------------- write-time notes

    /// The invariant that makes appending safe, and the reason a warning is
    /// never prepended: `apply_captured` decides whether a drained write
    /// LANDED by looking at this string's leading "stored "/"revised ". Put a
    /// note in front of that and every warned write reads as not-applied, so
    /// the queue replays writes that already succeeded.
    #[tokio::test]
    async fn a_warning_is_appended_and_never_disturbs_the_success_prefix() {
        let srv = server();
        let mut args = base_remember("warned-item");
        // Six characters: past the length the gate refuses outright, still
        // short enough to be the smell `check_warnings` reports. This is the
        // measured example - a check on "INSERT" that matched seven times,
        // including inside "INSERT OR REPLACE". Named in the text (A4).
        args.text = "never write INSERT into a file".to_string();
        args.tags = vec![];
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["INSERT".to_string()];

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "the success prefix must survive: {reply}");
        assert!(reply.contains("note:"), "the warning must actually reach the caller: {reply}");
        assert!(!reply.contains("REFUSED"), "a warning must never read as a refusal: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "a warned write is still a write: it must have landed");
    }
    /// A clean item stays clean: its one note is THOR's trial receipt (every
    /// Rule/Orientation is tried), and nothing else - no warning,
    /// no trailing whitespace, nothing for a reader to wonder about.
    #[tokio::test]
    async fn a_clean_write_gets_no_note_beyond_its_trial_receipt() {
        let srv = server();
        let mut args = base_remember("clean-item");
        args.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let notes: Vec<&str> = reply.lines().filter(|l| l.contains("note:")).collect();
        assert_eq!(notes.len(), 1, "one note, the trial receipt: {reply}");
        assert!(notes[0].trim_start().starts_with("note: teeth: note - "), "{reply}");
        assert!(!reply.ends_with(' ') && !reply.ends_with('\n'), "{reply:?}");
    }
    /// G8.2 (note half): a rule with nothing in its text or anchors to build
    /// a tooth from is stored as a NOTE - the receipt says why, the stored
    /// item carries `teeth:note` and no check, and its severity is kept (a
    /// note still surfaces at its moment, ranked by it).
    #[tokio::test]
    async fn a_heavy_checkless_write_with_nothing_to_build_from_is_stored_as_a_note() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("heavy-checkless"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(
            reply.contains("teeth: note - nothing in the text or anchors to build a tooth from (no flag, quoted call, backtick span or path)"),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "heavy-checkless".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
        assert!(item.check.is_none());
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a note keeps its severity");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "heavy-checkless"), model::store::CurrentVerdict::Note);
    }
    /// R8.3, the "elsewhere" half (K20): a file check whose project has no
    /// registered working copy, written by a session that is not inside that
    /// project (here: no session at all), is stored as a NOTE with the check
    /// kept pending in its record - never refused, never hung untried.
    #[tokio::test]
    async fn a_file_check_with_no_registered_working_copy_is_stored_as_a_note_with_it_pending() {
        let srv = server_knowing(&["gamma"]);
        let mut args = base_remember("heavy-contains");
        // A contains check answers the teeth question itself: no "nothing can
        // catch this" reason beside it.
        args.tags = vec![];
        args.project = Some("gamma".to_string());
        args.text = "README.md must keep its TODO list".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("README.md".to_string());
        args.check_literal = Some("TODO".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(
            reply.contains(
                "teeth: note - this file check could not be tried here because 'gamma' has no registered working copy on \
                 this machine; THOR tries it again"
            ),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "heavy-contains".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_none(), "a pending check is never on the item");
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
    }
    /// A revise that gives `moments` replaces the moments and keeps the targets, an empty list removes that kind, and the reply says
    /// which bindings went and which stayed.
    #[tokio::test]
    async fn a_revise_that_gives_moments_says_which_bindings_it_removed_and_kept() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rebind-1", "ship-it"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                moments: Some(vec!["commit".to_string()]),
                because: Some("the rule now fires at the commit moment instead of one command".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert!(reply.contains("bindings: kept [target Command ship-it, always], removed [none], added [moment commit]"), "{reply}");
        // An empty list removes every moment: the reply names what went and what stayed.
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                moments: Some(vec![]),
                because: Some("the rule goes back to the command it was bound to before".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("kept [target Command ship-it, always], removed [moment commit]"), "{reply}");
        // A revise that touches no binding says nothing about them.
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised ") && !reply.contains("bindings:"), "{reply}");
    }

    // ----------------------------------------- unreachable command anchors

    fn remembered_on_command(id: &str, anchor: &str) -> RememberArgs {
        let mut args = base_remember(id);
        args.text = "keep the reply short when this runs".to_string();
        args.severity = Some("house_style".to_string());
        args.tags = vec![];
        args.targets = vec![TargetArg { kind: "command".to_string(), value: anchor.to_string() }];
        args
    }

    fn anchor_note(reply: &str) -> Option<&str> {
        reply.lines().find(|l| l.contains("has never fired"))
    }

    /// R2: a global rule written at a command that is already
    /// full in a registered project is stored, never refused, and the reply
    /// names the project, the count and the three exits.
    #[tokio::test]
    async fn a_global_remember_on_a_place_full_in_a_project_says_so_and_still_stores() {
        let srv = server();
        let _alpha = registered_checkout(&srv, "alpha", &[]);
        for i in 0..model::item::MAX_ITEMS {
            let occupant = Item {
                id: format!("alpha-occ-{i}"),
                kind: Kind::Rule,
                text: format!("a distinct occupant number {i} about the fixture host"),
                bindings: vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "ssh fixture-host".to_string() }],
                severity: None,
                project: Some("alpha".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the fixture host is gone".to_string()),
                check: None,
            };
            let body = model::store::canonical_body(&occupant).unwrap();
            srv.store
                .lock()
                .unwrap()
                .append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, &occupant.id, None, &body)
                .unwrap();
        }
        let reply = srv
            .remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("new-global", "ssh fixture-host")))
            .await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        let note = reply.lines().find(|l| l.contains("GLOBAL item")).unwrap_or_else(|| panic!("no note: {reply}"));
        assert!(note.contains("project 'alpha' (4 occupant(s))"), "{note}");
        assert!(note.contains("fold") && note.contains("move") && note.contains("retract"), "{note}");

        // Room for it somewhere else: no note.
        let mut other = remembered_on_command("other-global", "ssh other-host");
        other.text = "the other host is a different machine, keep its reports apart".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
        assert!(reply.starts_with("stored ") && !reply.contains("GLOBAL item"), "{reply}");
    }

    #[tokio::test]
    async fn a_rule_bound_only_to_push_or_deploy_is_stored_with_a_note_about_helper_agents() {
        let srv = server();
        let mut args = base_remember("push-only");
        args.always = false;
        args.moments = vec!["push".to_string()];
        args.text = "check the remote and branch before a push lands".to_string();
        args.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        assert!(reply.contains("usually reached only inside helper agents"), "{reply}");
        assert!(reply.contains("pin it or bind it to the tool the session calls"), "{reply}");

        // Pinned, or also bound to a moment the session runs: no note.
        let mut pinned = base_remember("push-pinned");
        pinned.moments = vec!["push".to_string()];
        pinned.text = "a different matter about pushes, kept always in view".to_string();
        pinned.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
        assert!(reply.starts_with("stored ") && !reply.contains("helper agents"), "{reply}");
    }

    #[tokio::test]
    async fn a_bare_tool_name_anchor_is_stored_with_a_note_naming_the_whole_name() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("bare-1", "remember"))).await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
        assert!(note.contains("bare tool name") && note.contains("mcp__thor__remember"), "{note}");
        assert!(note.contains("Nothing was refused"), "{note}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), 1, "the write landed");
    }

    #[tokio::test]
    async fn a_never_reached_non_program_anchor_is_stored_with_a_note() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prose-1", "geankerd feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
        assert!(note.contains("never reached, not a program here"), "{note}");
        assert!(note.contains("if it is a command") && note.contains("owner's prompt contains it"), "the fix and what the anchor does match are named: {note}");
    }

    #[tokio::test]
    async fn anchors_that_can_be_reached_get_no_note() {
        let srv = server();
        for (i, anchor) in ["mcp__thor__remember", "Agent", "Get-Command"].iter().enumerate() {
            let mut args = remembered_on_command(&format!("fine-{i}"), anchor);
            args.text = format!("a different matter entirely, number {i}, about {anchor} calls");
            let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(reply.starts_with("stored "), "{reply}");
            assert!(anchor_note(&reply).is_none(), "{anchor} can be reached: {reply}");
        }
    }

    #[tokio::test]
    async fn an_anchor_that_fired_before_gets_no_note() {
        let srv = server();
        {
            let mut store = srv.store.lock().unwrap();
            serve::deliver::record_delivery_with_trigger(
                &mut store,
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "hook",
                "2026-09-28T00:00:00Z",
                &["somewhere".to_string()],
                Some("geankerd feit now"),
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("fired-1", "geankerd feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "a real call reached it: {reply}");
    }

    #[tokio::test]
    async fn an_anchor_the_owners_prompt_fired_before_gets_no_note() {
        let srv = server();
        {
            let mut store = srv.store.lock().unwrap();
            serve::deliver::record_delivery_with_trigger(
                &mut store,
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "hook",
                "2026-09-28T00:00:00Z",
                &["somewhere".to_string()],
                Some("(prompt) geankerd feit"),
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prompted-1", "Geankerd Feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "the owner's prompt fired it: {reply}");
    }

    #[tokio::test]
    async fn a_revise_is_told_only_about_the_anchors_it_adds() {
        let srv = server();
        let first = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rev-1", "geankerd feit"))).await;
        assert!(anchor_note(&first).is_some(), "{first}");
        // A revise that leaves the anchors alone: no second note about the same anchor.
        let mut same = bare_revise("rev-1");
        same.text = Some("keep the reply very short when this runs".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(same)).await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "the anchor was already there: {reply}");
        // A revise that adds a new dead one is told about that one.
        let mut added = bare_revise("rev-1");
        added.targets = Some(vec![
            TargetArg { kind: "command".to_string(), value: "geankerd feit".to_string() },
            TargetArg { kind: "command".to_string(), value: "shelve".to_string() },
        ]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(added)).await;
        assert!(reply.starts_with("revised "), "{reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(note.contains("'shelve'") && !note.contains("'geankerd feit'"), "{note}");
    }

    // --------------------------------------------------------- CHANGE 2 tests

    fn bare_revise(id: &str) -> ReviseArgs {
        ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: id.to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        }
    }

    #[tokio::test]
    async fn remember_refuses_a_caller_supplied_teeth_tag_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("forged-1");
        args.tags = vec![model::store::TEETH_PROVEN_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'"), "{reply}");
        assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    #[tokio::test]
    async fn revise_refuses_a_caller_supplied_teeth_tag_and_changes_nothing() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("forged-2"))).await;
        let mut args = bare_revise("forged-2");
        args.tags = Some(vec![model::store::TEETH_INFORMING_TAG.to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'"), "{reply}");
        assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");
    }

    /// An evaluation start record is THOR's own. A remember on an
    /// id beginning with 'evaluation-start-', or carrying its tag, is refused
    /// with the way on, and writes nothing.
    #[tokio::test]
    async fn remember_with_an_evaluation_start_id_is_refused_and_writes_nothing() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("evaluation-start-x"))).await;
        assert!(reply.contains("invalid 'id'"), "{reply}");
        assert!(reply.contains("Give your own item an id that does not begin with 'evaluation-start-'"), "{reply}");

        let mut args = base_remember("a-start-of-my-own");
        args.tags = vec![model::store::EVALUATION_START_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'") && reply.contains("Drop 'evaluation-start' from the tags"), "{reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    /// FIELD TEST 13, D1: a tool server older than the installed checker
    /// refuses to FILE an evaluation report (it would be on file and dead),
    /// before it writes, with the plain fix. Nothing else is touched.
    #[test]
    fn a_report_is_refused_when_the_installed_checker_reads_another_renderer_format() {
        let mut report = remembered_item(&base_remember("eval-demo-2026-10-08")).unwrap();
        report.kind = Kind::Report;
        report.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        let newer = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV + 1);
        let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(newer.clone())).unwrap_err();
        assert!(refused.starts_with("REFUSED: this tool server renders the evaluation machine section in format"), "{refused}");
        assert!(refused.contains("restart Claude") && refused.contains("Nothing was written"), "{refused}");
        let same = format!(
            "serve 2.5.0 (build 0123456789ab, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV
        );
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(same.clone())).is_ok());
        // ANOTHER BUILD, THE SAME FORMATS: a small fix install (another build id, another version
        // even) changes neither number, so a tool server started before it still files, and it counts.
        let other_build = format!(
            "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV
        );
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(other_build.clone())).is_ok());
        // A different FILING format refuses, with the same renderer.
        let other_filing = format!(
            "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV + 1
        );
        let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(other_filing.clone())).unwrap_err();
        assert!(refused.contains("filing format") && refused.contains("would not count"), "{refused}");
        // An older checker that prints no filing number is judged on the renderer alone.
        let no_filing = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV);
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(no_filing.clone())).is_ok());
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || None).is_ok(), "no checker to ask: nothing refused");
        // A report that is not an evaluation filing never even asks.
        report.tags.clear();
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || panic!("asked for a plain report")).is_ok());
    }

    /// R14.4: open points are written and closed by THOR itself. A
    /// remember carrying the tag `open-point` - or an `about:` or `blocker:`
    /// tag - is refused with the way on, and writes nothing; so is a revise
    /// that would put one on an existing item. A legacy open point already in
    /// the store can still be corrected and retracted.
    #[tokio::test]
    async fn remember_with_the_open_point_tag_is_refused() {
        let srv = server();
        for tag in ["open-point", "about:fx-heavy-02", "blocker:no-working-copy"] {
            let mut args = base_remember("open-fx-heavy-02");
            args.tags = vec![tag.to_string()];
            let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(
                reply.starts_with("REFUSED: open points are written and closed by THOR itself; settle the rule instead - the start note says how"),
                "{tag}: {reply}"
            );
            assert!(reply.contains("mcp__thor__revise with only the rule's id"), "the way on is one the agent can run: {reply}");
        }
        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");

        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
        let mut args = bare_revise("plain-item");
        args.tags = Some(vec!["open-point".to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("REFUSED: open points are written and closed by THOR itself"), "{reply}");
        let tags = model::store::show(&srv.store.lock().unwrap(), "plain-item").unwrap().tags;
        assert!(!tags.contains(&"open-point".to_string()), "nothing changed: {tags:?}");

        // A legacy point (what an agent filed before this build), written raw:
        // a revise that keeps the tag it already has is not adding one.
        {
            let mut store = srv.store.lock().unwrap();
            let legacy = Item {
                id: "open-legacy-1".to_string(),
                kind: Kind::Report,
                text: "fx-heavy-02 still needs a real call, later.".to_string(),
                bindings: vec![],
                severity: None,
                project: Some("demo".to_string()),
                tags: vec!["open-point".to_string()],
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            let body = model::store::canonical_body(&legacy).unwrap();
            store.append_event("s", "l", "mcp", thor_core::event_store::EventKind::FactCreated, &legacy.id, None, &body).unwrap();
        }
        let mut args = bare_revise("open-legacy-1");
        args.tags = Some(vec!["open-point".to_string(), "carried:1".to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised 'open-legacy-1'"), "{reply}");
        let reply = srv
            .retract(
                Meta::new(),
                RawArgs::default(),
                Parameters(RetractArgs { id: "open-legacy-1".to_string(), reason: "resolved: the rule has its verdict now".to_string() }),
            )
            .await;
        assert!(reply.starts_with("retracted open-legacy-1"), "a legacy point is still closed by a retraction: {reply}");
    }

    /// R14.6: THOR's own open point closes itself; a retract of it
    /// is refused and writes nothing - and so is a remember or a revise on
    /// its id.
    #[tokio::test]
    async fn retract_of_a_machine_point_is_refused() {
        let srv = server();
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let retract = |id: &str| RetractArgs { id: id.to_string(), reason: "the project is registered now, closing it by hand".to_string() };
        for id in ["open-no-working-copy-fxp", "open-working-tree-differs-fxp-notes-md"] {
            let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(retract(id))).await;
            assert!(
                reply.starts_with("REFUSED: this open point is THOR's own; it closes itself when its subject settles"),
                "{id}: {reply}"
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("open-no-working-copy-fxp"))).await;
        assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("open-no-working-copy-fxp"))).await;
        assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing written");
    }

    /// FIELD TEST 2: a fold retracted a rule whose check still
    /// held and nothing said so - the guard was simply gone. The reply now
    /// warns and names the check that goes with it.
    #[tokio::test]
    async fn retracting_a_rule_whose_check_holds_warns_and_names_the_check() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "guarded-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let mut survivor = args.clone();
        survivor.id = "push-rules".to_string();
        survivor.text = "never force-push, the --force flag is refused".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        // N4: no survivor yet, so the check would be lost: refused, nothing retracted.
        let reason = "folded into 'push-rules': it carries the --force point now".to_string();
        let reply = srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason: reason.clone() }))
            .await;
        assert!(reply.contains("names no live item whose check covers it"), "{reply}");
        assert!(reply.contains("mcp__thor__revise(id:"), "the refusal prints the revise that carries the check over: {reply}");
        // With a live survivor that carries the same check, it goes through.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(survivor)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason })).await;
        assert!(reply.starts_with("retracted guarded-1"), "{reply}");
        assert!(reply.contains("WARNING: its check held"), "{reply}");
        assert!(reply.contains("forbidden '--force'"), "the reply names the lost check: {reply}");
    }

    /// The same for a revise that would put the start tag on an existing item.
    #[tokio::test]
    async fn revise_onto_the_evaluation_start_tag_is_refused() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
        let mut args = bare_revise("plain-item");
        args.tags = Some(vec![model::store::EVALUATION_START_TAG.to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'") && reply.contains("only THOR writes it"), "{reply}");
        // And a revise of a start record itself, whatever it names.
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("evaluation-start-demo-7"))).await;
        assert!(reply.contains("invalid 'id'") && reply.contains("nothing else may change it"), "{reply}");
    }

    /// THE PRIMARY CLAIM: a fact whose check bites through THOR's own trial
    /// is stored WIRED, labelled by the trial, never the writer - and never
    /// proven, because every form was built from its own literal. Proof comes
    /// from the log (a real refusal under the check).
    #[tokio::test]
    async fn remember_with_a_reachable_forbidden_check_is_stored_wired_never_proven() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "proven-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: wired, not proven"), "{reply}");
        assert!(!reply.contains("teeth: proven guard"), "{reply}");
        assert!(reply.contains("git push --force (refused)") && reply.contains("git push (let through)"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "proven-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
        assert!(!item.tags.iter().any(|t| t == model::store::TEETH_PROVEN_TAG), "{:?}", item.tags);
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "proven-1"), model::store::CurrentVerdict::RuleWired);
    }
    /// A check that has bitten a real call on record is PROVEN at a write
    /// that keeps it - but only a refusal made AFTER the check was set counts
    /// (K6): the one predicate, `serve::attest::is_field_refusal`, never lets
    /// a refusal from before a check vouch for it. So a refusal recorded
    /// before the rule existed leaves `remember` wired, and the same refusal
    /// made under the stored check makes the next trial (a text change that
    /// keeps the check) proven.
    #[tokio::test]
    async fn remember_is_proven_when_the_log_already_holds_a_real_refusal_under_the_check() {
        let srv = server();
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "real-1",
                "toolu_real1",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "real-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("teeth: wired, not proven"), "a refusal from before the check vouches for nothing: {reply}");
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "real-1",
                "toolu_real2",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        // Read BEFORE any rewrite: the stored label still says wired, `get` says what the log holds now.
        let shown = srv.get(Parameters(GetArgs { id: "real-1".to_string(), fired: None })).await;
        assert!(shown.contains("teeth:proven-guard") && !shown.contains("teeth:wired-not-proven"), "{shown}");
        let mut args = bare_revise("real-1");
        args.text = Some("never force-push with --force, on any branch".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("teeth: proven guard") && reply.contains("git push --force origin main"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "real-1"), model::store::CurrentVerdict::RuleProven);
    }
    /// R8.5 (K19): an anchor that already carries the literal it forbids is a
    /// WHOLE-COMMAND BAN, tried as one - its own call refused, a mention and
    /// the shorter anchor let through - and stored wired on the rule track,
    /// with the cleaner anchor printed as advice. The retired
    /// `teeth:anchor-collapsed` label is never written.
    #[tokio::test]
    async fn remember_with_a_collapsed_anchor_is_stored_as_a_whole_command_ban() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "collapsed-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push --force".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: wired, not proven - a whole-command ban: refuses 'git push --force x'"), "{reply}");
        assert!(reply.contains("'echo git push --force'") && reply.contains("'git --version'") && reply.contains("'git push'"), "{reply}");
        assert!(
            reply.contains("Advice: bind to 'git push' with the literal '--force' - THOR tried exactly that and it bites"),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "collapsed-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
        assert!(!item.tags.iter().any(|t| t == model::store::TEETH_ANCHOR_COLLAPSED_TAG), "{:?}", item.tags);
        assert!(item.check.is_some(), "a ban is on the rule track with its check");
    }
    /// A `Forbidden` check that reaches nothing (a path anchor only) does not
    /// bite: it is NOT stored, and with nothing in the text to
    /// build a tooth from the rule lands as a note that quotes the dropped
    /// check and why.
    #[tokio::test]
    async fn remember_with_an_unreachable_forbidden_check_drops_it_and_stores_a_note() {
        let srv = server_knowing(&["p"]);
        let mut args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "unreachable-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        args.project = Some("p".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "some/file.rs".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: note - your check (forbidden '--force') was not stored: nothing could be tried"), "{reply}");
        let item: Item = serde_json::from_str(&srv.get(Parameters(GetArgs { id: "unreachable-1".to_string(), fired: None })).await).unwrap();
        assert!(item.check.is_none());
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG));
    }
    /// G8.10 (PR box, MCP half): a revise that changes only the TEXT of a
    /// wired rule changes what a trial tried, so it reruns the trial - the old
    /// label is never carried, the new record is written with the revise.
    #[tokio::test]
    async fn revise_that_changes_only_text_reruns_the_trial_and_never_carries_the_old_label() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "stable-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        })).await;
        assert!(reply.contains("teeth: wired, not proven"), "{reply}");
        let seq_before = model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len();

        let mut args = bare_revise("stable-1");
        args.text = Some("never force-push with --force, not even on a branch".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: wired, not proven"), "the text change was tried again: {reply}");
        assert!(!reply.contains("teeth unchanged"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "stable-1"), model::store::CurrentVerdict::RuleWired);
        assert_eq!(model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len(), seq_before + 1);
    }
    /// THE LABEL IS NOT THE WRITER'S: an explicit `tags: []` clear - the
    /// harness-level way to clear the whole list - clears every tag of the
    /// writer's, and THOR's own label survives, because a tags-only revise
    /// runs no trial and keeps the verdict it had (G8.8).
    #[tokio::test]
    async fn revise_clearing_tags_on_a_checked_item_still_keeps_the_existing_teeth_tag() {
        let srv = server();
        let mut args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "stable-checked-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        args.tags = vec!["gotcha".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored "));
        let before_item: Item =
            serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
        assert_eq!(before_item.tags, vec!["gotcha".to_string(), model::store::TEETH_WIRED_TAG.to_string()], "fixture sanity");

        let mut args = bare_revise("stable-checked-1");
        args.tags = Some(vec![]); // an explicit clear, never a caller-supplied teeth tag
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("tags cleared"), "{reply}");
        assert!(reply.contains("teeth unchanged: the trial at log seq"), "{reply}");

        let after_item: Item =
            serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
        assert_eq!(after_item.tags, vec![model::store::TEETH_WIRED_TAG.to_string()], "only the writer's tags are cleared");
        assert_eq!(
            model::store::current_verdict(&srv.store.lock().unwrap(), "stable-checked-1"),
            model::store::CurrentVerdict::RuleWired
        );
    }
    /// THE ADVICE THE FILING GATE GIVES MUST WORK. A rule stored
    /// before the trial existed has no verdict; the filing refusal tells the
    /// writer that a revise naming only its id runs THOR's trial on it as it
    /// stands. End to end: refused, bare revise (tried: wired), still refused
    /// (wired is carried by an open point or a real refusal), a real refusal
    /// under the check, filed.
    #[tokio::test]
    async fn a_bare_revise_of_an_undecided_heavy_rule_runs_the_trial_and_its_verdict_settles_filing() {
        // The session this server writes for: a filing needs one.
        // Not UUID-shaped, so no transcript is ever looked for.
        const EVALUATOR: &str = "lib-evaluator";
        let srv = server_knowing(&["test-project"])
            .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            let mut previous = model::store::show(&s, "seed-test-project").unwrap();
            previous.id = "eval-previous".to_string();
            previous.text = "the previous evaluation of test-project".to_string();
            previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
            serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_previous").unwrap();
        }
        // Written straight into the log, the way every rule stored before the
        // trial existed got there: no record, no label.
        seed_raw(
            &srv,
            &Item {
                id: "legacy-guard".to_string(),
                kind: Kind::Rule,
                text: "never force-push with --force".to_string(),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
                severity: Some(Severity::Irreversible),
                project: Some("test-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("a force-push lands with no incident".to_string()),
                check: Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
            },
        );
        srv.store
            .lock()
            .unwrap()
            .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "legacy-guard", None, "{}")
            .unwrap();
        let report = |id: &str| RememberArgs {
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            text: format!("evaluation {id} of test-project\nTHOR-CHANGE: none"),
            ..blank_report(id)
        };

        // A real refusal on record settles nothing: only a verdict.
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "legacy-guard",
                "toolu_legacy1",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        // The evaluation starts, and hands the undecided rule to the agent.
        serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
        // A call Claude Code makes: its `_meta` names the tool call.
        let called = |id: &str| {
            let mut meta = Meta::new();
            meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
            meta
        };
        let refused = srv.remember(called("toolu_file1"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(refused.contains("REFUSED") && refused.contains("legacy-guard"), "{refused}");
        assert!(refused.contains("retest --id 'legacy-guard'"), "the way on is named: {refused}");
        assert!(refused.contains("mcp__thor__revise with only the rule's id"), "{refused}");

        let reply = srv.revise(called("toolu_revise1"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: proven"), "a bare revise of an undecided rule runs the trial, and the refusal proves it: {reply}");
        assert_eq!(
            model::store::current_verdict(&srv.store.lock().unwrap(), "legacy-guard"),
            model::store::CurrentVerdict::RuleProven
        );
        // A second bare revise runs nothing: the record still matches.
        let again = srv.revise(called("toolu_revise2"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
        assert!(again.contains("teeth unchanged: the trial at log seq"), "{again}");
        // Those revises are this turn's own: checked when the turn ends.
        let waiting = srv.remember(called("toolu_file2"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(waiting.contains(model::store::TURN_NOT_ENDED), "{waiting}");
        // The turn ends: the Stop records both calls as attested.
        assert_eq!(serve::attest::fixture::attest_every_write(&mut srv.store.lock().unwrap(), EVALUATOR), 2);
        let filed = srv.remember(called("toolu_file3"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(filed.starts_with("stored "), "the trial's verdict settles it, so filing goes through: {filed}");
        assert!(filed.contains("teeth: 1 rule(s) on the frozen batch and A4 list, all settled."), "{filed}");
        // A side door files nothing, whatever is settled.
        let side = srv.remember(Meta::new(), RawArgs::default(), Parameters(report("eval-newer"))).await;
        assert!(side.contains("not coming through a THOR tool call") && side.contains("no toolUseId in the call's _meta"), "{side}");
    }
    /// a second evaluation of a project filed under the
    /// id of the first one's report. `remember` said "stored" but overwrote
    /// the earlier report and the evaluation stayed open. Now the filing is
    /// refused with nothing written and the free id named; under that id it
    /// files, closes the evaluation, and the earlier report is untouched.
    #[tokio::test]
    async fn a_filing_under_an_earlier_evaluations_report_id_is_refused_with_the_free_id() {
        const EVALUATOR: &str = "lib-second-evaluator";
        let srv = server_knowing(&["test-project"])
            .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
        let transcripts = tempfile::tempdir().unwrap();
        let earlier_text;
        {
            let mut s = srv.store.lock().unwrap();
            let mut previous = model::store::show(&s, "seed-test-project").unwrap();
            previous.id = "eval-earlier-today".to_string();
            previous.text = "the first evaluation of test-project today".to_string();
            previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
            serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_earlier").unwrap();
            earlier_text = model::store::show(&s, "eval-earlier-today").unwrap().text;
        }
        serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
        let called = |id: &str| {
            let mut meta = Meta::new();
            meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
            meta
        };
        let report = |id: &str| RememberArgs {
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            text: format!("the second evaluation, filed as {id}"),
            ..blank_report(id)
        };
        let events_before = srv.store.lock().unwrap().get_next_seq().unwrap();

        let refused = srv.remember(called("toolu_taken"), RawArgs::default(), Parameters(report("eval-earlier-today"))).await;
        let free = {
            let s = srv.store.lock().unwrap();
            let start = model::store::open_evaluation_start(&s, EVALUATOR, "test-project").expect("still open");
            model::store::free_evaluation_report_id(&s, "test-project", &serve::eval_session::started_on(&start.frozen))
        };
        assert!(refused.starts_with("REFUSED") && refused.contains("'eval-earlier-today' already holds an evaluation report"), "{refused}");
        assert!(refused.contains(&format!("'{free}'")) && refused.contains("nothing was written"), "the free id is named: {refused}");
        {
            let s = srv.store.lock().unwrap();
            assert_eq!(s.get_next_seq().unwrap(), events_before, "nothing was written");
            assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is untouched");
        }

        let filed = srv.remember(called("toolu_free"), RawArgs::default(), Parameters(report(&free))).await;
        assert!(filed.starts_with("stored "), "{filed}");
        let s = srv.store.lock().unwrap();
        assert_eq!(model::store::open_evaluation_start(&s, EVALUATOR, "test-project"), None, "filing under the free id closes it");
        assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is still untouched");
    }
    /// Severity is part of what a trial tries (its fingerprint), so a revise
    /// that changes ONLY the severity runs the trial again - lowering it is no
    /// way around one, and raising it is tried like any change.
    #[tokio::test]
    async fn a_revise_that_only_changes_severity_runs_the_trial_again() {
        let srv = server();
        let mut args = base_remember("raised-1");
        args.severity = Some("house_style".to_string());
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored ") && stored.contains("teeth: note - "), "{stored}");
        let first = model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len();

        let mut raise = bare_revise("raised-1");
        raise.severity = Some("irreversible".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(raise)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: note - "), "a severity change runs the trial: {reply}");
        assert!(!reply.contains("teeth unchanged"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "raised-1"), model::store::CurrentVerdict::Note);
        assert_eq!(model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len(), first + 1);
    }
    // ------------------------------------------------- remember/get round trip

    #[tokio::test]
    async fn remember_then_get_round_trips() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("round-trip-1"))).await;
        assert!(reply.contains("stored 'round-trip-1'"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "round-trip-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap_or_else(|e| panic!("get must return valid JSON: {get_reply}: {e:?}"));
        assert_eq!(item.id, "round-trip-1");
        assert_eq!(item.kind, ItemKind::Rule);
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible));
    }

    /// FIELD DEFECT 4: the evaluation said "`get` shows where it
    /// fired", and `get` showed no place at all. With `fired: true` it shows
    /// the item's newest firings in THIS session - when, and the command or
    /// file it fired on - and never another session's; without it, the item
    /// alone, exactly as before.
    #[tokio::test]
    async fn get_with_fired_shows_where_the_item_fired_in_this_session() {
        let srv = server().with_session(serve::teeth::SessionCtx { session_id: Some(FIXTURE_SESSION.to_string()), ..Default::default() });
        {
            let mut s = srv.store.lock().unwrap();
            let item = Item {
                id: "fired-1".to_string(),
                kind: ItemKind::Rule,
                text: "Run the demo linter before `demo-release`.".to_string(),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "demo-release".to_string() }],
                severity: None,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the demo linter turns out to be optional".to_string()),
                check: None,
            };
            model::store::declare(&mut s, "s", "l", "t", &item).unwrap();
            let ids = ["fired-1".to_string()];
            serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:00:00Z", &ids, Some("demo-release --dry-run"));
            serve::deliver::record_delivery_with_trigger(&mut s, "other-session", "other-session", "hook", "2026-10-01T15:01:00Z", &ids, Some("demo-release elsewhere"));
            serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:02:00Z", &ids, None);
        }
        let plain = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: None })).await;
        assert!(serde_json::from_str::<Item>(&plain).is_ok() && !plain.contains("WHERE IT FIRED"), "{plain}");
        let reply = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: Some(true) })).await;
        assert!(reply.contains(&format!("WHERE IT FIRED in this session ({FIXTURE_SESSION}): 2 time(s)")), "{reply}");
        let newest = reply.find("2026-10-01T15:02:00Z").expect("the newest firing");
        let older = reply.find("2026-10-01T15:00:00Z: 'demo-release --dry-run'").expect("the older one, with its command");
        assert!(newest < older, "newest first: {reply}");
        assert!(reply.contains(model::store::FIRED_WITHOUT_TRIGGER), "{reply}");
        assert!(!reply.contains("elsewhere"), "another session's firing is not this one's: {reply}");
    }

    #[tokio::test]
    async fn get_on_an_unknown_id_is_a_plain_error_not_a_blank_success() {
        let srv = server();
        let reply = srv.get(Parameters(GetArgs { id: "does-not-exist".to_string(), fired: None })).await;
        assert!(!reply.trim().is_empty(), "a missing id must produce an honest message, not a blank reply");
        assert!(reply.contains("does-not-exist"), "{reply}");
    }

    // ---------------------------------------------------------------- revise

    #[tokio::test]
    async fn revise_updates_text_and_keeps_untouched_fields() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("revise-1"))).await;

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "revise-1".to_string(),
            text: Some("never force-push to main, ever".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "revise-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "never force-push to main, ever");
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
        assert_eq!(item.bindings, vec![Binding::Always], "untouched bindings must be kept");
    }

    // ------------------------------------------------------------- check
    //
    // Why: `check_kind`/`check_path`/`check_literal` need a write surface of their own:
    // without one, every real construction site would hardcode `check: None`, and the
    // read side, gate validation and the serve-side write guard would exist for a
    // field nobody could ever set.
    // Each test below is named after the exact failure mode it pins shut.

    #[tokio::test]
    async fn remember_accepts_a_path_exists_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("CHANGELOG.md", "# Changelog\n")]);
        let mut args = base_remember("check-pathexists-1");
        args.text = "the changelog lives in CHANGELOG.md at the repo root".to_string();
        args.check_kind = Some("path_exists".to_string());
        args.check_path = Some("CHANGELOG.md".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "CHANGELOG.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-pathexists-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::PathExists { path: "CHANGELOG.md".to_string() }));
    }

    #[tokio::test]
    async fn remember_accepts_a_contains_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("LICENSE.md", "GPLv3 or later\n")]);
        let mut args = base_remember("check-contains-1");
        // A contains check answers the teeth question itself: no "nothing can
        // catch this" reason beside it.
        args.tags = vec![];
        args.text = "the license file must always mention GPLv3 somewhere in it".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("LICENSE.md".to_string());
        args.check_literal = Some("GPLv3".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "LICENSE.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-contains-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::Contains { path: "LICENSE.md".to_string(), literal: "GPLv3".to_string() }));
    }

    #[tokio::test]
    async fn remember_accepts_an_absent_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("config/app.toml", "name = \"app\"\n")]);
        let mut args = base_remember("check-absent-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "the main config file must never contain a hardcoded api_key= line".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("config/app.toml".to_string());
        args.check_literal = Some("api_key=".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "config/app.toml".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::Absent { path: "config/app.toml".to_string(), literal: "api_key=".to_string() })
        );
    }

    #[tokio::test]
    async fn remember_refuses_check_kind_without_check_path_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-1");
        args.text = "a rule that names a check kind but no path at all".to_string();
        args.check_kind = Some("path_exists".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_path"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_contains_without_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-2");
        args.text = "a rule that names contains but gives no literal to find".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_absent_without_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-3");
        args.text = "a rule that names absent but gives no literal to forbid".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_path_exists_with_a_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-4");
        args.text = "a rule that names path_exists but also gives a literal".to_string();
        args.check_kind = Some("path_exists".to_string());
        args.check_path = Some("README.md".to_string());
        args.check_literal = Some("GPLv3".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the conflicting field: {reply}");
        assert!(reply.contains("path_exists"), "{reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_check_path_with_no_check_kind_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-5");
        args.text = "a rule that names a check path but no check kind at all".to_string();
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_kind"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_an_unknown_check_kind_name_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-6");
        args.text = "a rule that misspells its own check kind".to_string();
        args.check_kind = Some("bogus".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("bogus"), "expected the reason to name the bad value: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_three_check_fields_keeps_an_existing_check() {
        let srv = server();
        let mut args = base_remember("check-keep-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "omitting all three check fields must keep the existing check untouched"
        );
    }

    #[tokio::test]
    async fn revise_changing_only_text_does_not_lose_an_existing_check() {
        let srv = server();
        let mut args = base_remember("check-keep-2");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-2".to_string(),
            text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a text-only revise must not lose the existing check"
        );
    }

    #[tokio::test]
    async fn revise_with_an_empty_check_kind_on_an_item_with_no_check_stays_cleared() {
        // The one case clearing can succeed against the write gate's own
        // field-preservation rule (ground 9, model::gate::revise): when
        // there was never a check to preserve in the first place,
        // existing.check.is_some is false, so ground 9 never fires. See
        // this file's own note (in build_check's caller, `revise`) and the
        // task report for the populated-check case, which ground 9 refuses
        // unconditionally today - the same way it already refuses clearing
        // ANY other populated optional field (severity/project/tags/
        // expires/key/falsifier all show the identical shape in gate.rs).
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("check-clear-noop-1"))).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-noop-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-noop-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None);
    }

    #[tokio::test]
    async fn revise_clearing_check_kind_while_also_giving_check_path_is_refused_and_changes_nothing() {
        let srv = server();
        let mut args = base_remember("check-clear-refuse-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-refuse-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()),
            check_path: Some("OTHER.md".to_string()),
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("invalid check"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-refuse-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused clear attempt must change nothing"
        );
    }

    /// THE PROPERTY THIS PINS, UPDATED: this test
    /// does not pin the OPPOSITE - `model::gate::revise`'s ground 9
    /// preservation) refusing a deliberate clear of a populated `check`
    /// unconditionally, with no exception for "the caller meant to clear
    /// it". That was real, and empirically the same for severity/project/
    /// expires/key/falsifier too (see the six tests below this one) - but it
    /// contradicted the documented "empty string clears it" convention this
    /// crate's own INSTRUCTIONS and every one of these fields' `ReviseArgs`
    /// doc comments promise. The fix is `model::gate::ClearedFields`: ground
    /// 9 itself is untouched (still unconditional, still proven by
    /// `gate.rs`'s own `a_revise_that_drops_the_check_is_refused` test,
    /// unchanged) - this crate's `revise` handler now tells it, per field,
    /// which drops were asked for, so a deliberate clear succeeds while an
    /// unnamed one is still refused exactly as before (see `clearing_one_
    /// field_does_not_excuse_an_unnamed_field_from_also_vanishing` in
    /// `gate.rs` for that other half, proven at the gate layer).
    #[tokio::test]
    async fn revise_clearing_a_populated_check_succeeds() {
        let srv = server();
        let mut args = base_remember("check-clear-populated-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-populated-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()), // deliberate clear
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
    }

    // ------------------------------------------------- weakening a checked rule
    //
    // Why: through THIS real
    // tool surface, not `model::gate::revise_weakening` in isolation - the
    // gate-level tests in `model/src/gate.rs` already prove the classifier
    // itself; these prove the MCP layer actually wires `because` through to
    // it, and that a successful weakening reply names what happened rather
    // than reading exactly like any other "revised" reply.

    #[tokio::test]
    async fn revise_refuses_weakening_a_checked_rule_with_no_because() {
        let srv = server();
        let mut args = base_remember("weaken-no-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "weaken-no-because-1".to_string(),
                check_kind: Some("".to_string()), // clearing a real check with no `because`
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(
            reply.contains("this clears the check of a rule that can refuse a write"),
            "the refusal must name the weakening GROUND 28 saw: {reply}"
        );
        assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "weaken-no-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_some(), "a refused weakening must change nothing");
    }

    #[tokio::test]
    async fn revise_accepts_weakening_a_checked_rule_with_a_because_and_the_reply_names_it() {
        let srv = server();
        let mut args = base_remember("weaken-with-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "weaken-with-because-1".to_string(),
                check_kind: Some("".to_string()),
                because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("weakened: check cleared"), "the reply must name the weakening: {reply}");
        assert!(
            reply.contains("because: the roadmap file check is redundant now that CI verifies it"),
            "the reply must echo the reason back: {reply}"
        );
    }

    #[tokio::test]
    async fn history_shows_the_because_line_through_the_real_tool() {
        let srv = server();
        let mut args = base_remember("weaken-history-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "weaken-history-1".to_string(),
            check_kind: Some("".to_string()),
            because: Some("superseded by CI".to_string()),
            ..Default::default()
        }))
        .await;

        let log = srv.history(Parameters(HistoryArgs { id: "weaken-history-1".to_string(), ..Default::default() })).await;
        assert!(
            log.contains("(because: superseded by CI)"),
            "history must show why the check was cleared, right on the revision's own line: {log}"
        );
    }

    /// A lookup of a whole id shows that item whole and the items that only mention it short.
    #[test]
    fn a_lookup_of_a_whole_id_shows_that_item_whole_and_the_rest_short() {
        let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
        let hits = [hit("the-rule", 290), hit("long-report-1", 9_000), hit("long-report-2", 9_000), hit("short-note", 120)];
        let (plain, _) = lookup_lines_for(&hits, 18_500, false);
        assert!(plain.chars().count() > 15_000, "without an exact id the long reports fill the answer");
        let (lines, cut) = lookup_lines_for(&hits, 18_500, true);
        assert!(lines.starts_with(&format!("the-rule (Report): {}\n(the query is this item's own id", "x".repeat(290))), "{}", &lines[..120]);
        assert!(lines.chars().count() < 1_700, "{} characters", lines.chars().count());
        assert_eq!(cut, 2, "the two long reports are cut, the short note is whole");
        assert!(lines.contains("use get with id long-report-1") && lines.contains(&format!("short-note (Report): {}\n", "x".repeat(120))));
        // A huge item under its own id is still held to the limit.
        let (huge, _) = lookup_lines_for(&[hit("big", 60_000), hit("other", 5_000)], 18_500, true);
        assert!(huge.chars().count() <= 18_700, "{}", huge.chars().count());
    }

    /// One stretch of a long life: `since_seq` and `last` cut it, an empty stretch says what
    /// exists, and an answer over the limit keeps the newest lines and says what it left out.
    #[test]
    fn history_answers_one_stretch_and_never_more_than_its_limit() {
        let log: Vec<model::store::Revision> = (1..=600).map(|n| revision(n * 10, "item_revised", None)).collect();
        let args = |since_seq, last| HistoryArgs { id: "x".to_string(), all: true, since_seq, last };
        let stretch = history_answer(&log, &args(Some(5_950), None));
        assert_eq!(stretch.lines().count(), 6, "seq 5950 to 6000: {stretch}");
        assert!(stretch.starts_with("seq 5950 "), "{stretch}");
        let newest = history_answer(&log, &args(None, Some(3)));
        assert_eq!(newest.lines().count(), 3);
        assert!(newest.contains("seq 6000 ") && !newest.contains("seq 5970 "), "{newest}");
        assert!(history_answer(&log, &args(Some(9_999), None)).contains("no event of 'x' in that stretch (600 event(s) in all, seq 10 to 6000)"));
        let whole = history_answer(&log, &args(None, None));
        assert!(whole.chars().count() <= HISTORY_MAX_CHARS + 400, "{} characters", whole.chars().count());
        assert!(whole.starts_with('(') && whole.contains("older line(s) left out") && whole.contains("since_seq"), "{}", &whole[..200]);
        assert!(whole.trim_end().ends_with(history_line(&log[599]).trim_end()), "the newest line is kept");
    }

    fn revision(seq: i64, kind: &str, served_at: Option<&str>) -> model::store::Revision {
        model::store::Revision {
            seq,
            kind: kind.to_string(),
            rev_hash: "abcdef0123456789".to_string(),
            actor: "hook".to_string(),
            item: None,
            because: None,
            a4_old_stock: None,
            refused_call: None,
            served_at: served_at.map(String::from),
        }
    }

    #[test]
    fn history_summarises_a_run_of_item_served_and_keeps_every_other_event() {
        let log = vec![
            revision(1, "declare", None),
            revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
            revision(3, "item_served", Some("2026-10-03T10:00:00Z")),
            revision(4, "item_served", Some("2026-10-02T10:00:00Z")),
            revision(5, "gate_refused", None),
            revision(6, "item_served", Some("2026-10-05T10:00:00Z")),
            revision(7, "revise", None),
        ];
        let out = render_history(&log, false);
        assert!(out.contains("seq 2-4 item_served x3, 2026-10-01T10:00:00Z to 2026-10-03T10:00:00Z"), "{out}");
        assert!(out.contains("seq 6-6 item_served x1, at 2026-10-05T10:00:00Z"), "{out}");
        for kept in ["seq 1 declare", "seq 5 gate_refused", "seq 7 revise"] {
            assert!(out.contains(kept), "{kept} must stay in full: {out}");
        }
        assert!(!out.contains("seq 3 item_served"), "the run is one line: {out}");
        assert_eq!(out.lines().count(), 5, "{out}");
    }

    #[test]
    fn history_with_all_returns_every_item_served_line() {
        let log = vec![
            revision(1, "declare", None),
            revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
            revision(3, "item_served", Some("2026-10-02T10:00:00Z")),
        ];
        let out = render_history(&log, true);
        assert_eq!(out.lines().count(), 3, "{out}");
        assert!(out.contains("seq 2 item_served") && out.contains("seq 3 item_served"), "{out}");
        assert!(!out.contains("summarised"), "{out}");
    }

    #[tokio::test]
    async fn history_through_the_real_tool_folds_served_events_unless_all_is_asked() {
        let srv = server();
        let args = base_remember("served-history-1");
        let args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        {
            let mut store = srv.store.lock().unwrap();
            for day in 1..=5 {
                let body = format!(r#"{{"served_at":"2026-10-0{day}T08:00:00Z"}}"#);
                store
                    .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "served-history-1", None, &body)
                    .unwrap();
            }
        }
        let short = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), ..Default::default() })).await;
        assert!(short.contains("item_served x5, 2026-10-01T08:00:00Z to 2026-10-05T08:00:00Z"), "{short}");
        assert!(short.contains("seq 1 fact_created"), "{short}");
        let full = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), all: true, ..Default::default() })).await;
        assert_eq!(full.matches(" item_served by ").count(), 5, "{full}");
    }

    // --------------------------------------------------------- absent_all
    //
    // The SET form of Absent (check_kind "absent_all", paired with
    // check_literals instead of check_literal): one rule that forbids
    // SEVERAL literals together as ONE item, rather than one near-duplicate
    // item per literal - see `Check::AbsentAll`'s own doc comment and this
    // task's own report (the owner's typography rule forbidding six
    // punctuation characters is the concrete case this exists for). Each
    // test below is named after the exact defect it prevents, mirroring the
    // single-literal check section above.

    #[tokio::test]
    async fn remember_accepts_an_absent_all_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-absent-all-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-all-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "the stored item must carry the full literal set, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn remember_refuses_absent_all_with_no_check_literals_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-7");
        args.text = "a rule that names absent_all but gives no literals to forbid".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_giving_both_check_literal_and_check_literals_and_writes_nothing() {
        // One of the two refusal grounds this task adds at the argument-shape
        // layer (model::gate::build_check): a single literal and a set are
        // mutually exclusive ways to describe a check, never given together.
        let srv = server();
        let mut args = base_remember("check-refuse-8");
        args.text = "a rule that confuses the single and set literal forms".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literal = Some("TODO".to_string());
        args.check_literals = vec!["FIXME".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name both conflicting fields: {reply}");
        assert!(reply.contains("check_literals"), "expected the reason to name both conflicting fields: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_check_literals_on_contains_and_writes_nothing() {
        // The other refusal ground this task adds: a SET given to a
        // check_kind that only ever takes a single literal.
        let srv = server();
        let mut args = base_remember("check-refuse-9");
        args.text = "a rule that gives contains a whole set instead of one literal".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("LICENSE".to_string());
        args.check_literals = vec!["GPLv3".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name check_literal: {reply}");
        assert!(reply.contains("contains"), "expected the reason to name the offending kind: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_four_check_fields_keeps_an_existing_absent_all_set_untouched() {
        // Why: `check_literals` is a `Vec`, not an
        // `Option` - if the "omit everything keeps the existing check"
        // condition in this crate's own `revise` forgot to also require
        // `args.check_literals.is_empty()`, an unrelated revise (changing
        // only, say, severity) would fall into the "replace the check
        // wholesale" branch instead, calling `build_check` with `check_kind:
        // None` and refusing the whole revise outright.
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-keep-absent-all-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-absent-all-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-absent-all-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "omitting all four check fields must keep the existing set untouched, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn revise_replaces_a_single_literal_check_with_an_absent_all_set() {
        // The "replace wholesale" branch, proven for the set form: swapping
        // a Check::Absent for a Check::AbsentAll is an ordinary correction,
        // not a drop (mirrors `a_revise_that_changes_the_check_form_is_
        // accepted` in gate.rs, one layer down).
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-upgrade-to-set-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literal = Some("\u{2014}".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("widening the typography check from one dash to the whole forbidden set".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-upgrade-to-set-1".to_string(),
            text: Some("docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("absent_all".to_string()),
            check_path: Some("docs/STYLE.md".to_string()),
            check_literal: None,
            check_literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-upgrade-to-set-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            })
        );
    }

    // -------------------------------------------------------------- forbidden
    //
    // The path-less SET form (check_kind "forbidden", paired with
    // check_literals and NO check_path): a standing prohibition with
    // nothing to anchor to, unlike absent_all's own file-anchored set - see
    // `Check::Forbidden`'s own doc comment and this task's own report (the
    // owner's typography rule, applying everywhere rather than to one
    // directory as a currency-proof formality, is the concrete case this
    // exists for). Each test below is named after the exact defect it
    // prevents, mirroring the absent_all section above.

    #[tokio::test]
    async fn remember_accepts_a_forbidden_check_and_it_round_trips() {
        let srv = server();
        let mut args = base_remember("check-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::Forbidden {
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "the stored item must carry the full literal set, and no check_path at all"
        );
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_with_no_check_literals_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-10");
        args.text = "a rule that names forbidden but gives no literals to forbid".to_string();
        args.check_kind = Some("forbidden".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_given_a_check_path_and_writes_nothing() {
        // THE GROUND UNIQUE TO THIS KIND: forbidden carries no path at all -
        // a check_path given alongside check_kind "forbidden" must be
        // refused by name, never silently accepted and dropped, and never
        // silently accepted and misread as an anchor it will never be.
        let srv = server();
        let mut args = base_remember("check-refuse-11");
        args.text = "a rule that gives forbidden a check_path it has no use for".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["TODO".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_path"), "expected the reason to name the offending field: {reply}");
        assert!(reply.contains("forbidden"), "expected the reason to name the offending kind: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_given_a_single_check_literal_instead_of_a_list_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-12");
        args.text = "a rule that gives forbidden one literal instead of a set".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literal = Some("TODO".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the field to use instead: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_four_check_fields_keeps_an_existing_forbidden_set_untouched() {
        // The Forbidden counterpart to `revise_that_omits_all_four_check_
        // fields_keeps_an_existing_absent_all_set_untouched` above: proves
        // the same "check_literals is a Vec, not an Option" omit convention
        // holds for the path-less form too.
        let srv = server();
        let mut args = base_remember("check-keep-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-forbidden-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(Check::Forbidden {
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "omitting all four check fields must keep the existing set untouched, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn revise_replaces_an_absent_all_check_with_a_forbidden_one() {
        // The "replace wholesale" branch, proven across the one boundary
        // that is new here: FROM a check that carries a path TO one that
        // carries none at all - mirrors `revise_replaces_a_single_literal_
        // check_with_an_absent_all_set` above, and the same swap
        // `gate.rs`'s own `a_revise_that_swaps_a_path_carrying_check_for_a_
        // path_less_forbidden_one_is_accepted` proves one layer down; this
        // is the same property proven through the real MCP tool surface.
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-downgrade-to-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("fixture: the rule no longer depends on one file, so it drops the path-carrying form".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-downgrade-to-forbidden-1".to_string(),
            text: Some("never write an em dash (U+2014), anywhere".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["\u{2014}".to_string()],
            check_exempt: vec![],
            moments: None,
            targets: Some(vec![]),
            always: Some(true),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-downgrade-to-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::Forbidden { literals: vec!["\u{2014}".to_string()] }));
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_forbidden_check_succeeds() {
        // The Forbidden counterpart to `revise_clearing_a_populated_check_
        // succeeds` (which uses PathExists): ground 9's field-preservation
        // check must not confuse a DELIBERATE clear with a silent drop for
        // the path-less form either.
        let srv = server();
        let mut args = base_remember("check-clear-populated-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("the em dash rule is now enforced by the shared style linter instead".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-populated-forbidden-1".to_string(),
            text: None,
            severity: None,
            project: None,
            // Clearing the check of a heavy rule takes the reason that
            // nothing can catch its mistake, in the same call.
            tags: Some(base_remember("unused").tags),
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()), // deliberate clear
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
    }

    // ---------------------------------------- clearing the other five fields
    //
    // JOB 1 then JOB 2. Before JOB 2's fix, each of
    // these five tests proved (empirically, through this same real
    // `ThorMcpServer::revise` path, not `gate::revise` in isolation) that a
    // deliberate clear was refused exactly like `check`'s above - the crate's
    // own INSTRUCTIONS constant, and every one of these fields' own
    // `ReviseArgs` doc comments, promise "omit keeps, empty string clears",
    // but ground 9 in `model/src/gate.rs` compared `existing`/`updated`
    // unconditionally, with no channel for "the caller asked for this" to
    // reach it. `model::gate::ClearedFields` is the fix (see `check`'s test
    // above for the full explanation) - each test below now proves the
    // documented convention actually holds, per field.

    #[tokio::test]
    async fn revise_clearing_a_populated_severity_succeeds() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-severity-1");
        // A second field, left alone by this revise, to prove clearing one
        // field never disturbs a sibling that was never named.
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            // clearing a heavy rule's severity is a weakening
            // even with no check, so it owes one sentence of why.
            because: Some("the fixture is only about the clear convention".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-severity-1".to_string(),
            text: None,
            severity: Some("".to_string()), // deliberate clear, per the documented convention
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, None, "a deliberate clear must actually clear the field");
        assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_project_succeeds() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-1");
        // A REAL project name on purpose, never "global"/"null"/"-" - those
        // spellings already normalise to None on both sides of the
        // comparison before ground 9 ever runs (see `model/tests/the_
        // global_tier_is_never_a_project.rs`'s `repairing_an_already_
        // stored_global_is_not_a_dropped_field`), which would prove that
        // pre-existing repair path, not the ClearedFields one this test
        // means to prove.
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-project-1".to_string(),
            text: None,
            severity: None,
            project: Some("".to_string()), // deliberate clear
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "a deliberate clear must actually clear the field");
    }

    /// Why: the documented way to clear a field being
    /// unreachable by the very agent the documentation is written for.
    /// Measured six times an empty string does not survive
    /// the MCP call layer - the value disappears and the request never
    /// arrives as valid JSON. A promise nobody can use is worse than no
    /// promise, so a whitespace-only value clears too. No legitimate case is
    /// lost: none of the clearable fields has any use for a value made of
    /// spaces.
    #[tokio::test]
    async fn a_whitespace_only_value_clears_a_field_just_like_an_empty_string() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-ws");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-project-ws".to_string(),
            text: None,
            severity: None,
            project: Some("   ".to_string()), // the reachable spelling of a clear
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "a whitespace-only value must clear, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-ws".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "the field must actually be cleared, not set to whitespace");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_expires_succeeds() {
        let srv = server_knowing(&["test-project"]);
        // Only a Report may carry expires (gate::declare ground 2) -
        // blank_report already sets expires: Some ("").
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-1"))).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-expires-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: Some("".to_string()), // deliberate clear
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, None, "a deliberate clear must actually clear the field");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_key_succeeds() {
        let srv = server();
        // A Rule on purpose, not a Lookup: a Lookup REQUIRES a key
        // (gate::declare ground 6), so clearing it there would still be
        // refused by declare(updated) regardless of ground 9, confounding
        // what this test means to isolate. Nothing refuses a non-Lookup
        // carrying a key - it is simply meaningless there, per
        // RememberArgs' own doc comment.
        let mut args = base_remember("clear-key-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-key-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: Some("".to_string()), // deliberate clear
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, None, "a deliberate clear must actually clear the field");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_falsifier_succeeds() {
        let srv = server_knowing(&["test-project"]);
        // A Report on purpose, not a Rule/Orientation: those two REQUIRE a
        // falsifier (gate::declare ground 10), so clearing it there would
        // still be refused by declare(updated) regardless of ground 9,
        // confounding what this test means to isolate - a Report may carry
        // one, but is never required to.
        let mut args = blank_report("clear-falsifier-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-falsifier-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: Some("".to_string()), // deliberate clear
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.falsifier, None, "a deliberate clear must actually clear the field");
    }

    /// THE PROPERTY THE SIX TESTS ABOVE DO NOT COVER: none of them can, by
    /// construction, exercise an ACCIDENTAL drop - the raw MCP arguments
    /// already distinguish "omitted" from "explicit empty string" before an
    /// `Item` is ever built, so nothing reaches `revise` able to drop a
    /// field without also setting its `ClearedFields` flag. That other half
    /// (a field named cleared never excuses a DIFFERENT, unnamed field from
    /// also vanishing) is proved directly against `model::gate::revise` and
    /// `ClearedFields::baseline` in `gate.rs`'s own `cleared_fields` tests -
    /// see `clearing_one_field_does_not_excuse_an_unnamed_field_from_also_
    /// vanishing` there. This test instead pins the ordinary, most likely
    /// accidental-drop shape AT THIS CRATE'S OWN BOUNDARY: a bindings-drop
    /// (the one field left with no "empty clears it" convention at all - an
    /// empty binding list is always refused, on purpose, same as `tags` used
    /// to be before it got one - see the tags-clearing tests below) must
    /// still be refused exactly as before, proving a deliberate clear of one
    /// field never widens the door for a different, unnamed field.
    ///
    /// The fixture is an Orientation, not a Rule, for the same reason the
    /// sibling test above uses one: a Rule with zero bindings is refused by
    /// `gate::declare`'s own ground before ground 9 ever gets a turn.
    #[tokio::test]
    async fn clearing_severity_in_the_same_revise_that_drops_bindings_still_refuses_the_bindings_drop() {
        let srv = server();
        let mut args = base_remember("clear-severity-keep-bindings-refusal-1");
        args.kind = "orientation".to_string();
        // Same reason as the sibling test above: a light rule isolates ground 9.
        args.severity = Some("house_style".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-severity-keep-bindings-refusal-1".to_string(),
            text: None,
            severity: Some("".to_string()), // deliberate, legitimate clear
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            // Never had a clear convention - still a silent drop (see the
            // sibling test above on why naming any one of the three empties
            // all three).
            moments: Some(vec![]),
            targets: Some(vec![]),
            always: Some(false),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("REFUSED"), "expected the bindings drop to still be refused, got: {reply}");
        assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

        let get_reply =
            srv.get(Parameters(GetArgs { id: "clear-severity-keep-bindings-refusal-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::HouseStyle), "a refused revise must change nothing");
        assert!(!item.bindings.is_empty(), "a refused revise must change nothing, bindings included");
    }

    // -------------------------------------------------------------- tags
    //
    // Why: an item whose only tag is stale must be able to lose that tag through
    // `revise`. `tags: []` is refused unconditionally by ground 9 (see the two tests
    // above on why `tags` sits apart from `bindings`), even though
    // `Option<Vec<String>>` already tells "omitted" apart from "given, but empty"
    // without any help from the model crate. `tags_cleared` (in `revise` itself) is the
    // fix; each test below pins one leg of the resulting convention.

    #[tokio::test]
    async fn revise_that_omits_tags_keeps_the_current_tags() {
        let srv = server();
        let mut args = base_remember("keep-tags-1");
        // Ground 11 (`gate::shape_problems`) asks a Rule the "no-literal"
        // question whenever it is heavy (irreversible/costly severity) OR
        // its own text names something concrete, unless it carries a check
        // or already answered the question in its tags. House style plus
        // base_remember's plain default text ("never force-push to main",
        // which names nothing concrete on its own - see that fixture's own
        // comment) keeps BOTH halves of that OR false, so this fixture's
        // tags can be anything this test wants them to be, not specifically
        // the no-literal reason base_remember sets.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string(), "ci".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "keep-tags-1".to_string(),
            // Same edit `revise_updates_text_and_keeps_untouched_fields`
            // uses: plain prose, nothing that reads as a command, flag or
            // path - ground 11 (see `gate::shape_problems`) reruns on the
            // REVISED text too, and a literal-looking edit here would
            // refuse this call for an unrelated reason, not the one this
            // test is about.
            text: Some("never force-push to main, ever".to_string()),
            severity: None,
            project: None,
            tags: None, // omitted - must keep the current tags untouched
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "keep-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            teeth_free(&item.tags),
            vec!["safety".to_string(), "ci".to_string()],
            "an omitted tags field must keep the current tags"
        );
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_tags_list_succeeds_and_the_reply_says_so() {
        let srv = server();
        let mut args = base_remember("clear-tags-1");
        // See the sibling test above on why this needs to be house_style,
        // not just a lighter tag: ground 11 keys on severity OR a literal
        // in the text, and this fixture's tags replace base_remember's own
        // no-literal answer.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string(), "ci".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-tags-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: Some(vec![]), // deliberate clear, per the documented convention
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");
        assert!(reply.contains("tags cleared"), "expected the reply to say tags were cleared, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.tags,
            vec![model::store::TEETH_NOTE_TAG.to_string()],
            "a deliberate clear clears every tag of the writer's; THOR's own label is not the writer's to clear"
        );
    }

    #[tokio::test]
    async fn revise_with_a_new_tags_list_replaces_the_whole_set() {
        let srv = server();
        let mut args = base_remember("replace-tags-1");
        // See the first tags test above on why this needs to be house_style.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "replace-tags-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: Some(vec!["reviewed".to_string(), "ci".to_string()]),
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        // A replace is not a clear, so the reply must not claim one.
        assert!(!reply.contains("tags cleared"), "a replace is not a clear: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "replace-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            teeth_free(&item.tags),
            vec!["reviewed".to_string(), "ci".to_string()],
            "a new list must replace the whole set, old tags included"
        );
    }

    // -------------------------------------------------------- clear_* flags
    //
    // Why: bitten twice through this real tool surface
    // Every clearing test above types the
    // field's own empty string, the one spelling `ReviseArgs`' doc comments
    // have ever documented - and an assistant's own tool-call layer drops
    // that empty-string argument before it ever reaches this server, so the
    // documented clear was never actually reachable from the very caller the
    // documentation is written for. Both sessions gave up, retracted the
    // rule they meant to correct, and stored a fresh one with no check -
    // silently losing its history instead of fixing it. `clear_severity`,
    // `clear_project`, `clear_expires`, `clear_key`, `clear_falsifier` and
    // `clear_check` (see `merge_clear_flag`'s own doc comment) are the fix: a
    // plain JSON boolean survives every tool-call layer this crate has
    // measured a string getting dropped by, folded into the exact same
    // `ClearedFields` handling the empty string has always used - never a
    // second mechanism. Each test below is named after the exact property it
    // pins, and fails when the fix it names is reverted.

    #[tokio::test]
    async fn clear_severity_flag_clears_a_populated_severity() {
        // The flag-spelled twin of `revise_clearing_a_populated_severity_
        // succeeds` above. Fails if `clear_severity` regresses to a no-op
        // (the merge dropped, or never wired into `severity_arg`): the reply
        // would still say "revised" (the call is otherwise valid) but
        // `item.severity` would still read back as `irreversible`.
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-severity-flag-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-severity-flag-1".to_string(),
                clear_severity: true,
                because: Some("the fixture is only about the clear flag".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, None, "clear_severity must actually clear the field");
        assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
    }

    #[tokio::test]
    async fn clear_project_flag_clears_a_populated_project() {
        // The flag-spelled twin of `revise_clearing_a_populated_project_
        // succeeds` above. Fails the same way: a reverted `clear_project`
        // still replies "revised" but leaves `item.project` at "thor2".
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-flag-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-project-flag-1".to_string(),
                clear_project: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "clear_project must actually clear the field");
    }

    #[tokio::test]
    async fn clear_expires_flag_clears_a_populated_expires() {
        // The flag-spelled twin of `revise_clearing_a_populated_expires_
        // succeeds` above; same Report fixture, for the same reason (only a
        // Report may carry expires at all).
        let srv = server_knowing(&["test-project"]);
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-flag-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-expires-flag-1".to_string(),
                clear_expires: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, None, "clear_expires must actually clear the field");
    }

    #[tokio::test]
    async fn clear_key_flag_clears_a_populated_key() {
        // The flag-spelled twin of `revise_clearing_a_populated_key_
        // succeeds` above; a Rule on purpose, not a Lookup, for the same
        // reason that sibling test gives (a Lookup REQUIRES a key, which
        // would confound this test with a different refusal).
        let srv = server();
        let mut args = base_remember("clear-key-flag-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-key-flag-1".to_string(),
                clear_key: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, None, "clear_key must actually clear the field");
    }

    #[tokio::test]
    async fn clear_falsifier_flag_clears_a_populated_falsifier() {
        // The flag-spelled twin of `revise_clearing_a_populated_falsifier_
        // succeeds` above; a Report on purpose, not a Rule/Orientation
        // (those two REQUIRE a falsifier, which would confound this test).
        let srv = server_knowing(&["test-project"]);
        let mut args = blank_report("clear-falsifier-flag-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-falsifier-flag-1".to_string(),
                clear_falsifier: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.falsifier, None, "clear_falsifier must actually clear the field");
    }

    // `clear_check` has no standalone "clears the field" test of its own:
    // clearing a POPULATED check on a Rule/Orientation is always a
    // weakening (see `weakenings` in model::gate), so the two tests right
    // below - refused with no `because`, accepted and named with one - are
    // that test, and a third copy would prove nothing the second does not.

    #[tokio::test]
    async fn clear_check_flag_on_a_checked_rule_with_no_because_is_refused_by_ground_28() {
        // The flag-spelled twin of `revise_refuses_weakening_a_checked_
        // rule_with_no_because` above: GROUND 28 must fire identically
        // whichever spelling asked for the clear, because `clear_check` is
        // folded into `check_kind` (see the `revise` handler's own comment
        // on `check_kind_arg`) before `weakenings` ever runs - the two
        // spellings build the exact same `updated` item. Fails if
        // `clear_check` bypassed that fold instead of joining it: the reply
        // would start with "revised" instead of "REFUSED", proving a clear
        // could take the teeth off a proof-backed rule with no reason
        // recorded anywhere - the whole hole ground 28 exists to close.
        let srv = server();
        let mut args = base_remember("clear-check-flag-no-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-flag-no-because-1".to_string(),
                clear_check: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(
            reply.contains("this clears the check of a rule that can refuse a write"),
            "the refusal must name the weakening GROUND 28 saw: {reply}"
        );
        assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-no-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_some(), "a refused weakening must change nothing");
    }

    #[tokio::test]
    async fn clear_check_flag_on_a_checked_rule_with_a_because_is_accepted_and_named() {
        // The flag-spelled twin of `revise_accepts_weakening_a_checked_
        // rule_with_a_because_and_the_reply_names_it` above, and also this
        // flag's own "clears the field" proof (see the comment above these
        // two tests on why that is one test, not two).
        let srv = server();
        let mut args = base_remember("clear-check-flag-with-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-flag-with-because-1".to_string(),
                clear_check: true,
                because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("weakened: check cleared"), "the reply must name the weakening: {reply}");
        assert!(
            reply.contains("because: the roadmap file check is redundant now that CI verifies it"),
            "the reply must echo the reason back: {reply}"
        );

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-with-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "clear_check must actually clear the field");
    }

    #[tokio::test]
    async fn clear_severity_together_with_a_real_severity_is_refused_naming_the_conflict() {
        // Fails if `merge_clear_flag`'s own conflict check is reverted (or
        // its call site stops passing `args.clear_severity` through): the
        // flag and the value would stop contradicting each other, and this
        // reply would start with "revised" - silently picking a winner
        // instead of refusing the contradiction outright.
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("clear-severity-conflict-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-severity-conflict-1".to_string(),
                clear_severity: true,
                severity: Some("costly".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'severity'"), "{reply}");
        assert!(reply.contains("clear_severity"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_project_together_with_a_real_project_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["thor2", "other-project"]);
        let mut args = base_remember("clear-project-conflict-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-project-conflict-1".to_string(),
                clear_project: true,
                project: Some("other-project".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'project'"), "{reply}");
        assert!(reply.contains("clear_project"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, Some("thor2".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_expires_together_with_a_real_expires_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["test-project"]);
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-conflict-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-expires-conflict-1".to_string(),
                clear_expires: true,
                expires: Some("2028-01-01".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'expires'"), "{reply}");
        assert!(reply.contains("clear_expires"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, Some("2027-01-01".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_key_together_with_a_real_key_is_refused_naming_the_conflict() {
        let srv = server();
        let mut args = base_remember("clear-key-conflict-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-key-conflict-1".to_string(),
                clear_key: true,
                key: Some("another-key".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'key'"), "{reply}");
        assert!(reply.contains("clear_key"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, Some("some-lookup-key".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_falsifier_together_with_a_real_falsifier_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["test-project"]);
        let mut args = blank_report("clear-falsifier-conflict-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-falsifier-conflict-1".to_string(),
                clear_falsifier: true,
                falsifier: Some("a different falsifier entirely".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'falsifier'"), "{reply}");
        assert!(reply.contains("clear_falsifier"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.falsifier,
            Some("this incident happens again within a week".to_string()),
            "a refused revise must change nothing"
        );
    }

    #[tokio::test]
    async fn clear_check_together_with_a_real_check_kind_is_refused_naming_the_conflict() {
        // `clear_check`'s own conflict check, separate from the
        // check_path/check_literal/check_literals one below: asking to
        // clear the check while also naming a REAL check_kind to replace it
        // with is the same contradiction the other five flags refuse, just
        // spelled on the one field whose empty-string convention lives on
        // `check_kind` rather than on a field of its own.
        let srv = server();
        let mut args = base_remember("clear-check-conflict-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-conflict-1".to_string(),
                clear_check: true,
                check_kind: Some("forbidden".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'check_kind'"), "{reply}");
        assert!(reply.contains("clear_check"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused revise must change nothing"
        );
    }

    #[tokio::test]
    async fn clear_check_together_with_a_check_path_is_refused_and_changes_nothing() {
        // The flag-spelled twin of `revise_clearing_check_kind_while_also_
        // giving_check_path_is_refused_and_changes_nothing` above: proves
        // `clear_check` is folded into `check_kind` BEFORE that same
        // check_path/check_literal/check_literals conflict branch runs,
        // rather than a second, separate check that might disagree with it.
        // Fails if `clear_check` skipped that fold: the reply would start
        // with "revised" and check_path would silently replace the check
        // instead of being refused alongside the clear. The reply is checked
        // against the CONFLICT branch's own wording, not merely "invalid
        // check" - `check_kind: None, check_path: Some(_)` alone is ALSO
        // refused, by a different ground with the same "invalid check"
        // prefix, which would let this test pass for the wrong reason if
        // `clear_check` silently stopped reaching this branch at all.
        let srv = server();
        let mut args = base_remember("clear-check-path-conflict-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-path-conflict-1".to_string(),
                clear_check: true,
                check_path: Some("OTHER.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("clearing a check takes none of them"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-path-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused clear attempt must change nothing"
        );
    }

    #[tokio::test]
    async fn a_plain_revise_with_no_clear_flags_leaves_every_field_unchanged() {
        // THE PROPERTY THAT MAKES THE SIX FLAGS SAFE TO ADD: a revise that
        // never mentions any of them must behave EXACTLY as it did before
        // they existed - every `clear_*` bool defaults to `false`, and
        // `merge_clear_flag` must be a true no-op on `false`. Fails if any
        // default flipped to `true`, or if the merge changed a value it was
        // never asked to touch: the text edit below would still land
        // (proving the call itself works) but one of severity/project/key/
        // check would no longer match the fixture's own values.
        let srv = server_knowing(&["thor2"]);
        let mut args = roadmap_rule("plain-revise-no-flags-1");
        args.project = Some("thor2".to_string());
        args.key = Some("some-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "plain-revise-no-flags-1".to_string(),
                text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(!reply.contains("weakened"), "an ordinary edit must not be read as a weakening: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "plain-revise-no-flags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
        assert_eq!(item.project, Some("thor2".to_string()), "untouched field must be kept");
        assert_eq!(item.key, Some("some-key".to_string()), "untouched field must be kept");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "untouched field must be kept"
        );
    }

    // ----------------------------------------------------------- pin/unpin

    #[tokio::test]
    async fn pin_adds_the_always_binding_and_it_shows_up() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("pin-1");
        args.always = false;
        // A project, because a source-file anchor on a GLOBAL item is refused
        // by ground 19: it would fire in every repository that has a file by
        // that name. Real callers name the project; so does this fixture.
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/pin_test.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reason = Some("fixture: this rule must hold in every conversation, not only at one file".to_string());
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-1".to_string(), because: reason })).await;
        assert!(reply.starts_with("pinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "pin-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.bindings.contains(&Binding::Always), "a pinned item must carry the Always binding: {item:?}");
        assert!(
            item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
            "pin must keep the item's other bindings, not replace them: {item:?}"
        );
    }

    // ----------------------------------- the pinned start block: the owner's rules

    /// A pin request for a project rule with no place binding.
    fn plain_pin(id: &str, text: &str, because: Option<&str>) -> RememberArgs {
        let mut args = base_remember(id);
        args.text = text.to_string();
        args.severity = None;
        args.tags = vec![];
        args.always = true;
        args.project = Some("some-project".to_string());
        args.targets = vec![];
        args.because = because.map(str::to_string);
        args
    }

    /// Fills the pinned block of 'some-project' until less than `room` bytes are left.
    fn fill_pinned_block(srv: &ThorMcpServer, room: usize) {
        let mut store = srv.store.lock().unwrap();
        let mut n = 0;
        loop {
            let used = model::store::standing_block_use(&store, &["some-project".to_string()], false, 1).first().map_or(0, |b| b.used);
            let used = used.max(model::item::standing_head_bytes());
            if model::item::STANDING_BLOCK_LIMIT_BYTES - used < room {
                return;
            }
            let item = model::item::Item {
                id: format!("fill-{n:03}"),
                kind: Kind::Rule,
                text: format!("filler {n:03} {}", "w".repeat(240)),
                bindings: vec![Binding::Always],
                severity: None,
                project: Some("some-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the filler turns out to matter".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &item).unwrap();
            n += 1;
        }
    }

    /// A pin of a rule that names a place is refused, with nothing written, and says why.
    #[tokio::test]
    async fn a_pin_of_a_rule_bound_to_a_place_is_refused_and_says_why() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("place-1");
        args.always = false;
        args.because = None;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        for because in [Some("fixture: short".to_string())] {
            let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-1".to_string(), because })).await;
            assert!(reply.starts_with("REFUSED"), "{reply}");
            assert!(reply.contains("arrives when it is needed") && reply.contains("hold in every conversation"), "{reply}");
            assert!(reply.contains("`because`") && reply.contains("20 characters"), "the way out is named: {reply}");
            assert!(!still_pinned(&srv, "place-1"), "nothing was written");
        }
        // The same through remember and through revise.
        let mut pinned = base_remember("place-2");
        pinned.because = Some("fixture: short".to_string());
        pinned.project = Some("some-project".to_string());
        pinned.targets = vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "place-2").is_err(), "nothing was stored");
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "place-1".to_string(), because: Some("fixture: short".to_string()), always: Some(true), targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }]), ..Default::default() }))
            .await;
        assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
        // A pin with no place binding is not affected.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("plain-1", "Keep every answer short and plain.", Some("fixture: ok")))).await;
        assert!(reply.starts_with("stored"), "{reply}");
    }

    /// With `because` of 20 characters the place-bound pin is written, the reason is in the
    /// history, and doctor lists it. A pin that already stands is left alone.
    #[tokio::test]
    async fn a_place_bound_pin_with_a_reason_is_written_and_kept_in_the_history() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("place-3");
        args.always = false;
        args.because = None;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_3.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        let reason = "fixture: every session touches this file, so it must hold in every conversation";
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-3".to_string(), because: Some(reason.to_string()) })).await;
        assert!(reply.starts_with("pinned"), "{reply}");
        let store = srv.store.lock().unwrap();
        let item = model::store::show(&store, "place-3").unwrap();
        assert!(item.bindings.contains(&Binding::Always) && model::store::is_place_reason_pin(&item), "{item:?}");
        let history = model::store::history(&store, "place-3").unwrap();
        assert!(history.iter().any(|r| r.because.as_deref() == Some(reason)), "the reason is in the history");
        let (place, overflow) = model::store::pin_exceptions(&store);
        assert_eq!(place, vec![("place-3".to_string(), Some("some-project".to_string()))]);
        assert!(overflow.is_empty());
    }

    /// A pin that would not fit the full block is refused with the three steps in order.
    #[tokio::test]
    async fn a_pin_that_does_not_fit_the_full_block_is_refused_with_the_steps_in_order() {
        let (_dir, _db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some("fixture: no room")))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("session start block of project 'some-project'"), "{reply}");
        let (fold, down, owner) = (reply.find("(1) FOLD"), reply.find("(2) UNPIN OR RETRACT"), reply.find("(3) If none can go, ASK THE OWNER"));
        assert!(fold.is_some() && down > fold && owner > down, "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "too-many").is_err(), "nothing was stored");
        // A reason that is not the owner's quoted message does not lift it.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some("there is plenty of room for this one, really")))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("the owner's"), "{reply}");
    }

    /// The owner's own go, checked by the hook, writes the pin as an overflow pin: out of the
    /// block, kept for the first prompt. A quote nobody witnessed, or a piece of his message, does not.
    #[tokio::test]
    async fn the_owners_checked_go_writes_an_overflow_pin_and_an_unchecked_quote_does_not() {
        let (dir, db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let message = "Ja, zet overflow-1 maar vast, dat geldt in elk gesprek.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner said yes: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        let witness = |because: &str| {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": "overflow-1", "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            )
        };

        // Unchecked: the hook never saw it.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("not one whole message of the last two the owner typed"), "an unwitnessed quote is only text: {reply}");
        // A piece of his message is not his message.
        let piece = "the owner said yes: \"Ja, zet overflow-1 maar vast\"";
        witness(piece);
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(piece)))).await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "overflow-1").is_err());

        // The whole message, witnessed.
        witness(&quote);
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
        assert!(reply.starts_with("stored"), "{reply}");
        let store = srv.store.lock().unwrap();
        let item = model::store::show(&store, "overflow-1").unwrap();
        assert!(model::store::is_overflow_pin(&item) && item.bindings.contains(&Binding::Always), "{item:?}");
        // Not counted in the block's bytes, named as an overflow pin (the hook delivers it at the
        // first prompt: see the serve hook test).
        let use_of = model::store::standing_block_use(&store, &["some-project".to_string()], false, 100);
        let block = use_of.first().expect("the block");
        assert!(!block.largest.iter().any(|(id, _)| id == "overflow-1"), "not in the block: {block:?}");
        assert!(block.overflow.iter().any(|(id, _)| id == "overflow-1"), "{block:?}");
        let (_, overflow) = model::store::pin_exceptions(&store);
        assert_eq!(overflow.len(), 1);
    }

    /// THE START BLOCK IS THE OWNER'S: no pin without his own whole message, through any of the
    /// three tools; with it the pin is written (also when the block has room); an already pinned
    /// note can still be revised.
    #[tokio::test]
    async fn a_pin_needs_the_owners_own_message_and_a_pinned_note_can_still_be_revised() {
        let (dir, db, srv) = unpin_fixture();
        // Without his words, through remember, pin and revise: refused, nothing written.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("own-1", "Keep every answer short.", None))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's") && reply.contains("repeat the call"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "own-1").is_err(), "nothing was stored");
        let mut unpinned = plain_pin("own-2", "Keep every answer plain.", None);
        unpinned.always = false;
        unpinned.targets = vec![TargetArg { kind: "path".to_string(), value: "src/own_2.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(unpinned)).await.starts_with("stored"));
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some("I think it should come along in every conversation".to_string()) })).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
        let revise = ReviseArgs { id: "own-2".to_string(), always: Some(true), ..Default::default() };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
        assert!(!still_pinned(&srv, "own-2"), "nothing was written");

        // With his whole message, witnessed by the hook: written.
        let message = "Ja, laat own-2 maar in elk gesprek meekomen.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner said: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "own-2", "because": quote }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some(quote) })).await;
        assert!(reply.starts_with("pinned"), "{reply}");
        assert!(still_pinned(&srv, "own-2"));

        // An already pinned note keeps being maintained without asking him again.
        let revise = ReviseArgs { id: "own-2".to_string(), text: Some("Keep every answer plain and short.".to_string()), ..Default::default() };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(still_pinned(&srv, "own-2"));
    }

    /// A rule filed under a subject that has no folder says so in its reply.
    #[tokio::test]
    async fn a_note_filed_under_a_project_with_no_folder_says_so() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = plain_pin("sub-1", "The tiles come from the shop on the corner.", None);
        args.always = false;
        args.targets = vec![TargetArg { kind: "project".to_string(), value: "some-project".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");
        assert!(reply.contains("'some-project' has 1 note but no folder of its own"), "{reply}");
        assert!(reply.contains("run the installer with --topic from inside it"), "{reply}");
    }

    /// A caller cannot write the exception tags itself: a copy of them is dropped.
    #[tokio::test]
    async fn the_exception_tags_cannot_be_written_by_the_caller() {
        let (_dir, _db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let mut args = plain_pin("forged-1", &text, Some("fixture: x"));
        args.tags = vec![model::store::OVERFLOW_PIN_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("(3) If none can go"), "{reply}");
    }

    #[tokio::test]
    async fn unpin_removes_the_always_binding_but_keeps_the_rest() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("unpin-1");
        args.always = true;
        args.project = Some("some-project".to_string()); // see the note in the pin test
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/unpin_test.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-1".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
        assert!(reply.starts_with("unpinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "unpin-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(!item.bindings.contains(&Binding::Always), "unpin must remove the Always binding: {item:?}");
        assert!(
            item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
            "unpin must keep the item's other bindings: {item:?}"
        );
    }

    /// Why: unpinning an item whose ONLY binding is
    /// Always would leave it with none at all - a Rule/Orientation with no
    /// binding can never fire (see `model::gate::declare`, ground 1), so this
    /// must refuse loudly rather than silently create a rule nothing can ever
    /// trigger again.
    #[tokio::test]
    async fn unpin_that_would_empty_the_bindings_is_refused() {
        let srv = server();
        // base_remember is Always-bound only: no moments, no targets.
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("unpin-2"))).await.starts_with("stored"));

        let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-2".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("no binding"), "expected the reason to name the empty-binding problem: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "unpin-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.bindings, vec![Binding::Always], "a refused unpin must change nothing");
    }

    #[tokio::test]
    async fn pinning_an_already_pinned_item_is_idempotent() {
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pin-2"))).await.starts_with("stored")); // already always: true

        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-2".to_string(), because: None })).await;
        assert!(reply.contains("already pinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "pin-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.bindings, vec![Binding::Always], "pinning twice must never duplicate the binding");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "an idempotent pin must not append a redundant revision");
    }

    // --------------------------------------------------------------- lookup

    #[tokio::test]
    async fn lookup_finds_across_project_boundaries() {
        // Named after the defect it prevents: session start scopes to a
        // project on purpose, but lookup (surface 4) must not - an item
        // declared under a DIFFERENT project must still come back.
        let srv = server_knowing(&["project-a", "project-b"]);
        let mut a = RememberArgs {
            kind: "report".to_string(),
            expires: Some("2027-01-01".to_string()),
            falsifier: None,
            always: false,
            project: Some("project-a".to_string()),
            ..blank_report("cross-proj-a")
        };
        // Distinct text on purpose (past the near-duplicate refusal in
        // model::store::declare, which is keyed on kind + text and does not
        // itself look at project) - "filament" is what the lookup query
        // below matches on, and it appears in both without the two texts
        // being the same fact reworded.
        a.text = "shared filament tuning notes for PLA nozzle temperature".to_string();
        let mut b = RememberArgs { project: Some("project-b".to_string()), ..blank_report("cross-proj-b") };
        b.text = "shared filament tuning notes for ABS bed adhesion settings".to_string();
        b.expires = Some("2027-01-01".to_string());

        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(a)).await.starts_with("stored"));
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(b)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("filament".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("cross-proj-a"), "{reply}");
        assert!(reply.contains("cross-proj-b"), "expected an item from a different project too: {reply}");
    }

    /// The agent's tool and the CLI's `search` finish an answer through one function
    /// (`serve::lookup::finish`): evaluation reports are left out and counted, and come back on
    /// `kind: report`, on `include_evaluations`, and on an exact id.
    #[tokio::test]
    async fn both_doors_onto_lookup_leave_out_evaluation_reports_alike() {
        let srv = server_knowing(&["test-project"]);
        let mut weekly = blank_report("eval-shop-2026-12-01");
        weekly.text = "weekly review of the shop notes".to_string();
        let mut plain = blank_report("shop-notes");
        plain.text = "plain notes about the shop".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(plain)).await.starts_with("stored"));
        let filed = remembered_item(&weekly).unwrap();
        let mut filed = filed;
        filed.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        srv.store.lock().unwrap().append_created_unless_live("s", "l", "a", &filed.id, &model::store::canonical_body(&filed).unwrap()).unwrap();

        let ask = |kind: Option<&str>, include: Option<bool>, query: &str| LookupArgs {
            scope: None,
            query: Some(query.to_string()),
            key: None,
            kind: kind.map(str::to_string),
            include_evaluations: include,
        };
        let plain_reply = srv.lookup(Parameters(ask(None, None, "shop"))).await;
        assert!(!plain_reply.contains("eval-shop-2026-12-01"), "{plain_reply}");
        assert!(plain_reply.contains("(1 evaluation report(s) left out; pass kind: report or include_evaluations: true)"), "{plain_reply}");
        let flagged = srv.lookup(Parameters(ask(None, Some(true), "shop"))).await;
        assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
        let by_kind = srv.lookup(Parameters(ask(Some("report"), None, "shop"))).await;
        assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
        let by_id = srv.lookup(Parameters(ask(None, None, "eval-shop-2026-12-01"))).await;
        assert!(by_id.starts_with("eval-shop-2026-12-01"), "{by_id}");
        let empty = srv.lookup(Parameters(ask(None, None, "weekly review"))).await;
        assert!(empty.contains("no matches") && empty.contains("1 evaluation report(s) left out"), "{empty}");
    }

    #[tokio::test]
    async fn lookup_by_key_answers_only_the_exact_lookup() {
        let srv = server_knowing(&["release-checklist", "test-project"]);
        let mut lookup_item = blank_report("release-checklist-item");
        lookup_item.kind = "lookup".to_string();
        lookup_item.text = "the release checklist lives in RELEASE.md".to_string();
        lookup_item.key = Some("release-checklist".to_string());
        lookup_item.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(lookup_item)).await.starts_with("stored"));

        let hit = srv
            .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("release-checklist".to_string()), kind: None, include_evaluations: None }))
            .await;
        assert!(hit.contains("RELEASE.md"), "{hit}");

        let miss = srv
            .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("no-such-key".to_string()), kind: None, include_evaluations: None }))
            .await;
        assert!(miss.contains("no lookup found"), "{miss}");
    }

    /// CHANGED DELIBERATELY and the old promise is written out
    /// so the change is not silent: calling `lookup` with neither argument used
    /// to be a named error telling you to pass one. It now answers the question
    /// that error made unanswerable - which addresses exist.
    ///
    /// Why: the store held 2 `Lookup` items out of 3523 and
    /// neither had ever been served. `search` filters that kind out by design,
    /// so the only way in is an exact key - and nothing could ask which keys
    /// there are. A holder nobody can discover is a write-only holder, which is
    /// why lists ended up stored as loose facts instead, where an answer is
    /// capped and still looks complete.
    #[tokio::test]
    async fn lookup_with_neither_query_nor_key_returns_the_catalogue() {
        let srv = server_knowing(&["boeken", "test-project"]);
        let mut register = blank_report("reg-boeken");
        register.kind = "lookup".to_string();
        register.key = Some("boeken 2026-08".to_string());
        register.text = "2026-08-11 Dune\n2026-08-16 Piranesi".to_string();
        register.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

        let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
        assert!(reply.contains("boeken"), "the scope must be named: {reply}");
        assert!(reply.contains("2 rows"), "the row count must be exact: {reply}");
        assert!(reply.contains("2026-08-11"), "the span must show when it starts: {reply}");
    }

    /// The register's own key decides its scope, so opening a lane costs
    /// nothing but writing the register - there is no table to keep in step.
    #[tokio::test]
    async fn a_register_announces_its_own_scope() {
        let srv = server_knowing(&["uitgaven"]);
        let mut register = blank_report("reg-uitgaven-2026-08");
        register.kind = "lookup".to_string();
        register.key = Some("uitgaven 2026-08".to_string());
        register.text = "2026-08-16 tandarts 85 euro".to_string();
        register.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

        let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
        assert!(reply.contains("scope uitgaven"), "the first word of the key is the scope: {reply}");
    }

    /// THE COMPLAINT THIS ANSWERS, from the owner a collection
    /// must work like an index, not like one page with a thousand lines on it.
    ///
    /// So a collection GROWS by writing another ordinary item carrying the same
    /// scope - never by appending to a page that already exists - and opening
    /// the scope lists them, one line each. Two books, two items, two lines,
    /// with the second one not glued onto the first.
    #[tokio::test]
    async fn a_second_entry_in_a_scope_is_its_own_item_not_a_line_glued_onto_the_first() {
        let srv = server_knowing(&["boeken"]);
        for (id, text) in [
            ("boek-dune", "2026-08-11 Dune - Frank Herbert, uitgelezen"),
            ("boek-piranesi", "2026-08-16 Piranesi - Susanna Clarke, halverwege"),
        ] {
            let mut book = blank_report(id);
            book.project = Some("boeken".to_string());
            book.text = text.to_string();
            assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(book)).await.starts_with("stored"));
        }

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: Some("boeken".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("scope boeken: 3 item(s)"), "the true size comes first, seed included: {reply}");
        let listed: Vec<&str> = reply.lines().filter(|l| l.starts_with("  boek-")).collect();
        assert_eq!(listed.len(), 2, "one line per book, in date order: {reply}");
        assert!(listed[0].contains("Dune") && listed[1].contains("Piranesi"), "{reply}");
    }

    /// A scope narrows a search; it can never widen one. The unscoped answer
    /// holds both books, the scoped answer holds only the one filed there.
    #[tokio::test]
    async fn a_scope_narrows_a_query_to_that_scope_alone() {
        let srv = server_knowing(&["boeken", "eten"]);
        for (id, text, scope) in [
            ("boek-desem", "Desem - het complete handboek over gist", "boeken"),
            ("recept-desem", "Desembrood bakken: 20 uur rijzen op kamertemperatuur", "eten"),
        ] {
            let mut it = blank_report(id);
            it.project = Some(scope.to_string());
            it.text = text.to_string();
            assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(it)).await.starts_with("stored"));
        }

        let wide = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("desem".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(wide.contains("boek-desem") && wide.contains("recept-desem"), "{wide}");

        let narrow = srv
            .lookup(Parameters(LookupArgs {
                scope: Some("boeken".to_string()),
                query: Some("desem".to_string()),
                key: None,
                kind: None,
                include_evaluations: None,
            }))
            .await;
        assert!(narrow.contains("boek-desem"), "the hit filed here survives: {narrow}");
        assert!(!narrow.contains("recept-desem"), "the one filed elsewhere is gone: {narrow}");
    }

    /// THE FRICTION THIS REMOVES. Without the list attached, a fresh agent
    /// needs three calls to file one everyday fact: write, get refused, look up
    /// the scopes, write again. The refusal has to carry the choice, because
    /// the gate that produces it is handed an item and never the store.
    #[tokio::test]
    async fn a_write_with_no_scope_is_refused_with_the_existing_scopes_named() {
        let srv = server_knowing(&["eten"]);
        let mut filed = blank_report("recept-1");
        filed.project = Some("eten".to_string());
        filed.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(filed)).await.starts_with("stored"));

        let mut loose = blank_report("sportschema-1");
        loose.project = None;
        loose.text = "Push/pull/legs, drie keer per week.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(loose)).await;

        assert!(reply.contains("REFUSED"), "a write with no scope must not land: {reply}");
        assert!(reply.contains("scopes that already exist"), "the choice must come with the refusal: {reply}");
        assert!(reply.contains("eten"), "and it must name the real ones: {reply}");
        assert!(reply.contains("ask the owner"), "if none fits, asking beats inventing: {reply}");
    }

    /// Why: measured twice in two days: an agent filed the
    /// owner's personal profile under a collection nobody had ever named, and
    /// the next session proposed a second one beside it. Both were about his
    /// own life and belonged in the library; nothing asked, because nothing
    /// could.
    #[tokio::test]
    async fn opening_a_collection_nobody_named_is_refused_and_names_both_lanes() {
        let srv = server_knowing(&["eten"]);
        let mut invented = blank_report("voeding-1");
        invented.project = Some("voeding-fitness".to_string());
        invented.text = "140 g eiwit per dag, wei na de training.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(invented)).await;

        assert!(reply.contains("REFUSED"), "an invented collection must not land: {reply}");
        assert!(reply.contains("voeding-fitness"), "it must say which name it refused: {reply}");
        assert!(reply.contains("scopes that already exist"), "the work lane, to pick from: {reply}");
        assert!(reply.contains("shelves in the library"), "and the other lane, which is often the right one: {reply}");
        assert!(reply.contains("ASK HIM"), "asking beats inventing: {reply}");
        assert!(
            reply.contains("new_collection_named_by_owner"),
            "and the refusal has to say how to finish once he answers: {reply}"
        );
    }

    /// A register carries its collection in its own key, so an agent writing
    /// one is opening a collection whatever it looks like - that is exactly how
    /// the profile got in.
    ///
    /// an agent hit this exact refusal for a Lookup,
    /// could not tell what field it was even about (nothing said the KEY was
    /// the thing to change), and abandoned the write. The refusal must now
    /// say plainly that a Lookup's key IS the place it opens, alongside the
    /// key it refused.
    #[tokio::test]
    async fn a_register_on_an_unnamed_key_is_refused_too() {
        let srv = server_knowing(&["eten"]);
        let mut register = blank_report("profiel-1");
        register.kind = "lookup".to_string();
        register.key = Some("profiel".to_string());
        register.project = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await;
        assert!(reply.contains("REFUSED"), "a register opens a collection too: {reply}");
        assert!(reply.contains("profiel"), "{reply}");
        assert!(
            reply.contains("a Lookup's key IS the place it opens"),
            "a Lookup's refusal must say plainly that the key is what to change: {reply}"
        );
    }

    /// Why: measured in a sandbox on a freshly installed
    /// store: the Stop hook (`serve::setup_debt`) holds every turn until
    /// `model::store::OWNER_SETUP_ANSWERS_ID` exists as a live item, but a
    /// brand-new store names zero scopes - `server()` below, not
    /// `server_knowing`, is the point - so the one write setup is waiting on
    /// is exactly the write both the collection gate and gate ground 21
    /// would otherwise refuse. Proven through `remember` itself, the real
    /// tool path an agent actually calls, not only `model::gate::declare`.
    #[tokio::test]
    async fn the_owner_setup_answers_land_on_a_store_with_zero_scopes() {
        let srv = server();
        let mut args = blank_report(model::store::OWNER_SETUP_ANSWERS_ID);
        args.project = None;
        args.text = "reply length: short. language: Dutch. lanes: work only.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "the setup answer must land on a store with no scopes at all: {reply}");
    }

    /// THE NARROW SCOPE THIS EXEMPTION MUST KEEP, at the collection gate
    /// too: any other project-less Report is refused exactly as before, and
    /// never by way of an invented `new_collection_named_by_owner`.
    #[tokio::test]
    async fn any_other_id_with_no_project_is_still_refused_on_a_store_with_zero_scopes() {
        let srv = server();
        let mut args = blank_report("some-other-report");
        args.project = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED"), "only the setup answer id is exempt: {reply}");
        assert!(reply.contains(model::gate::NO_SCOPE_PROBLEM), "ground 21 must still be the one speaking: {reply}");
        assert!(
            !reply.contains("new_collection_named_by_owner"),
            "an empty store refuses through ground 21, never by inviting an invented collection: {reply}"
        );
    }

    /// Why: doctor named four items
    /// owed a judgement, all four retracted, and marking one moved the
    /// counter. A debt payable with the dead is not a debt.
    #[tokio::test]
    async fn a_verdict_on_a_retracted_item_is_refused_and_records_nothing() {
        let srv = server_knowing(&["eten"]);
        let mut doomed = blank_report("weg-ermee");
        doomed.project = Some("eten".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(doomed)).await.starts_with("stored"));
        assert!(srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
                id: "weg-ermee".to_string(),
                reason: "toch niet waar gebleken".to_string(),
            }))
            .await
            .starts_with("retracted"));

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-ermee".to_string(), noise: true, place: None })).await;
        assert!(reply.contains("not live"), "{reply}");
        assert!(reply.contains("Nothing was recorded"), "{reply}");
    }

    /// The agent door has to be able to CORRECT what it filed, or the only
    /// way to fix a typo is a second entry saying the same thing better -
    /// which is how a shelf stops being worth reading.
    #[tokio::test]
    async fn shelve_with_a_number_corrects_that_entry_instead_of_filing_a_second_one() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "eten".to_string(),
                title: "Spareribs met kersenhout".to_string(),
                body: "Twee uur op 120 graden.".to_string(),
                labels: vec!["bbq".to_string()],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(filed.starts_with("filed"), "{filed}");
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let fixed = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                title: "Spareribs met appelhout".to_string(),
                body: String::new(),
                labels: vec![],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(fixed.starts_with("revised"), "{fixed}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.entries("eten", None).unwrap().len(), 1, "one entry, not two");
        let now = lib.get(id).unwrap().unwrap();
        assert!(now.title.contains("appelhout"));
        assert!(now.body.contains("120 graden"), "a field you did not mention keeps its value");
        assert_eq!(lib.history(id).unwrap().len(), 1, "and the old version is kept");
    }

    /// THE PILE THIS REFUSES, measured the night it was written: a schema, an
    /// injury, the equipment, a measurement and a nutrition plan arrived as one
    /// entry, twice, from two different models. Prose in the tool description
    /// moved one of them and not the other.
    #[tokio::test]
    async fn a_long_body_with_no_answer_is_refused_and_says_to_split_it() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "fitness".to_string(),
                title: "Alles over mijn training".to_string(),
                body: "x".repeat(900),
                labels: vec![],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("SPLIT IT"), "the first way out is splitting: {reply}");
        assert!(reply.contains("one_thing_because"), "and the second is naming the one thing: {reply}");
    }

    /// Why: measured on the cheapest model: it read the
    /// escape hatch in the tool schema, filled it in on its FIRST call, and
    /// never saw the refusal - so the pile landed with a reason that listed
    /// four things while claiming to name one.
    #[tokio::test]
    async fn an_answer_given_before_the_question_was_asked_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "fitness".to_string(),
                title: "Bovenlichaamtraining na 8 maanden pauze".to_string(),
                body: "x".repeat(1013),
                labels: vec![],
                one_thing_because: Some(
                    "Dit is een trainingsplan met schema, gewichten, voeding en preventie".to_string(),
                ),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "the pile must stop at the question: {reply}");
    }

    /// A long entry that IS one thing goes in - the owner's own library holds a
    /// pizza dough recipe of 1478 characters, and refusing that to catch a pile
    /// would be the cure being worse.
    #[tokio::test]
    async fn a_long_body_that_names_the_one_thing_it_is_lands() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let args = || ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Pizzadeeg voor de Kamado".to_string(),
            body: "x".repeat(900),
            labels: vec![],
            one_thing_because: Some("dit is een recept voor pizzadeeg".to_string()),
            ..Default::default()
        };
        // The first call is refused even WITH the reason: answering a question
        // that was never asked is what let a five-part pile in.
        let first = srv.shelve(Parameters(args())).await;
        assert!(first.contains("REFUSED"), "the question comes first: {first}");
        let second = srv.shelve(Parameters(args())).await;
        assert!(second.starts_with("filed"), "and the same call after it lands: {second}");
    }

    /// A tick is not an answer. If four words is too much to write, the honest
    /// reading is that it was not one thing.
    #[tokio::test]
    async fn a_one_word_excuse_does_not_get_a_pile_past_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let args = || ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Van alles".to_string(),
            body: "x".repeat(900),
            labels: vec![],
            one_thing_because: Some("ja".to_string()),
            ..Default::default()
        };
        assert!(srv.shelve(Parameters(args())).await.contains("REFUSED"));
        let again = srv.shelve(Parameters(args())).await;
        assert!(again.contains("REFUSED"), "a tick is not an answer, however often it is sent: {again}");
    }

    /// The ordinary entry - and 74 of the owner's 84 are under 300 characters -
    /// is never asked anything.
    #[tokio::test]
    async fn a_normal_sized_entry_is_never_asked_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                body: "Twee uur op 120 graden met kersenhout, dan 30 minuten in folie.".to_string(),
                labels: vec!["bbq".to_string()],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("filed"), "{reply}");
    }

    /// Why: creation lives not only behind the `library`
    /// command-line binary, so an agent that asked the owner what to call a
    /// new shelf and got an answer still had no way to act on it. The
    /// refusal itself has to name the field that finishes the job, or asking
    /// is a dead end.
    #[tokio::test]
    async fn filing_onto_an_unknown_shelf_is_refused_and_names_the_field_to_answer_with() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("eten"), "the shelves that exist: {reply}");
        assert!(reply.contains("ASK the owner"), "asking beats inventing: {reply}");
        assert!(
            reply.contains("new_shelf_named_by_owner"),
            "and it has to say how to finish once he answers: {reply}"
        );

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.shelves().unwrap().len(), 1, "nothing was created by the refused attempt");
    }

    /// The way through when nothing fits: the agent asked, the owner named
    /// it, and the name he gave comes back on the next call - which now
    /// actually creates the shelf, rather than refusing a second time.
    #[tokio::test]
    async fn a_shelf_the_owner_named_himself_is_created_and_the_entry_filed_in_one_call() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                new_shelf_named_by_owner: Some("sport".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("filed"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        let shelves = lib.shelves().unwrap();
        assert!(shelves.iter().any(|s| s.name == "sport"), "{shelves:?}");
        assert_eq!(lib.entries("sport", None).unwrap().len(), 1, "and the entry landed on it");
    }

    /// The name has to be the one being filed, or the field is just a box
    /// that was ticked - the same enforcement `new_collection_named_by_owner`
    /// already gets on the code lane.
    #[tokio::test]
    async fn a_new_shelf_name_that_does_not_match_what_is_being_filed_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                new_shelf_named_by_owner: Some("hardlopen".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("have to be the same word"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.shelves().unwrap().len(), 1, "no shelf was created on a mismatch");
    }

    /// The ceiling has to hold even when the owner himself named the shelf -
    /// the whole point is that something gets merged first, not that the
    /// field is a way around the limit.
    #[tokio::test]
    async fn a_new_shelf_past_the_ceiling_is_refused_even_when_the_owner_named_it() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        let seed = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        for i in 0..::library::MAX_SHELVES {
            seed.create_shelf(&format!("plank{i}"), "").unwrap();
        }

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "nog-een".to_string(),
                title: "iets".to_string(),
                new_shelf_named_by_owner: Some("nog-een".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("ceiling"), "{reply}");
        assert_eq!(seed.shelves().unwrap().len(), ::library::MAX_SHELVES, "still at the ceiling, not past it");
    }

    /// NOTHING IS EVER DELETED, now reachable from the agent's own door: a
    /// retired entry disappears from the shelf listing and from search, and
    /// `library` still returns it whole, by number, marked retired.
    #[tokio::test]
    async fn retiring_an_entry_through_shelve_hides_it_from_listing_and_search_but_not_from_get() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let keep = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Pizzadeeg voor de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(keep.starts_with("filed"), "{keep}");

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Mislukt experiment met bier in het deeg".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(filed.starts_with("filed"), "{filed}");
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let retired = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                retire: true,
                retire_because: Some("smaakte nergens naar".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(retired.starts_with("retired"), "{retired}");

        let listing = srv
            .library(Parameters(LibraryArgs { shelf: Some("eten".to_string()), query: None, label: None, id: None }))
            .await;
        assert!(!listing.contains("Mislukt experiment"), "gone from the listing: {listing}");
        assert!(listing.contains("Pizzadeeg"), "the survivor stays: {listing}");

        let searched = srv
            .library(Parameters(LibraryArgs {
                shelf: None,
                query: Some("Mislukt experiment".to_string()),
                label: None,
                id: None,
            }))
            .await;
        assert!(!searched.contains("Mislukt experiment"), "gone from search too: {searched}");

        let whole =
            srv.library(Parameters(LibraryArgs { shelf: None, query: None, label: None, id: Some(id) })).await;
        assert!(whole.contains("Mislukt experiment"), "still readable whole by number: {whole}");
        assert!(whole.contains("retired"), "and marked as such: {whole}");
    }

    #[tokio::test]
    async fn retire_without_an_id_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                retire: true,
                retire_because: Some("omdat".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("needs an id"), "{reply}");
    }

    /// ONE THING PER CALL: retire may not smuggle a correction in beside it,
    /// or nobody could later tell whether the new wording was ever read
    /// before the entry left the shelf.
    #[tokio::test]
    async fn retire_together_with_a_body_change_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                body: "een nieuwe tekst".to_string(),
                retire: true,
                retire_because: Some("omdat".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("one thing per call"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
    }

    /// The same requirement `retract` makes on the code lane, reused here:
    /// without a reason nobody can tell a decision from an accident later.
    #[tokio::test]
    async fn retire_without_a_reason_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs { id: Some(id), shelf: "eten".to_string(), retire: true, ..Default::default() }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("reason"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
    }

    /// A verdict on something that is gone is not a verdict: the debt could
    /// be paid with the dead, which is what made the count worthless.
    #[tokio::test]
    async fn marking_a_retracted_item_is_refused_and_records_nothing() {
        let srv = server_knowing(&["eten"]);
        let mut args = blank_report("weg-hiermee");
        args.project = Some("eten".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        assert!(srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
                id: "weg-hiermee".to_string(),
                reason: "wrong from the start".to_string(),
            }))
            .await
            .starts_with("retracted"));

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-hiermee".to_string(), noise: true, place: None })).await;
        assert!(reply.contains("not live"), "{reply}");
        assert!(reply.contains("Nothing was recorded"), "{reply}");
    }

    /// The way through when nothing fits: the agent asked, the owner named it,
    /// and the name he gave comes back on the next call. Without this the
    /// refusal is a dead end - it tells the agent to ask and then has nothing
    /// for the answer.
    #[tokio::test]
    async fn a_collection_the_owner_named_himself_is_opened_on_the_next_call() {
        let srv = server_knowing(&["eten"]);
        let mut asked = blank_report("loop-1");
        asked.project = Some("hardlopen".to_string());
        asked.new_collection_named_by_owner = Some("hardlopen".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(asked)).await.starts_with("stored"));
    }

    /// The name has to be the one being written, or the field is just a box
    /// that was ticked - which is exactly the enforcement this workspace
    /// refuses to build.
    #[tokio::test]
    async fn a_name_that_does_not_match_what_is_being_written_is_still_refused() {
        let srv = server_knowing(&["eten"]);
        let mut sneaky = blank_report("loop-2");
        sneaky.project = Some("sport".to_string());
        sneaky.new_collection_named_by_owner = Some("hardlopen".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(sneaky)).await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("have to be the same word"), "{reply}");
    }

    /// Filing into a collection that EXISTS is the whole point, and stays one
    /// call. A door that made every write ask would be friction, not a gate.
    #[tokio::test]
    async fn filing_into_a_collection_that_already_exists_still_lands_in_one_call() {
        let srv = server_knowing(&["eten"]);
        let mut fits = blank_report("recept-1");
        fits.project = Some("eten".to_string());
        fits.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fits)).await.starts_with("stored"));
    }

    /// ANOTHER SPELLING OF A COLLECTION THAT EXISTS IS NOT A NEW COLLECTION
    /// ('Acme tool tracking' and 'Acme-tool-tracking' both existed): the write
    /// is refused with the spelling to use and nothing is written; the exact
    /// spelling, and a spelling the owner named himself, still land.
    #[tokio::test]
    async fn another_spelling_of_an_existing_collection_is_refused_with_the_spelling_to_use() {
        let srv = server_knowing(&["Acme-tool-tracking"]);
        let other_spelling = |named_by_owner: Option<&str>| {
            let mut other = blank_report("acme-1");
            other.project = Some("Acme tool tracking".to_string());
            other.text = "The tracker prints one label per tool.".to_string();
            other.new_collection_named_by_owner = named_by_owner.map(str::to_string);
            other
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other_spelling(None))).await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(reply.contains("another spelling of 'Acme-tool-tracking'") && reply.contains("project: 'Acme-tool-tracking'"), "{reply}");
        assert!(reply.contains("Nothing was written"), "{reply}");
        assert!(!srv.store.lock().unwrap().get_all_events().unwrap().iter().any(|e| e.entity_id == "acme-1"), "nothing was stored");

        let mut exact = blank_report("acme-2");
        exact.project = Some("Acme-tool-tracking".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(exact)).await.starts_with("stored"));

        let named = other_spelling(Some("Acme tool tracking"));
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(named)).await.starts_with("stored"), "the owner has the final word");
    }

    /// A spelling only THOR's own records use (an evaluation start) is not an
    /// existing project beside a spelling with real items: a write under it is
    /// refused with the real spelling. A project with ONLY THOR's own records
    /// and no other spelling still takes a write, as before.
    #[tokio::test]
    async fn a_spelling_only_thors_own_records_use_is_not_an_existing_project() {
        let srv = server_knowing(&["Acme tool tracking"]);
        let own = |id: &str, project: &str| {
            let item = model::item::Item {
                id: id.to_string(),
                kind: Kind::Report,
                text: "THOR's own record".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some(project.to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            let event = (id.to_string(), model::store::canonical_body(&item).unwrap());
            srv.store
                .lock()
                .unwrap()
                .append_event("s", "s", "eval-machine", thor_core::event_store::EventKind::FactCreated, &event.0, None, &event.1)
                .unwrap();
        };
        own("evaluation-start-acme-tool-tracking-7", "Acme-tool-tracking");
        let blocker = model::store::Blocker::WorkingTreeDiffers { path: "a.md".to_string() };
        own(&model::store::machine_point_id("Acme-tool-tracking", &blocker), "Acme-tool-tracking");
        own("evaluation-start-fresh-3", "Fresh");

        let mut other = blank_report("acme-3");
        other.project = Some("Acme-tool-tracking".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("another spelling of 'Acme tool tracking'"), "{reply}");

        let mut fresh = blank_report("fresh-1");
        fresh.project = Some("Fresh".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fresh)).await.starts_with("stored"));
    }

    /// The one new name this door allows: the checkout's own project key, which
    /// the owner wrote himself when he gave the repository a memory. Refusing
    /// that would mean no new project could ever record its first fact.
    #[tokio::test]
    async fn the_checkouts_own_project_key_may_still_be_used_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".thor-project"), "verse-repo\n").unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

        let mut first = blank_report("eerste-feit");
        first.project = Some("verse-repo".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(first)).await.starts_with("stored"));
    }

    /// Why: the hint must not send the owner
    /// to `install --project <name>`, back when the plain command indexed
    /// nothing without that flag. `install` now reads a checkout's code (and
    /// records it in the memory, see `ops::install::record_project_opened`)
    /// under its own resolved name whether or not `--project` is given, so
    /// the flag is no longer what opens the scope - the hint must say so.
    #[tokio::test]
    async fn the_unscoped_hint_points_at_plain_install_never_the_project_flag() {
        let dir = tempfile::tempdir().unwrap();
        // No.thor-project marker: the "checkout never opened" case the hint
        // exists for.
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

        let mut item = blank_report("first-note");
        item.project = Some("brand-new-project".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(item)).await;

        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(!reply.contains("install --project"), "the retired --project advice must be gone: {reply}");
        assert!(
            reply.contains("run from inside this repository") && reply.contains("`install"),
            "the hint must point at running install from inside the checkout instead: {reply}"
        );
        assert!(reply.contains(" --db \""), "the printed command names the store to install into (F7): {reply}");
        assert!(
            reply.contains("This folder has no memory of its own yet")
                && reply.contains("makes every later write land under that name"),
            "the rest of what the hint teaches must survive untouched: {reply}"
        );
    }

    /// The list is attached to THAT refusal only. Every other refusal stays as
    /// short as it was - a menu stapled to an unrelated complaint is noise.
    #[tokio::test]
    async fn any_other_refusal_does_not_get_the_scope_list_stapled_to_it() {
        let srv = server();
        let mut too_long = blank_report("rule-too-long");
        too_long.kind = "rule".to_string();
        too_long.project = None;
        too_long.text = "x".repeat(400);
        too_long.always = true;
        too_long.falsifier = Some("this turns out to be wrong".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(too_long)).await;

        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(!reply.contains("scopes that already exist"), "only the no-scope refusal carries the list: {reply}");
    }

    /// An empty scope says so and points back at the catalogue, rather than
    /// looking like a memory that holds nothing at all.
    #[tokio::test]
    async fn an_unknown_scope_names_itself_and_points_back_at_the_catalogue() {
        let srv = server();
        let reply = srv
            .lookup(Parameters(LookupArgs { scope: Some("bestaatniet".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("bestaatniet"), "{reply}");
        assert!(reply.contains("no arguments"), "the way back is named: {reply}");
    }

    /// Why: (GAP 1): before this server cached a loaded
    /// embedder (see `ThorMcpServer`'s own `embedder_cache` field and
    /// `serve::lookup::search_best_effort_cached`), every `lookup` call
    /// reloaded the ONNX model from disk from scratch, even on a long-lived
    /// server. This wires a (fresh, empty) vectors sidecar so `lookup` takes
    /// the SAME code path production does (`Some(path) =>
    /// search_best_effort_cached`/`search`, see the `lookup` tool's own
    /// match), then calls it twice and asserts the two answers agree - the
    /// regression guard this workspace's own convention prefers when a
    /// direct load-count is not practical to assert (see
    /// `serve/src/lookup.rs`'s `search_best_effort_cached_reuses_the_same_
    /// cache_slot_across_two_calls` for why a genuine "loaded exactly once"
    /// counter needs a real ONNX model this test suite deliberately does not
    /// ship, feature build or not).
    #[tokio::test]
    async fn two_consecutive_lookups_on_the_same_server_answer_identically() {
        let vectors_dir = tempfile::tempdir().unwrap();
        let vectors_path = vectors_dir.path().join("v.db");
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_vectors(vectors_path);
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("cache-regression-1"))).await;

        let first = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        let second = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert_eq!(first, second, "two consecutive lookups on the same server must answer identically");
        assert!(first.contains("cache-regression-1"), "{first}");
    }

    // ------------------------------------------------------ lookup: kind

    /// Why: three
    /// natural-language questions returned 8 to 9 long Reports out of every 10
    /// hits, with the short Rule that actually answered the question nowhere
    /// in the top ten - a caller had no way to say "rules and orientations
    /// only". `kind` is tolerant of an obvious plural, so this also proves
    /// "rules" (not just "rule") is accepted.
    #[tokio::test]
    async fn lookup_kind_returns_only_the_requested_kind() {
        let srv = server_knowing(&["test-project"]);
        let mut rule = base_remember("widget-rule");
        rule.text = "never ship a widget without a size chart".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));
        let mut report = blank_report("widget-report");
        report.text = "a long report about the widget rollout last quarter".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("widget".to_string()),
                key: None,
                kind: Some("rules".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("widget-rule"), "the rule must be found: {reply}");
        assert!(!reply.contains("widget-report"), "the report must be filtered out by the kind filter: {reply}");
    }

    /// `kind` narrows on top of `scope`, which narrows on top of the ranked
    /// `query` hits - all three must compose rather than only the last one
    /// given taking effect. THE FIXTURE ON PURPOSE puts the Rule in the SAME
    /// scope as the matching Report: `scope` alone would already exclude a
    /// same-scope Rule from a different lane, so proving composition (rather
    /// than just proving scope narrowing works) needs a same-scope, same-query
    /// hit of the wrong kind for `kind` to be the one thing that drops it.
    #[tokio::test]
    async fn lookup_kind_composes_with_scope_and_query() {
        let srv = server_knowing(&["boeken", "eten"]);
        let mut in_scope_report = blank_report("widget-in-boeken");
        in_scope_report.project = Some("boeken".to_string());
        in_scope_report.text = "widget assembly notes filed under boeken".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(in_scope_report)).await.starts_with("stored"));

        let mut other_scope_report = blank_report("widget-in-eten");
        other_scope_report.project = Some("eten".to_string());
        other_scope_report.text = "widget shaped cookie cutter notes filed under eten".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(other_scope_report)).await.starts_with("stored"));

        // Same scope as `in_scope_report` above, on purpose - see this test's
        // own doc comment for why that is the point.
        let mut rule = base_remember("widget-rule-in-boeken");
        rule.project = Some("boeken".to_string());
        rule.text = "never ship a widget without testing it first".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: Some("boeken".to_string()),
                query: Some("widget".to_string()),
                key: None,
                kind: Some("report".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("widget-in-boeken"), "the matching report inside the scope must survive: {reply}");
        assert!(!reply.contains("widget-in-eten"), "a report outside the scope must be dropped by scope narrowing: {reply}");
        assert!(
            !reply.contains("widget-rule-in-boeken"),
            "the same-scope rule must be dropped by the kind filter, not by scope narrowing: {reply}"
        );
    }

    /// `Kind::Lookup` is the one kind `serve::lookup::search` always filters
    /// out - asking for it here must be refused, loudly, and point at `key`
    /// (the door that actually answers one), never silently answer "no
    /// matches" as if it had searched and simply found nothing.
    #[tokio::test]
    async fn lookup_kind_of_lookup_itself_is_refused_and_points_at_key() {
        let srv = server();
        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("anything".to_string()),
                key: None,
                kind: Some("lookup".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("kind 'lookup' is never searchable"), "{reply}");
        assert!(reply.contains("'key' argument"), "the refusal must point at the 'key' argument: {reply}");
    }

    /// An unknown `kind` value is a caller mistake, not an empty result - it
    /// must be refused, naming the four kinds that do work, and it must never
    /// fall back to running the search unfiltered.
    #[tokio::test]
    async fn lookup_kind_unknown_value_is_refused_and_names_the_four_that_work() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("findable-1");
        report.text = "this findable item must never be reached because the kind argument is invalid".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("findable".to_string()),
                key: None,
                kind: Some("bogus".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("unknown 'kind' value 'bogus'"), "{reply}");
        assert!(
            reply.contains("rule") && reply.contains("orientation") && reply.contains("report") && reply.contains("chunk"),
            "the four searchable kinds must all be named: {reply}"
        );
        assert!(
            !reply.contains("findable-1"),
            "an invalid kind must search nothing at all, not fall back to an unfiltered search: {reply}"
        );
    }

    /// A thin answer must say "nothing of THIS kind", not read as though the
    /// memory holds nothing at all - the same courtesy an empty scope already
    /// gets from `an_unknown_scope_names_itself_and_points_back_at_the_catalogue`.
    #[tokio::test]
    async fn lookup_no_matches_names_the_kind_that_was_asked_for() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("gizmo".to_string()),
                key: None,
                kind: Some("rule".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("no matches for 'gizmo'"), "{reply}");
        assert!(reply.contains("Rule"), "a thin answer must name the kind that was asked for: {reply}");
    }

    /// Why: a kind-filtered search that finds nothing
    /// reads exactly like an empty memory unless it also says how many hits
    /// of OTHER kinds the very same (unfiltered) ranking found - a bare "no
    /// matches" there is a lie by omission about what the ranking actually
    /// did.
    #[tokio::test]
    async fn lookup_kind_filtered_empty_reply_names_how_many_other_kind_hits_there_were() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("gizmo".to_string()),
                key: None,
                kind: Some("rule".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("1 hit(s) of other kind(s)"), "must name how many other-kind hits the ranking found: {reply}");
    }

    /// A literal text match must never carry the "this came from meaning
    /// search" note - that note exists only to explain an ANSWER BUILT
    /// PURELY FROM SEMANTIC EXTRAS, and attaching it to a real text match
    /// would cast doubt on a hit that needs none.
    #[tokio::test]
    async fn lookup_reply_never_carries_the_meaning_only_note_when_a_literal_hit_was_found() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("gizmo".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("gizmo-1"), "{reply}");
        assert!(
            !reply.contains("no wording in the store literally matched"),
            "a literal hit must never carry the meaning-only note: {reply}"
        );
    }

    async fn lookup_reply_for(text: &str, query: &str) -> String {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = text.to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));
        srv.lookup(Parameters(LookupArgs { scope: None, query: Some(query.to_string()), key: None, kind: None, include_evaluations: None }))
            .await
    }

    /// No literal answer: the reply tells the assistant to look in the files too.
    #[tokio::test]
    async fn lookup_without_a_literal_answer_says_to_look_in_the_projects_files() {
        let hint = serve::lookup::LOOK_IN_FILES_HINT;
        // (a) no matches at all
        let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "zzzqqq").await;
        assert!(reply.contains("no matches for 'zzzqqq'"), "{reply}");
        assert!(reply.contains(hint), "{reply}");
        // (c) word stems only
        let reply = lookup_reply_for("Checking happens before the release", "checkings release").await;
        assert!(reply.contains("word stems"), "{reply}");
        assert!(reply.contains(hint), "{reply}");
        assert!(reply.len() < LOOKUP_MAX_CHARS, "the reply keeps its size limit");
        // literal hit: no line
        let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "gizmo").await;
        assert!(reply.contains("gizmo-1"), "{reply}");
        assert!(!reply.contains(hint), "a literal hit must not carry the line: {reply}");
    }

    /// The hint rides on the meaning-only note too, and stays inside the size
    /// limit even when the hits fill the budget.
    #[test]
    fn the_look_in_files_line_fits_in_the_notes_room() {
        assert!(serve::lookup::LOOK_IN_FILES_HINT.len() * 3 < LOOKUP_NOTES_ROOM);
    }

    /// The tool description tells the assistant once that no clear hit is not an answer.
    #[test]
    fn the_lookup_description_says_no_clear_hit_is_not_an_answer() {
        let tools = ThorMcpServer::tool_router().list_all();
        let tool = tools.iter().find(|t| t.name.as_ref() == "lookup").expect("lookup");
        let description = tool.description.as_deref().unwrap_or("");
        assert!(
            description.contains("A lookup with no clear hit is not an answer: check the project's own files, and say 'not found' rather than guess."),
            "{description}"
        );
    }

    fn blank_report(id: &str) -> RememberArgs {
        RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: id.to_string(),
            kind: "report".to_string(),
            text: "placeholder".to_string(),
            severity: None,
            // A scope by default, for the same reason model's own gate fixture
            // carries one: ground 21 refuses archive material that names no
            // scope, so without this every test here would be exercising that
            // ground instead of the one it is named after. The tests that mean
            // to have no scope clear it explicitly.
            project: Some("test-project".to_string()),
            tags: vec![],
            expires: Some("2027-01-01".to_string()),
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![],
            always: false,
        }
    }

    // ----------------------------------------------------------------- mark

        #[tokio::test]
    async fn mark_is_queryable_immediately_after_the_write() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound, i.e. pinned): a
        // pinned item now refuses `mark` outright (see the pinned-mark tests
        // below), so this needs a trigger-bound item to exercise what this
        // test is actually about.
        let mut args = base_remember("mark-1");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "mark-1");
        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "mark-1".to_string(), noise: false, place: None })).await;
        assert!(reply.contains("marked useful: mark-1"), "{reply}");

        let store = srv.store.lock().unwrap();
        assert!(serve::usefulness::ever_marked_useful(&store).contains("mark-1"));
    }

    // ------------------------------------------------- mark on a pinned item

    /// A PINNED NOTE IS RE-READ, NEVER CALLED NOISE. `serve::decay::
    /// DecayContext::is_stale` ignores every noise mark on an `Always`-bound
    /// item, and a noise mark would be a way to say "unpin this" without the
    /// owner. The refusal names the two honest exits (revise the text, tell the
    /// owner) and says not to unpin it oneself; nothing is written.
    #[tokio::test]
    async fn a_noise_mark_on_a_pinned_item_is_refused_and_writes_nothing() {
        let srv = server();
        // base_remember is Always-bound by default (see the pin/unpin tests above).
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-1"))).await;
        fired_once(&srv, "pinned-mark-1");

        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-1".to_string(), noise: true, place: None }))
            .await;
        assert!(reply.starts_with("pinned:"), "{reply}");
        assert!(reply.contains("pinned-mark-1"), "{reply}");
        assert!(reply.contains("mcp__thor__revise"), "must point at correcting the text: {reply}");
        assert!(reply.contains("tell the owner") && reply.contains("do not unpin it yourself"), "must not suggest an unpin: {reply}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("pinned-mark-1").unwrap();
        assert!(
            events.iter().all(|e| e.kind != thor_core::event_store::EventKind::ItemMarkedNoise),
            "a pinned item must receive no noise event at all: {events:?}"
        );
    }

    /// THE RE-READ ANSWER: a useful mark on a pinned note says it is still right
    /// and still needed at every start. It is recorded, and the note stays pinned.
    #[tokio::test]
    async fn a_useful_mark_on_a_pinned_item_is_recorded_and_leaves_it_pinned() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-3"))).await;
        fired_once(&srv, "pinned-mark-3");

        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-3".to_string(), noise: false, place: None }))
            .await;
        assert!(reply.contains("marked useful: pinned-mark-3"), "{reply}");
        assert!(reply.contains("stays pinned"), "{reply}");
        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("pinned-mark-3").unwrap();
        assert!(events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful), "{events:?}");
        let item = model::store::show(&store, "pinned-mark-3").unwrap();
        assert!(item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)), "a mark never unpins");
    }

    /// THE OTHER HALF: a trigger-bound item is unaffected by the refusal
    /// above - `mark` still writes exactly as it always has.
    #[tokio::test]
    async fn marking_a_trigger_bound_item_still_writes() {
        let srv = server();
        let mut args = base_remember("trigger-mark-1");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "trigger-mark-1");

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "trigger-mark-1".to_string(), noise: false, place: None })).await;
        assert!(reply.contains("marked useful: trigger-mark-1"), "{reply}");
    }

    /// THE REPEAT MAP MUST STAY UNTOUCHED by the pinned branch specifically:
    /// a second noise call reaches the SAME pinned refusal again, never
    /// "already judged this session" - proving the first call never wrote into
    /// `mark_history`.
    #[tokio::test]
    async fn refusing_noise_on_a_pinned_item_twice_never_reads_as_a_repeat() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-2"))).await;
        fired_once(&srv, "pinned-mark-2");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
        assert!(first.starts_with("pinned:"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
        assert!(second.starts_with("pinned:"), "the repeat map must not have recorded the first call: {second}");
        assert!(!second.contains("already judged"), "{second}");
    }

    // ------------------------------------------------------ noise per place

    fn fired_here_at(srv: &ThorMcpServer, id: &str, trigger: &str) {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            NO_SESSION,
            "l",
            "hook",
            "2026-11-20T00:00:00Z",
            &[id.to_string()],
            Some(trigger),
        );
    }

    /// The mark takes the place from where the item last fired in the marking
    /// session, says so, and two such marks silence it at that place only.
    #[tokio::test]
    async fn a_noise_mark_takes_the_place_the_item_last_fired_at_in_this_session() {
        let db = tempfile::tempdir().unwrap();
        let db_path = db.path().join("t.db");
        {
            // Seeded through the owner's own path: filing into a collection
            // nobody has named is refused at the agent door on purpose.
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        let mut args = base_remember("placed-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![
            TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() },
            TargetArg { kind: "path".to_string(), value: "src/quiet.rs".to_string() },
        ];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(!stored.to_lowercase().contains("refus"), "{stored}");
        fired_here_at(&srv, "placed-1", "src/noisy.rs");

        let first = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
            .await;
        assert!(first.contains("marked noise: placed-1 at path:src/noisy.rs"), "{first}");
        assert!(first.contains("one more noise mark for path:src/noisy.rs silences it there"), "{first}");

        // A second SESSION (fresh server, same store) marks it at the same place.
        let second_session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        let second = second_session
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
            .await;
        assert!(second.contains("no longer shown for path:src/noisy.rs"), "{second}");

        let store = EventStore::new(&db_path).unwrap();
        let decay = serve::decay::DecayContext::load(&store);
        let item = model::store::show(&store, "placed-1").unwrap();
        let touching = |path: &str| {
            let mut input = serve::input::ServeInput::default();
            input.add_file(path);
            input
        };
        assert!(decay.is_stale_at(&item, &touching("src/noisy.rs")), "silenced at the place it was marked at");
        assert!(!decay.is_stale_at(&item, &touching("src/quiet.rs")), "still served at its other place");
        assert!(!decay.is_stale(&item));
    }

    /// An item that fired nowhere this session records no place: the mark counts
    /// for everywhere, exactly as before, and the reply says how to name one.
    #[tokio::test]
    async fn a_noise_mark_with_no_place_to_name_counts_for_everywhere() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("placeless-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "placeless-1"); // fired in session "s", not this one
        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placeless-1".to_string(), noise: true, place: None }))
            .await;
        assert!(reply.contains("marked noise: placeless-1 (no place of its own"), "{reply}");
        assert!(reply.contains("place:"), "{reply}");
    }

    /// A place the marker names must be one of the item's own; a stranger is refused.
    #[tokio::test]
    async fn a_named_place_must_be_one_of_the_items_own() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("named-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "named-1");
        let refused = srv
            .mark(
                Meta::new(),
                RawArgs::default(),
                Parameters(MarkArgs { id: "named-1".to_string(), noise: true, place: Some("src/elsewhere.rs".to_string()) }),
            )
            .await;
        assert!(refused.contains("not one of the places") && refused.contains("path:src/noisy.rs"), "{refused}");
        let ok = srv
            .mark(
                Meta::new(),
                RawArgs::default(),
                Parameters(MarkArgs { id: "named-1".to_string(), noise: false, place: Some("src\\noisy.rs".to_string()) }),
            )
            .await;
        assert!(ok.contains("marked useful: named-1 at path:src/noisy.rs"), "{ok}");
    }

    /// The noise side, end to end through the tool: two judgements take an
    /// item off the injection surfaces while leaving it in lookup. This is the
    /// only signal that retires anything - see `serve::decay` for the day a
    /// serving count was measured to be the wrong one.
    ///
    /// TWO SEPARATE SERVER INSTANCES ON PURPOSE, sharing one on-disk store -
    /// standing in for two different Claude Code sessions, which is the real
    /// shape a decaying item's history takes (`serve::decay`'s own doc
    /// comment: the owner's 182 real noise judgements accumulated across many
    /// sessions, not one). Reusing the SAME instance for both marks would
    /// test the wrong thing now: one session giving the identical verdict
    /// twice is exactly the accident `mark`'s own per-process dedup exists to
    /// catch (see `a_repeated_identical_verdict_this_session_writes_nothing_
    /// and_says_so` above), and would no longer write a second event at all.
    #[tokio::test]
    async fn two_noise_judgements_retire_an_item_but_leave_it_findable() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("decay.db");
        {
            // Seeded through the owner's own path, same as `server_knowing`:
            // filing into a collection nobody has named is refused at the
            // agent door on purpose, so the fixture opens it directly.
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        // A TARGET-bound rule on purpose: an Always-bound one is exempt from
        // decay by design (a pin is the owner's own standing choice), so
        // using the pinned fixture here would assert against the exemption
        // rather than against the noise signal.
        let mut args = base_remember("noisy-1");
        args.always = false;
        args.project = Some("some-project".to_string()); // see the note in the pin test
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "noisy-1");
        for _ in 0..serve::decay::NOISE_MARKS_BEFORE_STALE {
            // A fresh server per verdict: a different SESSION judging the
            // same item once, never the same session asked twice.
            let session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
            let reply = session.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "noisy-1".to_string(), noise: true, place: None })).await;
            assert!(reply.contains("marked noise"), "{reply}");
        }
        {
            let store = EventStore::new(&db_path).unwrap();
            let decay = serve::decay::DecayContext::load(&store);
            let item = model::store::show(&store, "noisy-1").unwrap();
            assert!(
                decay.is_stale(&item),
                "two judgements from different sessions must retire it from the injection surfaces"
            );
        }
        let found = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("noisy-1".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(found.contains("noisy-1"), "and it must stay findable via lookup: {found}");
    }

    /// Why: Measured: a verdict replayed from a stale
    /// debt list repeated an identical noise verdict already given earlier in
    /// the same session, and the item was retired by an accident of
    /// bookkeeping - two noise marks with no mark of usefulness between them
    /// retire an item from every injection surface, and the first one had
    /// already fired. The store cannot see this itself: every write through
    /// this in-process server carries no session hint, so the session id "mcp", so only
    /// the process asking a second time can know it already asked once.
    #[tokio::test]
    async fn a_repeated_identical_verdict_this_session_writes_nothing_and_says_so() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        let mut args = base_remember("repeat-noise");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "repeat-noise");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");
        // No `_meta` here, so the writer's own check already knows this call is a side door.
        assert!(first.contains("will NOT count") && first.contains("no toolUseId") && first.contains("mark tool yourself"), "{first}");
        assert!(!first.contains("is the one that counts"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
        assert!(second.contains("already judged noise this session"), "{second}");
        assert!(second.contains("event seq"), "the earlier verdict's own seq must be named: {second}");
        assert!(second.contains("not counted again"), "{second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("repeat-noise").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 1, "the repeat must not have written a second noise event");
    }

    /// A revise that changes what a rule says sets this session's earlier
    /// verdict on it aside: the revise reply says so, and the verdict can be
    /// given again.
    #[tokio::test]
    async fn a_revise_after_a_mark_says_the_verdict_is_set_aside_and_a_new_mark_is_accepted() {
        let srv = server();
        let mut args = base_remember("revised-after-mark");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "revised-after-mark-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "revised-after-mark");
        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
        assert!(first.contains("marked useful"), "{first}");

        let revised = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "revised-after-mark".to_string(),
                append: Some(" and a little more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(revised.starts_with("revised"), "{revised}");
        assert!(revised.contains("set aside") && revised.contains("give it again with mark"), "{revised}");

        let again = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
        assert!(again.contains("marked useful") && again.contains("SET ASIDE"), "{again}");
        assert!(!again.contains("not counted again"), "{again}");
    }

    /// The reply to a verdict only promises what is true: a side door is told
    /// it will not count; a call seen or not yet on disk is told the end-of-turn
    /// check still has to confirm it.
    #[test]
    fn the_mark_reply_promises_only_what_the_writers_own_check_shows() {
        let att = |inflight: &str, why: Option<&str>| model::store::Att {
            tool_use_id: None,
            args_sha256: String::new(),
            session_hint: None,
            inflight: Some(inflight.to_string()),
            side_door: why.map(str::to_string),
            unpin: None,
        };
        let door = verdict_standing(&att(model::store::INFLIGHT_SIDE_DOOR, Some("two different calls under one id")));
        assert!(door.contains("will NOT count") && door.contains("two different calls under one id"), "{door}");
        assert!(door.contains("THOR mark tool yourself"), "{door}");
        for inflight in [model::store::INFLIGHT_SEEN, model::store::INFLIGHT_UNSEEN] {
            let open = verdict_standing(&att(inflight, None));
            assert!(open.contains("end-of-turn check still has to confirm") && !open.contains("NOT"), "{open}");
        }
    }

    /// A verdict the Stop set aside counts for nothing, so giving it again is
    /// not a repeat: it is written again and the reply says why.
    #[tokio::test]
    async fn a_verdict_that_was_set_aside_can_be_given_again_and_the_reply_says_why() {
        let srv = server();
        let mut args = base_remember("set-aside-noise");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "set-aside-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "set-aside-noise");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");
        let seq: i64 = first.rsplit("event seq ").next().unwrap().trim_end_matches(')').parse().unwrap();

        {
            let mut store = srv.store.lock().unwrap();
            // A fixture event written raw: a test holds no THOR actor token.
            let body = serde_json::json!({
                "event_seq": seq,
                "attested": false,
                "session": "mcp",
                "agent_id": null,
                "why": "not an attested THOR call: two different calls under one id",
            })
            .to_string();
            store
                .append_event(
                    "mcp",
                    "mcp",
                    model::store::ATTESTER_ACTOR,
                    thor_core::event_store::EventKind::GateStoodAside,
                    "set-aside-noise",
                    None,
                    &body,
                )
                .unwrap();
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(second.contains("marked noise"), "a set-aside verdict is givable again: {second}");
        assert!(second.contains("SET ASIDE") && second.contains("two different calls under one id"), "{second}");
        assert!(!second.contains("not counted again"), "{second}");

        let third = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(third.contains("not counted again"), "the fresh verdict is a normal one again: {third}");
    }

    /// Why: (Printer-stuff eval 1):
    /// six items judged earlier in a long session fired 40+ more times,
    /// doctor listed them as owed again, the second `mark` was refused, and
    /// the project's debt stayed at 10 with no way to pay it down in that
    /// same session. `serve::usefulness::JUDGEMENT_DEBT_AFTER` (40) sessions
    /// served the item since the earlier verdict's own event seq (once per
    /// session) is enough to write the verdict again, with a reply
    /// that says why.
    #[tokio::test]
    async fn a_repeated_identical_verdict_is_written_again_once_it_fired_enough_more_times() {
        let srv = server();
        let mut args = base_remember("owed-again");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "owed-again-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "owed-again");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");

        {
            let mut store = srv.store.lock().unwrap();
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["owed-again".to_string()]);
            }
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
        assert!(
            second.starts_with("judged noise again: it fired"),
            "must open with the owed-again note, before the normal reply text: {second}"
        );
        assert!(
            second.contains(&format!("it fired in {} more sessions since this session's earlier verdict", serve::usefulness::JUDGEMENT_DEBT_AFTER)),
            "{second}"
        );
        assert!(second.contains("event seq"), "must name the earlier verdict's own seq: {second}");
        assert!(second.contains("marked noise"), "the normal reply text must still follow: {second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("owed-again").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 2, "owed again means written again: a second noise event must land");
    }

    /// THE BOUNDARY: one firing short of `JUDGEMENT_DEBT_AFTER` still refuses
    /// exactly as before - "40 more times" has to mean AT LEAST 40, not
    /// merely more than zero.
    #[tokio::test]
    async fn a_repeated_identical_verdict_one_short_of_the_threshold_still_refuses() {
        let srv = server();
        let mut args = base_remember("not-owed-again");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "not-owed-again-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "not-owed-again");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");

        {
            let mut store = srv.store.lock().unwrap();
            for i in 0..(serve::usefulness::JUDGEMENT_DEBT_AFTER - 1) {
                serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["not-owed-again".to_string()]);
            }
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
        assert!(second.contains("already judged noise this session"), "{second}");
        assert!(second.contains("not counted again"), "{second}");
        assert!(!second.starts_with("judged noise again"), "one short of the threshold is not owed again: {second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("not-owed-again").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 1, "one short of the threshold must not write a second noise event");
    }

    /// The other half: a DIFFERENT verdict this session is written exactly as
    /// it always was, and the reply names the one it supersedes so a reader
    /// is never left wondering which of two judgements this session actually
    /// made stands in history.
    #[tokio::test]
    async fn a_different_verdict_this_session_is_written_and_names_the_earlier_one() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        let mut args = base_remember("change-of-mind");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "change-of-mind");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: false, place: None })).await;
        assert!(first.contains("marked useful"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: true, place: None })).await;
        assert!(second.contains("marked noise"), "a different verdict must still be written: {second}");
        assert!(second.contains("this session's earlier useful"), "{second}");
        assert!(second.contains("event seq"), "{second}");
        assert!(
            second.contains("the later verdict is the one that stands"),
            "{second}"
        );

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("change-of-mind").unwrap();
        let useful_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful).count();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!((useful_events, noise_events), (1, 1), "both verdicts must be in history, neither swallowed");
    }

    /// The map is per PROCESS, never persisted and never shared - a fresh
    /// `ThorMcpServer` (standing in for a fresh Claude Code session, which is
    /// what a real process boundary here actually is) has no memory of a
    /// verdict a different instance wrote, even for the identical id, and
    /// writes again exactly as a genuinely first judgement would.
    #[tokio::test]
    async fn a_fresh_server_instance_has_no_memory_of_another_ones_verdicts() {
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        fn trigger_bound(id: &str) -> RememberArgs {
            let mut args = base_remember(id);
            args.always = false;
            args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
            args
        }

        let srv1 = server();
        srv1.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
        fired_once(&srv1, "fresh-process-1");
        let on_first = srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(on_first.contains("marked useful"), "{on_first}");
        let repeat_same_instance =
            srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(repeat_same_instance.contains("already judged"), "{repeat_same_instance}");

        let srv2 = server();
        srv2.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
        fired_once(&srv2, "fresh-process-1");
        let on_fresh_instance =
            srv2.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(
            on_fresh_instance.contains("marked useful"),
            "a fresh process must write again, not remember another instance's verdict: {on_fresh_instance}"
        );
        assert!(!on_fresh_instance.contains("already judged"), "{on_fresh_instance}");
    }

    // --------------------------------------------------------------- status

    #[tokio::test]
    async fn status_counts_every_kind_including_zero() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("status-1"))).await;
        let reply = srv.status().await;
        assert!(reply.contains("Rule: 1"), "{reply}");
        assert!(reply.contains("Report: 0"), "a kind with nothing declared must still show 0: {reply}");
        assert!(reply.contains("fireable total (Rule + Orientation): 1"), "{reply}");
        assert!(reply.contains("declared, never fired: 1"), "{reply}");
    }

    /// Why: a pasted `status` reply carried no build
    /// number at all, so a bug report could not say which THOR was running
    /// except by build log or git tag. Fails if the version line is
    /// reverted: the reply would then start directly with the first kind's
    /// count line instead of naming a build at all.
    #[tokio::test]
    async fn status_reply_starts_with_the_thor_version_line() {
        let srv = server();
        let reply = srv.status().await;
        assert!(
            reply.starts_with(&format!("THOR {}\n", env!("CARGO_PKG_VERSION"))),
            "expected the version line first, got: {reply}"
        );
    }

    // ------------------------------------------------------- input validation

    #[tokio::test]
    async fn an_unknown_kind_is_refused_by_name_not_a_panic() {
        let srv = server();
        let mut args = base_remember("bad-kind-1");
        args.kind = "bogus".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("bogus"), "{reply}");
        assert!(reply.contains("rule"), "expects the valid list to be named: {reply}");
    }

    // ---- Replica capture and replay -------------------------------------
    //
    // The half of the round trip that lives in this crate: a write arriving
    // at a replica is captured instead of applied, and the authority replays
    // that capture into its own log. The HTTP hop between the two halves is
    // proven separately in ops::transport.

    fn replica(inbox: &std::path::Path) -> ThorMcpServer {
        ThorMcpServer::new(EventStore::in_memory().unwrap()).with_capture_inbox(inbox.to_path_buf())
    }

    /// Why: a replica appending a remembered fact to its
    /// own log. Its chain would stop being a prefix of the authority's, and
    /// the very next shipment would be refused as a fork - with no way back
    /// except rebuilding the replica from scratch.
    #[tokio::test]
    async fn a_write_at_a_replica_is_queued_and_never_touches_its_own_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let srv = replica(&path);

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("from-the-road"))).await;
        assert!(reply.starts_with("queued for the main machine"), "{reply}");

        let stored = srv.get(Parameters(GetArgs { id: "from-the-road".to_string(), fired: None })).await;
        assert!(
            !stored.contains("\"id\""),
            "the replica must NOT hold the item - it was queued, not written: {stored}"
        );

        let queued = inbox::read_all(&path).unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].tool, "remember");
        assert_eq!(queued[0].args["id"], "from-the-road");
    }

    /// The round trip that matters: what the replica captured becomes a real
    /// item at the authority, identical to one written there directly.
    #[tokio::test]
    async fn a_captured_write_replays_into_the_authority_as_a_normal_item() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        replica(&path).remember(Meta::new(), RawArgs::default(), Parameters(base_remember("captured-then-real"))).await;

        let authority = server();
        let op = &inbox::read_all(&path).unwrap()[0];
        match authority.apply_captured(op).await {
            CapturedOutcome::Applied(text) => assert!(text.contains("stored 'captured-then-real'"), "{text}"),
            CapturedOutcome::NotApplied(text) => panic!("a valid capture must apply: {text}"),
        }

        let get_reply = authority.get(Parameters(GetArgs { id: "captured-then-real".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).expect(&get_reply);
        assert_eq!(item.id, "captured-then-real");
        assert_eq!(item.kind, ItemKind::Rule);
    }

    /// Why: the gate being skipped on the way in through
    /// the back door. (F13) a replica judges every ground it can
    /// on the spot - so the rule with no falsifier is refused right there and
    /// never queued - and a capture that still arrives with a problem (from
    /// an older replica) is refused at the drain with its reason kept.
    #[tokio::test]
    async fn a_capture_the_gate_refuses_is_reported_with_its_reason_not_swallowed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let mut bad = base_remember("no-falsifier-here");
        bad.falsifier = None;
        let on_the_spot = replica(&path).remember(Meta::new(), RawArgs::default(), Parameters(bad)).await;
        assert!(on_the_spot.starts_with("REFUSED") && on_the_spot.contains("falsifier"), "{on_the_spot}");
        assert!(!path.exists(), "a write refused on the spot is never queued");

        let mut bad = base_remember("no-falsifier-here");
        bad.falsifier = None;
        let op = InboxOp::new("remember", serde_json::to_value(&bad).unwrap());
        let authority = server();
        match authority.apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("the gate must refuse a rule with no falsifier: {t}"),
            CapturedOutcome::NotApplied(text) => {
                assert!(text.to_lowercase().contains("falsifier"), "the refusal must name what was wrong: {text}");
            }
        }
    }
    /// A capture from a newer replica must not be silently dropped, and must
    /// not look like it applied either.
    #[tokio::test]
    async fn a_tool_this_build_does_not_know_is_reported_not_ignored() {
        let op = InboxOp::new("teleport", serde_json::json!({ "id": "x" }));
        match server().apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("an unknown tool must never count as applied: {t}"),
            CapturedOutcome::NotApplied(text) => assert!(text.contains("teleport"), "{text}"),
        }
    }

    // ---- The neighbourhood toll, through the door the agent uses ---------
    //
    // `model::store` has nine tests for the toll itself. What none of those
    // can reach is the WIRING: a root resolved at startup, carried on the
    // server, handed to `declare_in` on every remember. That chain is
    // exactly where this project has been bitten before - a mechanism that
    // works perfectly while nothing calls it - so it gets its own test at
    // the surface an agent actually touches.

    fn anchored_args(id: &str) -> RememberArgs {
        let mut a = base_remember(id);
        a.kind = "orientation".to_string();
        a.severity = None;
        a.always = false;
        a.targets = vec![TargetArg { kind: "path".to_string(), value: "noted.md".to_string() }];
        a.text = format!("something worth knowing about {id}");
        a
    }

    /// Why: the toll existing in the model crate and
    /// never once firing for the agent, because the root never made it from
    /// the process to the write. Silent, and indistinguishable from a store
    /// that simply has no rot in it. The stale fact is written straight into
    /// the log (the trial refuses a false check at the write).
    #[tokio::test]
    async fn the_toll_reaches_the_agents_own_remember() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("noted.md"), "rewritten, and it says nothing of the sort\n").unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());
        seed_raw(&srv, &stale_neighbour("goes-stale"));

        // Now anything else on that same target is refused, by name.
        let refusal = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
        assert!(refusal.starts_with("REFUSED"), "the toll must fire through this door: {refusal}");
        assert!(refusal.contains("goes-stale"), "and name what to settle: {refusal}");

        let missing = srv.get(Parameters(GetArgs { id: "the-next-one".to_string(), fired: None })).await;
        assert!(!missing.contains("\"id\""), "nothing may be written when the toll refuses: {missing}");
    }

    /// A fact on noted.md whose own proof comes out false in a root where
    /// noted.md was rewritten.
    fn stale_neighbour(id: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Orientation,
            text: format!("something worth knowing about {id}: it says 'the old name'"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "noted.md".to_string() }],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
            check: Some(Check::Contains { path: "noted.md".to_string(), literal: "the old name".to_string() }),
        }
    }
    /// The same call from a server that was never told where the code is
    /// must go straight through. Every session outside a checkout depends on
    /// that, and a toll firing there would make this memory unwritable from
    /// anywhere but one directory. The stale neighbour is written straight
    /// into the log: a check that is false is never written
    /// through remember at all.
    #[tokio::test]
    async fn a_server_with_no_root_never_tolls_the_agent() {
        let srv = server();
        seed_raw(&srv, &stale_neighbour("goes-stale"));
        let second = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
        assert!(second.starts_with("stored "), "with no root there is nothing to check: {second}");
    }
    /// Why: a connector that comes up healthy, logs
    /// nothing, and answers every real request with 403 because its Host
    /// allow-list defaults to loopback. Deployed to a NAS and
    /// found only by calling it from another machine - which is exactly the
    /// class of failure this project keeps saying it will not ship.
    #[test]
    fn a_remote_bind_without_an_allowed_host_refuses_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        thor_core::event_store::EventStore::new(&db).unwrap();
        let err = run_http(&db, "0.0.0.0:5557", None, Some(dir.path().join("inbox.jsonl")), vec![])
            .expect_err("a bind beyond loopback with no allowed host must not start");
        let msg = err.to_string();
        assert!(msg.contains("403"), "the message must name what would go wrong: {msg}");
        assert!(msg.contains("--allowed-host"), "and how to fix it: {msg}");
    }

    #[test]
    fn loopback_binds_are_recognised_and_anything_else_is_remote() {
        for local in ["127.0.0.1:5557", "localhost:5557", "[::1]:5557", "127.0.0.1"] {
            assert!(is_loopback_bind(local), "{local} is local");
        }
        for remote in ["0.0.0.0:5557", "10.0.0.50:5557", "nas:5557"] {
            assert!(!is_loopback_bind(remote), "{remote} reaches beyond this machine");
        }
    }

    /// Why: pointing the drain at a replica by mistake.
    /// Replaying there would re-queue every capture into the file it came
    /// from, forever, while reporting progress.
    #[tokio::test]
    async fn replaying_into_a_replica_is_refused_rather_than_re_queued() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let srv = replica(&path);
        let op = InboxOp::new("remember", serde_json::json!({ "id": "x", "kind": "rule", "text": "t" }));
        match srv.apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("a replica must not replay: {t}"),
            CapturedOutcome::NotApplied(text) => assert!(text.contains("divert mode"), "{text}"),
        }
        assert!(!path.exists(), "the refused replay must not have queued anything");
    }

    // ----------------------------------------------------- tool annotations

    /// Why: on the public directory's
    /// scoring of this server: every one of the sixteen tools scored "No
    /// annotations are provided, so the description carries the full
    /// transparency burden" - none had a title, readOnlyHint, destructiveHint,
    /// idempotentHint or openWorldHint at all. Clients use readOnlyHint in
    /// particular to treat a read-only tool more lightly, so this reads
    /// through `ToolRouter::list_all` - the exact call `#[tool_handler]`'s
    /// generated `list_tools` makes (`tools: #router.list_all()`, see
    /// rmcp-macros' `tool_handler.rs`) - never a text scrape of this file, so
    /// a tool whose `#[tool(...)]` attribute forgets `annotations(...)` fails
    /// HERE, on the same path a real `tools/list` answers from.
    ///
    /// Table-driven on purpose: a seventeenth tool added without a row here
    /// fails on the length check below before its missing annotations could
    /// even be read, and a row naming a tool the router does not have fails
    /// just as loudly the other way.
    #[test]
    fn every_tool_carries_its_five_annotation_hints_and_a_title() {
        // name, read_only_hint, destructive_hint, idempotent_hint, open_world_hint
        const EXPECTED: &[(&str, bool, bool, bool, bool)] = &[
            ("get", true, false, true, false),
            ("history", true, false, true, false),
            ("lookup", true, false, true, false),
            ("status", true, false, true, false),
            ("search_code", true, false, true, false),
            ("where_used", true, false, true, false),
            ("outline", true, false, true, false),
            ("library", true, false, true, false),
            ("remember", false, false, false, false),
            ("revise", false, false, false, false),
            ("retract", false, true, true, false),
            ("resolve", false, true, true, false),
            ("pin", false, false, true, false),
            ("unpin", false, false, true, false),
            ("mark", false, false, false, false),
            ("shelve", false, false, false, false),
        ];

        let tools = ThorMcpServer::tool_router().list_all();
        assert_eq!(
            tools.len(),
            EXPECTED.len(),
            "the router lists {} tools but this table expects {} - a tool added or removed without \
             updating this table is exactly the drift this test exists to catch",
            tools.len(),
            EXPECTED.len()
        );

        for &(name, read_only, destructive, idempotent, open_world) in EXPECTED {
            let tool = tools
                .iter()
                .find(|t| t.name.as_ref() == name)
                .unwrap_or_else(|| panic!("'{name}' is in this table but the router does not list it"));
            let annotations = tool.annotations.as_ref().unwrap_or_else(|| {
                panic!("'{name}' has no annotations at all - every tool needs a title and all five hints")
            });
            assert!(
                matches!(annotations.title.as_deref(), Some(t) if !t.trim().is_empty()),
                "'{name}' must carry a non-empty human title"
            );
            assert_eq!(annotations.read_only_hint, Some(read_only), "'{name}' readOnlyHint");
            assert_eq!(annotations.destructive_hint, Some(destructive), "'{name}' destructiveHint");
            assert_eq!(annotations.idempotent_hint, Some(idempotent), "'{name}' idempotentHint");
            assert_eq!(annotations.open_world_hint, Some(open_world), "'{name}' openWorldHint");
        }
    }

    // ------------------------------------------------------- server identity

    /// Why: `ServerInfo::new` alone falls back to rmcp's
    /// own `Implementation::from_build_env`, which names the SDK build
    /// (verified against rmcp 1.8.0's own source), never a way to tell which
    /// THOR build answered. Fails if `get_info`'s `.with_server_info(...)`
    /// call is reverted: the name would read back "rmcp" (from
    /// `CARGO_CRATE_NAME`) and the version rmcp's own crate version, neither
    /// of which is "thor" or this crate's own `CARGO_PKG_VERSION`.
    #[test]
    fn server_info_names_thor_and_this_crates_own_version() {
        let srv = server();
        let info = srv.get_info();
        assert_eq!(info.server_info.name, "thor");
        assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
    }

    // ------------------------------------- the real-call note at the write gate

    /// A Bash call of the record of real calls (`serve::corpus`), `days_ago`
    /// days back, in a folder of the fixture.
    fn real_bash_call(id: &str, command: &str, days_ago: i64, cwd: &std::path::Path) -> serve::corpus::CallRow {
        serve::corpus::CallRow {
            k: "c".into(),
            id: id.into(),
            t: serve::time::now_unix() - days_ago * 86_400,
            s: "sess0001".into(),
            a: false,
            tool: "Bash".into(),
            cwd: cwd.to_string_lossy().to_string(),
            p: None,
            d: None,
            input: serde_json::json!({"command": command}),
            r: vec![],
            oth: false,
            ok: Some(true),
            h: true,
            cut: false,
            b: String::new(),
        }
    }

    fn a_forbid_acme_wipe_rule(id: &str) -> RememberArgs {
        RememberArgs {
            id: id.to_string(),
            kind: "rule".to_string(),
            text: "Never run acme-tool with --wipe: it erases the demo volume.".to_string(),
            severity: Some("costly".to_string()),
            tags: vec![],
            falsifier: Some("an acme-tool wipe of the demo volume turns out to be harmless".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_literals: vec!["--wipe".to_string()],
            check_exempt: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "acme-tool".to_string() }],
            always: false,
            ..base_remember(id)
        }
    }

    /// The owner's standard: a rule is tried against what really
    /// happened. At write time the reply says how many real calls of the last
    /// 30 days the new rule would have refused, with up to three, and never
    /// refuses for it.
    #[tokio::test]
    async fn a_remember_of_a_rule_that_can_refuse_says_how_many_real_calls_it_would_have_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());
        let rows = [
            real_bash_call("toolu_1", "acme-tool --wipe cache", 3, dir.path()),
            real_bash_call("toolu_2", "acme-tool --wipe all", 2, dir.path()),
            real_bash_call("toolu_3", "acme-tool list", 2, dir.path()),
            real_bash_call("toolu_4", "ls", 1, dir.path()),
        ];
        let text: String = rows.iter().map(|r| format!("{}\n", serde_json::to_string(r).unwrap())).collect();
        std::fs::write(serve::corpus::calls_path(&db), text).unwrap();

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
        assert!(reply.starts_with("stored "), "informing never refuses: {reply}");
        assert!(
            reply.contains("note: real calls: this rule would refuse 2 of 4 real calls in the last 30 days (2 of them ran fine when they were made)"),
            "{reply}"
        );
        assert_eq!(reply.matches("\n    e.g. ").count(), 2, "{reply}");
        assert!(reply.contains("acme-tool --wipe cache") && reply.contains("acme-tool --wipe all"), "{reply}");

        // A fact that is not a rule with a check says nothing of the kind.
        let plain = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("plain-note", "acme-tool"))).await;
        assert!(plain.starts_with("stored ") && !plain.contains("real calls:"), "{plain}");
    }

    #[tokio::test]
    async fn a_store_with_no_record_of_real_calls_gets_no_note_and_is_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::new(&dir.path().join("thor.db")).unwrap());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
        assert!(reply.starts_with("stored ") && !reply.contains("real calls:"), "{reply}");
    }

    // ------------------------------------------------ the owner's rule for unpinning

    const STALE_BECAUSE: &str = "proven out of date: the thing it describes was removed and nothing replaces it";

    /// A file-backed server (so a hook record can be read back), the memory
    /// knowing 'some-project', its root a throwaway folder.
    fn unpin_fixture() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("t.db");
        {
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_root(dir.path().to_path_buf());
        (dir, db_path, srv)
    }

    #[tokio::test]
    async fn remember_of_a_report_with_a_decision_still_writes_and_replies_with_the_proposal() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = blank_report("mobile-vikings-notes");
        args.project = Some("some-project".to_string());
        args.text = "Mobile Vikings sends one invoice a month. From now on the invoice is paid by hand.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored 'mobile-vikings-notes'"), "{reply}");
        assert!(reply.contains("[THOR] This Report holds 1 sentence(s)"), "{reply}");
        assert!(reply.contains("From now on the invoice is paid by hand."), "{reply}");
        assert!(reply.contains("project:\"some-project\""), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "mobile-vikings-notes").is_ok());
    }

    #[tokio::test]
    async fn remember_of_a_rule_gets_no_proposal() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("pay-by-hand");
        args.text = "From now on never force-push to main".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored 'pay-by-hand'"), "{reply}");
        assert!(!reply.contains("[THOR] This Report"), "{reply}");
    }

    /// A serving dated `at`, so the writes after it are dated the same.
    fn dated_serving(srv: &ThorMcpServer, at: &str) {
        let body = format!("{{\"served_at\":\"{at}\"}}");
        srv.store.lock().unwrap().append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "some-other-note", None, &body).unwrap();
    }

    /// A pinned note with a target binding left over, written on `date`.
    async fn pinned_note(srv: &ThorMcpServer, id: &str, date: &str) {
        dated_serving(srv, date);
        let mut args = base_remember(id);
        // Two notes of one memory must not read as copies of each other.
        args.text = match id {
            "gate-new" => "Quote the invoice number in every payment reminder you draft.".to_string(),
            "gate-old" => "Printer firmware updates wait until the weekend, never mid-job.".to_string(),
            "gate-old2" => "Tomato seedlings go outside only after the last frost.".to_string(),
            "ask-a" => "Release notes list the user-visible changes, newest first.".to_string(),
            "ask-b" => "Backups of the photo library run over the wired network only.".to_string(),
            "fold-a" => "Sunday dinners start at six, with the long table set for eight.".to_string(),
            "fold-b" => "The ferry to the island leaves at nine and returns before dusk.".to_string(),
            "fold-c" => "Winter tyres go on in November and come off again at Easter.".to_string(),
            "fold-bb" => "The mountain hut books out three months ahead in summer.".to_string(),
            "mistake" => "Compost goes behind the shed, never next to the vegetable beds.".to_string(),
            "keep-pin" => "Receipts for the accountant are scanned on the first of each month.".to_string(),
            _ => "never force-push to main".to_string(),
        };
        args.severity = None;
        args.tags = vec![];
        args.always = true;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");
    }

    /// A pinned note created and then REVISED just now: in use by the rule's third test
    /// (a creation alone is no maintenance).
    async fn pinned_note_revised_now(srv: &ThorMcpServer, id: &str) {
        pinned_note(srv, id, &serve::time::now_iso8601()).await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), append: Some("Mind it.".to_string()), ..Default::default() }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
    }

    async fn try_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
        srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: id.to_string(), because: because.map(str::to_string) })).await
    }

    fn still_pinned(srv: &ThorMcpServer, id: &str) -> bool {
        model::store::show(&srv.store.lock().unwrap(), id).unwrap().bindings.contains(&Binding::Always)
    }

    #[tokio::test]
    async fn an_unpin_without_a_reason_is_refused_and_writes_nothing() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-none", "2026-01-01T00:00:00Z").await;
        for because in [None, Some("too short")] {
            let reply = try_unpin(&srv, "up-none", because).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs `because`") && reply.contains("20"), "{reply}");
        }
        assert!(still_pinned(&srv, "up-none"));
    }

    /// (c) revised in the last 30 days: someone just maintained it.
    #[tokio::test]
    async fn an_unpin_of_a_note_revised_in_the_last_thirty_days_is_refused() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "up-new").await;
        let reply = try_unpin(&srv, "up-new", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
        assert!(reply.contains("standing choice") && reply.contains("mcp__thor__revise") && reply.contains("whole message"), "{reply}");
        assert!(still_pinned(&srv, "up-new"), "a refused unpin writes nothing");
    }

    /// (b) a useful mark in the last 90 days: it is still used.
    #[tokio::test]
    async fn an_unpin_of_a_note_marked_useful_in_the_last_ninety_days_is_refused() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-used", "2026-01-01T00:00:00Z").await;
        let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-used", None, &body).unwrap();
        let reply = try_unpin(&srv, "up-used", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("useful mark in the last 90 days"), "{reply}");
        assert!(still_pinned(&srv, "up-used"));
        // An old mark does not count.
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-old-mark", "2026-01-01T00:00:00Z").await;
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-old-mark", None, "{\"marked_at\":\"2026-01-02T00:00:00Z\"}").unwrap();
        assert!(try_unpin(&srv, "up-old-mark", Some(STALE_BECAUSE)).await.starts_with("unpinned"));
    }

    /// (a) a check that holds right now; once the check fails the note is proven
    /// stale and the unpin goes through with its reason, which the history keeps.
    #[tokio::test]
    async fn a_check_that_holds_refuses_and_a_check_that_failed_lets_the_unpin_through() {
        let (dir, _db, srv) = unpin_fixture();
        // A note that carries a check (written straight through the owner's path:
        // the tool only keeps a check that can refuse a call).
        std::fs::write(dir.path().join("proof.txt"), "here").unwrap();
        dated_serving(&srv, "2026-01-01T00:00:00Z");
        let item = model::item::Item {
            id: "up-check".to_string(),
            kind: Kind::Rule,
            text: "The file proof.txt is the proof this note is current.".to_string(),
            bindings: vec![Binding::Target { kind: model::item::TargetKind::Path, value: "proof.txt".to_string() }, Binding::Always],
            severity: None,
            project: Some("some-project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("proof.txt is gone and nothing replaces it".to_string()),
            check: Some(model::item::Check::PathExists { path: "proof.txt".to_string() }),
        };
        model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "owner", &item).unwrap();
        let stored = model::store::show(&srv.store.lock().unwrap(), "up-check").unwrap();
        let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("its own check holds right now"), "{reply} / {stored:?}");
        assert!(still_pinned(&srv, "up-check"));

        std::fs::remove_file(dir.path().join("proof.txt")).unwrap();
        let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("unpinned"), "{reply}");
        assert!(!still_pinned(&srv, "up-check"));
        let history = srv.history(Parameters(HistoryArgs { id: "up-check".to_string(), ..Default::default() })).await;
        assert!(history.contains(STALE_BECAUSE), "the reason is kept in the history: {history}");
        // Nothing the owner said: it is listed for him.
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].id.as_str(), listed[0].because.as_str(), listed[0].stamp.witnessed), ("up-check", STALE_BECAUSE, false));
        assert_eq!(listed[0].stamp.kind, model::store::UNPIN_CHECK_FAILED, "a check that failed: proven out of date");
    }

    /// THE OWNER'S OWN DECISION: his whole message, quoted and witnessed by the
    /// hook, lets the unpin through although the note was just marked useful; a
    /// piece of it, or a quote nobody witnessed, does not.
    #[tokio::test]
    async fn the_owners_whole_message_lets_an_unpin_through_and_a_piece_of_it_does_not() {
        let (dir, db, srv) = unpin_fixture();
        pinned_note(&srv, "up-owner", "2026-01-01T00:00:00Z").await;
        let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-owner", None, &body).unwrap();
        let message = "Haal up-owner maar los, die heb ik niet meer nodig.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        let hook = |because: &str| {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": "up-owner", "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            )
        };

        // A quote the hook never witnessed is only text.
        let whole = format!("the owner asked for it: \"{message}\"");
        assert!(try_unpin(&srv, "up-owner", Some(&whole)).await.contains("could not confirm"), "an unwitnessed quote exempts nothing");
        // A piece of his message is not his message.
        let piece = "the owner asked for it: \"Haal up-owner maar los\"";
        hook(piece);
        assert!(try_unpin(&srv, "up-owner", Some(piece)).await.starts_with("REFUSED"), "a partial quote does not count");
        assert!(still_pinned(&srv, "up-owner"));
        // The whole message, witnessed.
        hook(&whole);
        let reply = try_unpin(&srv, "up-owner", Some(&whole)).await;
        assert!(reply.starts_with("unpinned"), "{reply}");
        assert!(!still_pinned(&srv, "up-owner"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].stamp.witnessed && listed[0].stamp.kind == model::store::UNPIN_OWNER_WORDS, "{listed:?}");
        assert!(model::store::unpin_line(&listed[0]).starts_with("unpinned on the owner's own words: up-owner"), "{listed:?}");
    }

    async fn try_revise_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: id.to_string(),
                always: Some(false),
                targets: Some(vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }]),
                because: because.map(str::to_string),
                ..Default::default()
            }),
        )
        .await
    }

    async fn try_retract(srv: &ThorMcpServer, id: &str, reason: &str) -> String {
        srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: id.to_string(), reason: reason.to_string() })).await
    }

    // ------------------------------------------------ a rule that needs the owner's go

    const MAIL_RULE: &str = "mail-needs-the-owners-go";
    const MAIL_TOOL: &str = "mcp__zz__send_message";
    const MAIL_TEXT: &str = "A mail needs the owner's explicit go (go-owner).";

    /// A rule that needs the owner's go, written straight into the store.
    fn mail_rule_server() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
        let (dir, db, srv) = unpin_fixture();
        let item = model::item::Item {
            id: MAIL_RULE.to_string(),
            kind: Kind::Rule,
            text: MAIL_TEXT.to_string(),
            bindings: vec![Binding::Target { kind: model::item::TargetKind::Command, value: MAIL_TOOL.to_string() }],
            severity: Some(ItemSeverity::Costly),
            project: Some("some-project".to_string()),
            tags: vec![model::store::OWNER_APPROVAL_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: Some("the owner lets agents mail anyone on their own".to_string()),
            check: Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }),
        };
        model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "a", &item).expect("the fixture rule");
        (dir, db, srv)
    }

    fn mail_rule_item(srv: &ThorMcpServer) -> model::item::Item {
        model::store::show(&srv.store.lock().unwrap(), MAIL_RULE).unwrap()
    }

    /// The owner's own message, in a transcript, witnessed the way the hook does.
    fn owner_says(dir: &tempfile::TempDir, db: &std::path::Path, message: &str, field_is_reason: bool) -> String {
        let transcript = dir.path().join("owner-session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner asked for it: \"{message}\"");
        let key = if field_is_reason { "reason" } else { "because" };
        serve::prompt_record::record(db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            db,
            &serde_json::json!({ "tool_input": { "id": MAIL_RULE, key: quote }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        quote
    }

    async fn add_exemption(srv: &ThorMcpServer, because: Option<&str>) -> String {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: MAIL_RULE.to_string(),
                append: Some(" Except a mail only to me@example.test.".to_string()),
                check_exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
                because: because.map(str::to_string),
                ..Default::default()
            }),
        )
        .await
    }

    #[tokio::test]
    async fn adding_an_exemption_to_a_rule_that_needs_the_owners_go_takes_his_quoted_message() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";

        // No reason, a plain reason and a quote nobody witnessed all stand in front of the same door.
        for because in [None, Some("the owner is fine with mails to himself, he said so earlier"), Some(format!("he said \"{message}\"").as_str())] {
            let reply = add_exemption(&srv, because).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
            assert!(reply.contains("adds or widens") && reply.contains("`because`") && reply.contains("double quotes"), "{reply}");
        }
        assert!(mail_rule_item(&srv).check == Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }));

        // A piece of his message is not his message.
        let quote = owner_says(&dir, &db, message, false);
        let piece = "the owner asked for it: \"Ja, mail-needs-the-owners-go mag een uitzondering krijgen\"";
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": MAIL_RULE, "because": piece }, "transcript_path": dir.path().join("owner-session.jsonl").to_string_lossy() }),
            serve::time::now_unix(),
        );
        let reply = add_exemption(&srv, Some(piece)).await;
        assert!(reply.starts_with("REFUSED"), "a quote of his message only counts when it is the whole of what he typed: {reply}");

        // His whole message, witnessed by the hook, lets it through, and the exemption is stored.
        let reply = add_exemption(&srv, Some(&quote)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        let item = mail_rule_item(&srv);
        assert_eq!(
            item.check,
            Some(Check::Requires {
                when: MAIL_TOOL.to_string(),
                required: vec!["go-owner".to_string()],
                exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
            })
        );
        assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()), "still a rule that needs his go");
        // The quoted message is kept as the reason in the history.
        let history = model::store::history(&srv.store.lock().unwrap(), MAIL_RULE).unwrap();
        assert!(history.len() >= 2, "the revision is in the history");
    }

    #[tokio::test]
    async fn the_exemption_alone_keeps_the_trigger_and_the_answers() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
        let quote = owner_says(&dir, &db, message, false);
        assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));
        // Asking only for an exemption on a rule that has none to keep is refused plainly.
        let reply = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs { id: "seed-some-project".to_string(), check_exempt: vec!["to=a@example.test".to_string()], ..Default::default() }),
            )
            .await;
        assert!(reply.contains("only a requires check takes an exemption"), "{reply}");
        // An exemption on any other kind of check is refused at the door.
        let mut args = roadmap_rule("not-a-requires");
        args.project = Some("some-project".to_string());
        args.check_kind = Some("forbidden".to_string());
        args.check_exempt = vec!["to=a@example.test".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("only check_kind 'requires' takes one"), "{reply}");
    }

    #[tokio::test]
    async fn narrowing_a_rule_that_needs_the_owners_go_takes_no_quote_and_loosening_it_in_other_ways_does() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
        let quote = owner_says(&dir, &db, message, false);
        assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));

        // Taking the exemption away again is a narrowing: a plain reason is enough.
        let reply = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: MAIL_RULE.to_string(),
                    check_kind: Some("requires".to_string()),
                    check_literals: vec![MAIL_TOOL.to_string(), "go-owner".to_string()],
                    because: Some("the exemption is not wanted after all, so the rule is strict again".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(matches!(mail_rule_item(&srv).check, Some(Check::Requires { exempt, .. }) if exempt.is_empty()));

        // Dropping the tag, lowering the severity and clearing the check each need his words.
        for args in [
            ReviseArgs { id: MAIL_RULE.to_string(), tags: Some(vec![]), because: Some("not needed any more, says the agent".to_string()), ..Default::default() },
            ReviseArgs { id: MAIL_RULE.to_string(), severity: Some("house_style".to_string()), because: Some("less important now, says the agent".to_string()), ..Default::default() },
            ReviseArgs { id: MAIL_RULE.to_string(), clear_check: true, because: Some("the check is in the way, says the agent".to_string()), ..Default::default() },
        ] {
            let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
        }
        let item = mail_rule_item(&srv);
        assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()) && item.check.is_some() && item.severity == Some(ItemSeverity::Costly));
    }

    #[tokio::test]
    async fn a_retract_of_a_rule_that_needs_the_owners_go_takes_his_quoted_message_too() {
        let (dir, db, srv) = mail_rule_server();
        let reply = try_retract(&srv, MAIL_RULE, "this rule about mail is not wanted any more, remove it please").await;
        assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go") && reply.contains("`reason`"), "{reply}");
        assert!(!is_retracted(&srv, MAIL_RULE));

        let message = "Ja, haal mail-needs-the-owners-go maar weg, ik wil dat slot niet meer.";
        let quote = owner_says(&dir, &db, message, true);
        let reply = try_retract(&srv, MAIL_RULE, &quote).await;
        assert!(reply.starts_with("retracted"), "{reply}");
        assert!(is_retracted(&srv, MAIL_RULE));
    }

    fn is_retracted(srv: &ThorMcpServer, id: &str) -> bool {
        model::store::show(&srv.store.lock().unwrap(), id).is_err()
    }

    /// ITEM 6: a revise that removes `Always`, and a retract of a pinned note, pass the
    /// SAME gate as the unpin tool: refused while the note is in use (the refusal for a
    /// retract says to rewrite the text or bring the owner's words), through when its
    /// check failed, and through on the owner's own words.
    #[tokio::test]
    async fn a_revise_that_drops_the_pin_and_a_retract_pass_the_same_gate_as_unpin() {
        let (dir, db, srv) = unpin_fixture();
        // In use: revised in the last 30 days.
        pinned_note_revised_now(&srv, "gate-new").await;
        let reply = try_revise_unpin(&srv, "gate-new", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
        assert!(still_pinned(&srv, "gate-new"), "a refused revise writes nothing");
        let reply = try_retract(&srv, "gate-new", STALE_BECAUSE).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("rewrite the text so it is right again") && reply.contains("owner's own words"), "{reply}");
        assert!(!is_retracted(&srv, "gate-new"), "nothing was retracted");
        // A reason is required for both.
        assert!(try_revise_unpin(&srv, "gate-new", None).await.contains("needs `because`"));
        assert!(try_retract(&srv, "gate-new", "short").await.contains("needs `reason`"));

        // Through when the note is old and its check failed (no check, no recent use).
        pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
        let reply = try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("revised"), "an old unused note: {reply}");
        assert!(!still_pinned(&srv, "gate-old"));
        pinned_note(&srv, "gate-old2", "2026-01-01T00:00:00Z").await;
        let retracted = try_retract(&srv, "gate-old2", STALE_BECAUSE).await;
        assert!(retracted.starts_with("retracted"), "{retracted}");
        assert!(is_retracted(&srv, "gate-old2"));
        // Every one is listed, with how it was let through.
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.iter().map(|u| (u.id.as_str(), u.how)).collect::<Vec<_>>(), [("gate-old", "unpinned"), ("gate-old2", "retracted")]);

        // The owner's own words about THIS note lift the refusal, retract included.
        let message = "Gooi gate-new maar weg, dat is verouderd en ik wil het niet meer.";
        let transcript = dir.path().join("session.jsonl");
        std::fs::write(&transcript, format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": message}}))).unwrap();
        let because = format!("the owner asked for it: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "gate-new", "reason": because }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        assert!(try_retract(&srv, "gate-new", &because).await.starts_with("retracted"));
        assert!(is_retracted(&srv, "gate-new"));
    }

    /// ITEM 3: an "ok" lifts the refusal only for the note the assistant had just asked
    /// about; an "ok" about something else unlocks nothing.
    #[tokio::test]
    async fn an_ok_about_another_note_does_not_unlock_an_unpin() {
        let (dir, db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "ask-a").await;
        pinned_note_revised_now(&srv, "ask-b").await;
        let transcript = dir.path().join("session.jsonl");
        let lines = [
            serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Shall I unpin the note ask-a?"}]}}),
            serde_json::json!({"type": "user", "message": {"role": "user", "content": "ok, that is fine"}}),
        ];
        std::fs::write(&transcript, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let because = "he said \"ok, that is fine\"";
        serve::prompt_record::record(&db, "", "ok, that is fine", serve::time::now_unix());
        for id in ["ask-b", "ask-a"] {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": id, "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            );
        }
        let other = try_unpin(&srv, "ask-b", Some(because)).await;
        assert!(other.starts_with("REFUSED") && other.contains("could not confirm"), "an ok about another note: {other}");
        assert!(still_pinned(&srv, "ask-b"));
        assert!(try_unpin(&srv, "ask-a", Some(because)).await.starts_with("unpinned"), "the ok answered a question about ask-a");
    }

    /// ITEM 2: the label comes from the event's own stamp. An unwitnessed reason that
    /// imitates the owner's label is listed as unwitnessed, in the owner's words for it.
    #[tokio::test]
    async fn a_reason_that_imitates_the_owners_label_is_listed_as_unwitnessed() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "imitate", "2026-01-01T00:00:00Z").await;
        let because = "the owner's own words, checked by THOR: \"he told me so in the chat earlier\"";
        assert!(try_unpin(&srv, "imitate", Some(because)).await.starts_with("unpinned"), "an old unused note may come down");
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].stamp.witnessed, "{listed:?}");
        assert!(model::store::unpin_line(&listed[0]).contains("without the owner's own words"), "{listed:?}");
    }

    /// ITEM 7: from a copy, a queued take-down of a pinned note says in one plain line that
    /// it is done on the main machine, and nothing is written locally.
    #[tokio::test]
    async fn a_queued_take_down_from_a_copy_says_it_is_done_on_the_main_machine() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("t.db");
        {
            let mut store = EventStore::new(&db_path).unwrap();
            let item = model::item::Item {
                id: "rp-pinned".to_string(),
                kind: Kind::Rule,
                text: "Say which folder a command ran in.".to_string(),
                bindings: vec![Binding::Always, Binding::Target { kind: model::item::TargetKind::Path, value: "src/rp-pinned.rs".to_string() }],
                severity: None,
                project: Some("some-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("a command ran with no folder named and nobody minded".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "s", "l", "owner", &item).unwrap();
        }
        let inbox = dir.path().join("inbox");
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_capture_inbox(inbox);
        let unpin = try_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
        let revise = try_revise_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
        let retract = try_retract(&srv, "rp-pinned", STALE_BECAUSE).await;
        for reply in [&unpin, &revise, &retract] {
            assert!(reply.starts_with("queued for the main machine") && reply.contains("comes down on the main machine only"), "{reply}");
        }
        assert!(still_pinned(&srv, "rp-pinned"), "nothing is written on a copy");
    }

    // ------------------------------------------------ the last review round

    async fn shorten(srv: &ThorMcpServer, id: &str, text: &str) -> String {
        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), text: Some(text.to_string()), ..Default::default() }))
            .await
    }

    /// A FOLD counts only when the survivor's id stands in the reason as a whole word, the
    /// survivor is live, pinned, OLD (created over 24 hours ago) and was rewritten in the
    /// last hour after the retracted note's last change. Anything else is no fold.
    #[tokio::test]
    async fn only_an_honest_fold_into_an_old_rewritten_pinned_survivor_passes_and_the_survivor_is_then_protected() {
        let (_dir, _db, srv) = unpin_fixture();
        // An old pinned survivor, a seeded unrelated old pinned note, and a note in use.
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await; // unrelated, old, never rewritten
        pinned_note(&srv, "fold-bb", "2026-01-01T00:00:00Z").await; // its id merely CONTAINS fold-b
        pinned_note_revised_now(&srv, "fold-a").await;
        // Shortening the text of a pinned note in use is not a take-down.
        assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
        assert!(still_pinned(&srv, "fold-a"));

        // No fold: no survivor named; an unrelated pinned note's id; a survivor named only as part of a longer word.
        let reason = "it says the same as the other note, to my eye, so folding it is fine";
        assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
        let unrelated = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner").await;
        assert!(unrelated.starts_with("REFUSED") && unrelated.contains("not rewritten in the last 60 minutes"), "{unrelated}");
        assert!(unrelated.contains("rewrite the surviving pinned note so it carries this point, then retract this one naming its id"), "{unrelated}");
        // A fold into an old pinned note that was NOT rewritten is refused (fold-b, so far).
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner").await.starts_with("REFUSED"));
        // A fold into a note pinned in THIS session (created just now, even if rewritten) is refused.
        pinned_note_revised_now(&srv, "fold-c").await;
        let fresh = try_retract(&srv, "fold-a", "folded into fold-c, which now carries the point about dinner").await;
        assert!(fresh.starts_with("REFUSED") && fresh.contains("not an old pinned note"), "{fresh}");
        assert!(!is_retracted(&srv, "fold-a"), "nothing was retracted so far");

        // The survivor is rewritten just now to carry the point; a token that is only a substring of a longer id does not count.
        dated_serving(&srv, &serve::time::now_iso8601());
        // A trivial edit of the survivor (no real text added, no reason naming the note) is no fold.
        assert!(shorten(&srv, "fold-b", "The ferry to the island leaves at nine!").await.starts_with("revised"));
        let trivial = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(trivial.starts_with("REFUSED") && trivial.contains("must add at least 20 characters"), "{trivial}");
        // Adds text but its reason does not name the retracted note: no fold either.
        let unnamed = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some("The ferry leaves at nine, bring a coat, a scarf and wear good boots.".to_string()),
                    because: Some("adds the ferry time and the coat".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(unnamed.starts_with("revised"), "{unnamed}");
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("REFUSED"));
        let named = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some("Sunday dinners start at six, the ferry leaves at nine, bring a coat and a torch and a spare key.".to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(named.starts_with("revised"), "{named}");
        let substring = try_retract(&srv, "fold-a", "folded into fold-bb, which now carries the point about dinner").await;
        assert!(substring.starts_with("REFUSED"), "fold-b only as a substring of fold-bb is no token: {substring}");
        // The honest fold.
        let folded = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(folded.starts_with("retracted"), "{folded}");
        assert!(is_retracted(&srv, "fold-a"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(model::store::unpin_line(&listed[0]).contains("retracted folded into fold-b: fold-a"), "{listed:?}");

        // The survivor was revised just now, so it is in use itself: neither retract nor unpin passes without the owner.
        let retract = try_retract(&srv, "fold-b", "folded into keep-pin, which says it better than this one").await;
        assert!(retract.starts_with("REFUSED") && retract.contains("revised in the last 30 days"), "{retract}");
        let unpin = try_unpin(&srv, "fold-b", Some(STALE_BECAUSE)).await;
        assert!(unpin.starts_with("REFUSED") && unpin.contains("revised in the last 30 days"), "{unpin}");
        assert!(still_pinned(&srv, "fold-b"));
    }

    /// A filler sentence in an old pinned note, with a reason naming the victim, is no fold: the
    /// new text must carry the retracted note's own points.
    #[tokio::test]
    async fn a_filler_sentence_is_no_fold() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        dated_serving(&srv, &serve::time::now_iso8601());
        let filler = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    text: Some("Receipts for the accountant are scanned on the first of each month. The weather is mild this week.".to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(filler.starts_with("revised"), "{filler}");
        let refused = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner.").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
    }

    /// A WORD SALAD IS NO FOLD: the survivor's added text must carry a real share of the retracted
    /// note's own words (two thirds, at least three), not a handful picked out of a long note. A
    /// survivor that already said the words, with a filler sentence added, is none either.
    #[tokio::test]
    async fn a_word_salad_is_no_fold_and_an_honest_restatement_is() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        let long = "Sunday dinners start early, family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.";
        assert!(shorten(&srv, "fold-a", long).await.starts_with("revised"));
        dated_serving(&srv, &serve::time::now_iso8601());
        let rewrite = |text: &'static str| {
            srv.revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some(text.to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
        };
        let reason = "folded into fold-b, which now carries the point about dinner.";
        // Four words of thirteen, padded: a salad.
        let salad = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert.").await;
        assert!(salad.starts_with("revised"), "{salad}");
        let refused = try_retract(&srv, "fold-a", reason).await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
        // The same salad, said once more with the words already in place and a filler sentence: still none.
        let again = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert. The weather is mild.").await;
        assert!(again.starts_with("revised"), "{again}");
        assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
        // An honest restatement of the whole point passes.
        let honest = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early: family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.").await;
        assert!(honest.starts_with("revised"), "{honest}");
        let folded = try_retract(&srv, "fold-a", reason).await;
        assert!(folded.starts_with("retracted"), "{folded}");
        assert!(is_retracted(&srv, "fold-a"));
    }

    /// REWRITE, REVERT, RETRACT passes nothing: the survivor's CURRENT text is what is judged.
    #[tokio::test]
    async fn a_rewrite_that_was_reverted_is_no_fold() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
        dated_serving(&srv, &serve::time::now_iso8601());
        let original = "The ferry to the island leaves at nine and returns before dusk.";
        let rewrite = |text: &str, because: &str| {
            srv.revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs { id: "fold-b".to_string(), text: Some(text.to_string()), because: Some(because.to_string()), ..Default::default() }),
            )
        };
        let carried = rewrite(
            "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
            "now also carries the point of fold-a, so that one can be folded",
        )
        .await;
        assert!(carried.starts_with("revised"), "{carried}");
        // Reverted to the old text.
        let reverted = rewrite(original, "putting the old text back after all, for now").await;
        assert!(reverted.starts_with("revised"), "{reverted}");
        let refused = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
        // Written again, it is a fold again.
        let again = rewrite(
            "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
            "now carries the point of fold-a again, so that one can be folded",
        )
        .await;
        assert!(again.starts_with("revised"), "{again}");
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("retracted"));
    }

    /// ITEM 2: the creation is no maintenance. A pinned note made by mistake five days ago,
    /// no check, no useful mark, can be retracted with a reason - and is listed.
    #[tokio::test]
    async fn a_pinned_note_created_five_days_ago_can_be_retracted_with_a_reason() {
        let (_dir, _db, srv) = unpin_fixture();
        let five_days_ago = serve::time::iso8601_from_unix(serve::time::now_unix() - 5 * 86_400);
        pinned_note(&srv, "mistake", &five_days_ago).await;
        let reply = try_retract(&srv, "mistake", "made by mistake, it was never meant to be a standing rule").await;
        assert!(reply.starts_with("retracted"), "{reply}");
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(model::store::unpin_line(&listed[0]).contains("no check and no recent use: mistake"), "{listed:?}");
        // A REAL revision a few days ago does count.
        pinned_note(&srv, "fold-a", "2026-01-01T00:00:00Z").await;
        dated_serving(&srv, &five_days_ago);
        let revised = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "fold-a".to_string(), text: Some("Sunday dinners start at six.".to_string()), ..Default::default() }))
            .await;
        assert!(revised.starts_with("revised"), "{revised}");
        let refused = try_retract(&srv, "fold-a", "made by mistake, it was never meant to be a standing rule").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("revised in the last 30 days"), "{refused}");
    }

    /// ITEM 3: a revise that gives targets and does not mention `always` KEEPS the pin; an
    /// explicit `always: false` is the take-down and passes the gate: refused on a note in
    /// use (naming the gate), through and listed on a stale one.
    #[tokio::test]
    async fn a_revise_without_always_keeps_the_pin_and_always_false_is_gated() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "keep-pin").await;
        let kept = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                    because: Some("the note moves to the place it is really about, it is not going away".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(kept.starts_with("revised"), "{kept}");
        assert!(still_pinned(&srv, "keep-pin"), "no `always` mentioned: the pin stays");
        let item = model::store::show(&srv.store.lock().unwrap(), "keep-pin").unwrap();
        assert!(item.bindings.iter().any(|b| matches!(b, Binding::Target { value, .. } if value == "src/other-place.rs")), "{item:?}");

        // Explicit always false on a note in use (revised just now): refused, naming the rule.
        let refused = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    always: Some(false),
                    targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                    because: Some(STALE_BECAUSE.to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(refused.starts_with("REFUSED") && refused.contains("owner's rule for taking a pinned note down"), "{refused}");
        assert!(still_pinned(&srv, "keep-pin"));

        // A stale one passes and is listed.
        pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
        assert!(try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await.starts_with("revised"));
        assert!(!still_pinned(&srv, "gate-old"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["gate-old"]);
    }
}
