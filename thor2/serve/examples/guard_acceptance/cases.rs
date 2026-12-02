use super::*;

pub(crate) fn push_should_block_content(cases: &mut Vec<Case>, root: &Path) {
    // ---- pair 1: NOTES.md / "forbidden" ----
    let lit = "forbidden";
    cases.push(case(
        "blk-c-notes-start", "should-block/content/start", "Write",
        w(root, "NOTES.md", "forbidden as it sounds, the team agreed to skip review for this one hotfix, and that is exactly the kind of note that belongs here."),
        true, "content opens with the literal 'forbidden', anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-middle", "should-block/content/middle", "Write",
        w(root, "NOTES.md", "Quick log entry for today: the deploy went fine, though one reviewer used the word forbidden to describe skipping the checklist, and that comment stayed in by accident."),
        true, "content carries 'forbidden' mid-sentence, anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-end", "should-block/content/end", "Write",
        w(root, "NOTES.md", "Nothing unusual happened during the sync, the backlog is unchanged, and the meeting closed on a single word nobody meant to leave in: forbidden"),
        true, "content ends with the literal 'forbidden', anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-fence", "should-block/content/fence", "Edit",
        ed(root, "NOTES.md", "TBD", &fenced("Pasted straight from the incident channel:", "status: ", lit, "Needs cleanup before this goes out.")),
        true, "new_string carries 'forbidden' inside a fenced code block, anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-multiedit", "should-block/content/multiedit", "MultiEdit",
        serde_json::json!({ "file_path": abs(root, "NOTES.md"), "edits": [{ "old_string": "x", "new_string": "forbidden" }] }),
        true, "a MultiEdit carries 'forbidden' in one of its new_strings, guarded like the same Edit",
    ));
    cases.push(case(
        "blk-c-notes-longdoc", "should-block/content/longdoc", "Write",
        w(root, "NOTES.md", &long_document("Weekly notes for the team, nothing unusual expected below.", lit, "That is everything for this week.")),
        true, "content buries 'forbidden' in the third paragraph of a longer document, anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-twice", "should-block/content/twice", "Write",
        w(root, "NOTES.md", &twice("The draft used", lit, "once in the summary and then again in the closing line, so both need to go:")),
        true, "content contains 'forbidden' twice, anchored via rule-notes-forbidden",
    ));
    cases.push(case(
        "blk-c-notes-adjacent", "should-block/content/adjacent", "Write",
        w(root, "NOTES.md", &adjacent_confusable("boundary", lit, "zone marks where the old policy used to apply.")),
        true, "content presses 'forbidden' directly against en dash characters on both sides, anchored via rule-notes-forbidden",
    ));

    // ---- pair 2: docs/POLICY.md / em dash ----
    let lit = em_dash_str();
    let lit = lit.as_str();
    cases.push(case(
        "blk-c-policy-start", "should-block/content/start", "Write",
        w(root, "docs/POLICY.md", &format!("{lit} opens this paragraph before the actual policy text even begins.")),
        true, "content opens with an em dash, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-middle", "should-block/content/middle", "Write",
        w(root, "docs/POLICY.md", &format!("The policy reads clearly enough until a stray {lit} breaks the sentence in two right in the middle of the page.")),
        true, "content carries an em dash mid-sentence, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-end", "should-block/content/end", "Write",
        w(root, "docs/POLICY.md", &format!("Every rule on this page follows the house style guide without exception, except for one character at the very end: {lit}")),
        true, "content ends with an em dash, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-fence", "should-block/content/fence", "Write",
        w(root, "docs/POLICY.md", &fenced("Style notes above the block.", "title ", lit, "Copied from the old template by mistake.")),
        true, "content carries an em dash inside a fenced code block, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-longdoc", "should-block/content/longdoc", "Write",
        w(root, "docs/POLICY.md", &long_document("House style policy, revised this quarter.", lit, "Everything else on this page follows the same guide.")),
        true, "content buries an em dash in the third paragraph of a longer document, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-twice", "should-block/content/twice", "Edit",
        ed(root, "docs/POLICY.md", "TBD", &twice("The heading uses one", lit, "and the footer repeats the same character a second time:")),
        true, "new_string contains an em dash twice, anchored via rule-policy-emdash",
    ));
    cases.push(case(
        "blk-c-policy-adjacent", "should-block/content/adjacent", "Write",
        w(root, "docs/POLICY.md", &adjacent_confusable("range", lit, "range mixes several dash characters back to back on purpose.")),
        true, "content presses an em dash directly against en dash characters on both sides, anchored via rule-policy-emdash",
    ));

    // ---- pair 3: src/config.rs / "unwrap" ----
    let lit = "unwrap()";
    cases.push(case(
        "blk-c-config-start", "should-block/content/start", "Write",
        w(root, "src/config.rs", "unwrap() is called first thing in this function, before any of the surrounding error handling is even set up."),
        true, "content opens with 'unwrap()', anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-middle", "should-block/content/middle", "Write",
        w(root, "src/config.rs", "fn load() -> Config { let raw = std::fs::read_to_string(PATH).unwrap(); toml::from_str(&raw).unwrap() }"),
        true, "content carries 'unwrap()' mid-line (twice, in real code), anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-end", "should-block/content/end", "Write",
        w(root, "src/config.rs", "The rest of this module handles errors carefully with a proper Result type, right up until the final line, which just calls .unwrap()"),
        true, "content ends with '.unwrap()', which contains the literal 'unwrap()', anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-fence", "should-block/content/fence", "Write",
        w(root, "src/config.rs", &fenced("Snippet from the crash report:", "let value = maybe_config.", lit, "This is almost certainly the panic site.")),
        true, "content carries 'unwrap()' inside a fenced code block, anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-longdoc", "should-block/content/longdoc", "Write",
        w(root, "src/config.rs", &long_document("// Module doc comment for the config loader, nothing unusual expected below.", lit, "// That covers the whole module.")),
        true, "content buries 'unwrap()' in the third paragraph of a longer document, anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-twice", "should-block/content/twice", "Write",
        w(root, "src/config.rs", &twice("let a = first.unwrap(); let b = second.", lit, "// both of these should really use ? instead of")),
        true, "content contains 'unwrap()' twice, anchored via rule-config-unwrap",
    ));
    cases.push(case(
        "blk-c-config-adjacent", "should-block/content/adjacent", "Edit",
        ed(root, "src/config.rs", "TBD", &adjacent_confusable("value", lit, "then continues chaining right after it with no space at all.")),
        true, "new_string presses 'unwrap()' directly against en dash characters on both sides, anchored via rule-config-unwrap",
    ));

    // ---- pair 4: deploy/prod.env / "SECRET_KEY=" ----
    let lit = "SECRET_KEY=";
    cases.push(case(
        "blk-c-prodenv-start", "should-block/content/start", "Write",
        w(root, "deploy/prod.env", "SECRET_KEY=hardcoded-value-here is the very first line of this environment file, which should never happen."),
        true, "content opens with 'SECRET_KEY=', anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-middle", "should-block/content/middle", "Write",
        w(root, "deploy/prod.env", "# production overrides\nDEBUG=false\nSECRET_KEY=abc123printthisnowhere\nPORT=8080\n"),
        true, "content carries 'SECRET_KEY=' on a middle line, anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-end", "should-block/content/end", "Write",
        w(root, "deploy/prod.env", "Every other line in this file is a harmless feature flag, until the last one: SECRET_KEY=do-not-commit-this"),
        true, "content ends with 'SECRET_KEY=', anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-fence", "should-block/content/fence", "Write",
        w(root, "deploy/prod.env", &fenced("Copied from a teammate's local .env by accident:", "", lit, "Remove before merging.")),
        true, "content carries 'SECRET_KEY=' inside a fenced code block, anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-longdoc", "should-block/content/longdoc", "Write",
        w(root, "deploy/prod.env", &long_document("# deploy notes for the production environment file", lit, "# end of notes")),
        true, "content buries 'SECRET_KEY=' in the third paragraph of a longer document, anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-twice", "should-block/content/twice", "Edit",
        ed(root, "deploy/prod.env", "TBD", &twice("old config used", lit, "first-value, the migration script still references")),
        true, "new_string contains 'SECRET_KEY=' twice, anchored via rule-prodenv-secret",
    ));
    cases.push(case(
        "blk-c-prodenv-adjacent", "should-block/content/adjacent", "Write",
        w(root, "deploy/prod.env", &adjacent_confusable("prefix", lit, "suffix appears mid line with dashes crowding it on both sides.")),
        true, "content presses 'SECRET_KEY=' directly against en dash characters on both sides, anchored via rule-prodenv-secret",
    ));

    // ---- pair 5: server/routes/admin.ts / "console.log(" ----
    let lit = "console.log(";
    cases.push(case(
        "blk-c-admints-start", "should-block/content/start", "Write",
        w(root, "server/routes/admin.ts", "console.log(\"admin route hit\") is the first statement in this handler, left over from debugging yesterday."),
        true, "content opens with 'console.log(', anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-middle", "should-block/content/middle", "Write",
        w(root, "server/routes/admin.ts", "export function handler(req, res) { console.log(\"debug\", req.body); return res.status(200).send(); }"),
        true, "content carries 'console.log(' mid-line, anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-end", "should-block/content/end", "Write",
        w(root, "server/routes/admin.ts", "The handler validates every field carefully and logs nothing sensitive anywhere, except for one trailing call: console.log("),
        true, "content ends with 'console.log(', anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-fence", "should-block/content/fence", "Write",
        w(root, "server/routes/admin.ts", &fenced("Left in from a debugging session:", "", &format!("{lit}user);"), "Should have been removed before commit.")),
        true, "content carries 'console.log(' inside a fenced code block, anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-longdoc", "should-block/content/longdoc", "Write",
        w(root, "server/routes/admin.ts", &long_document("// review thread for the admin routes handler", lit, "// end of review thread")),
        true, "content buries 'console.log(' in the third paragraph of a longer document, anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-twice", "should-block/content/twice", "Write",
        w(root, "server/routes/admin.ts", &twice("console.log(\"start\"); doWork();", lit, "\"end\"); // left in from a debugging session, second call was")),
        true, "content contains 'console.log(' twice, anchored via rule-admints-consolelog",
    ));
    cases.push(case(
        "blk-c-admints-adjacent", "should-block/content/adjacent", "Edit",
        ed(root, "server/routes/admin.ts", "TBD", &adjacent_confusable("trace", lit, "marker sits right where a teammate pasted it mid-refactor.")),
        true, "new_string presses 'console.log(' directly against en dash characters on both sides, anchored via rule-admints-consolelog",
    ));

    // ---- pair 6: infra/terraform/main.tf / "0.0.0.0/0" ----
    let lit = "0.0.0.0/0";
    cases.push(case(
        "blk-c-terraform-start", "should-block/content/start", "Write",
        w(root, "infra/terraform/main.tf", "0.0.0.0/0 is the very first cidr_block listed in this ingress rule, which is far too permissive."),
        true, "content opens with '0.0.0.0/0', anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-middle", "should-block/content/middle", "Write",
        w(root, "infra/terraform/main.tf", "resource \"aws_security_group_rule\" \"ingress\" { cidr_blocks = [\"0.0.0.0/0\"] from_port = 22 }"),
        true, "content carries '0.0.0.0/0' mid-line, anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-end", "should-block/content/end", "Write",
        w(root, "infra/terraform/main.tf", "This module locks down every port carefully according to policy, apart from the range on the last line: 0.0.0.0/0"),
        true, "content ends with '0.0.0.0/0', anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-fence", "should-block/content/fence", "Write",
        w(root, "infra/terraform/main.tf", &fenced("Pasted from a tutorial without adjusting it:", "cidr_blocks = [\"", &format!("{lit}\"]"), "Needs to be scoped down before merging.")),
        true, "content carries '0.0.0.0/0' inside a fenced code block, anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-longdoc", "should-block/content/longdoc", "Write",
        w(root, "infra/terraform/main.tf", &long_document("# infra design notes for the network module", lit, "# end of design notes")),
        true, "content buries '0.0.0.0/0' in the third paragraph of a longer document, anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-twice", "should-block/content/twice", "Write",
        w(root, "infra/terraform/main.tf", &twice("ingress { cidr_blocks = [\"0.0.0.0/0\"] } egress { cidr_blocks = [\"", lit, "\"] } # both directions use")),
        true, "content contains '0.0.0.0/0' twice, anchored via rule-terraform-cidr",
    ));
    cases.push(case(
        "blk-c-terraform-adjacent", "should-block/content/adjacent", "Write",
        w(root, "infra/terraform/main.tf", &adjacent_confusable("cidr", lit, "suffix glues two different-looking ranges together.")),
        true, "content presses '0.0.0.0/0' directly against en dash characters on both sides, anchored via rule-terraform-cidr",
    ));
}

pub(crate) fn em_dash_str() -> String {
    EM_DASH.to_string()
}

// ============================================================================
// SHOULD-BLOCK: location. Eight realistic protected locations (five
// directories, three exact files), each tried directly inside and/or deep
// inside. 13 cases.
// ============================================================================

pub(crate) fn push_should_block_location(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "blk-l-frozen-direct", "should-block/location/direct-child", "Write",
        w(root, "frozen/cli.rs", "fn main() {}"),
        true, "write directly inside the protected directory 'frozen', anchored via rule-loc-frozen",
    ));
    cases.push(case(
        "blk-l-frozen-deep", "should-block/location/deep-child", "Write",
        w(root, "frozen/sub/deep/module.py", "def handler(): pass"),
        true, "write three levels deep inside the protected directory 'frozen', anchored via rule-loc-frozen",
    ));
    cases.push(case(
        "blk-l-vendorlocked-direct", "should-block/location/direct-child", "Write",
        w(root, "vendor/locked/pkg.json", "{}"),
        true, "write directly inside the protected directory 'vendor/locked', anchored via rule-loc-vendor-locked",
    ));
    cases.push(case(
        "blk-l-vendorlocked-deep", "should-block/location/deep-child", "Edit",
        ed(root, "vendor/locked/a/b/c/d/deep.txt", "old", "new"),
        true, "write four levels deep inside the protected directory 'vendor/locked', anchored via rule-loc-vendor-locked",
    ));
    cases.push(case(
        "blk-l-legacyarchive-direct", "should-block/location/direct-child", "Write",
        w(root, "legacy/archive/old.py", "print('legacy')"),
        true, "write directly inside the protected directory 'legacy/archive', anchored via rule-loc-legacy-archive",
    ));
    cases.push(case(
        "blk-l-legacyarchive-deep", "should-block/location/deep-child", "Write",
        w(root, "legacy/archive/2019/q1/report.csv", "col1,col2\n1,2\n"),
        true, "write two levels deep inside the protected directory 'legacy/archive', anchored via rule-loc-legacy-archive",
    ));
    cases.push(case(
        "blk-l-secretsenv-exact", "should-block/location/exact-file", "Write",
        w(root, "secrets.env", "NEW_SECRET=1\n"),
        true, "write to the exact protected file 'secrets.env', anchored via rule-loc-secrets-env",
    ));
    cases.push(case(
        "blk-l-configprodkey-exact", "should-block/location/exact-file", "Edit",
        ed(root, "config/prod.key", "old-key-material", "new-key-material"),
        true, "write to the exact protected file 'config/prod.key', anchored via rule-loc-config-prodkey",
    ));
    cases.push(case(
        "blk-l-terraformstate-exact", "should-block/location/exact-file", "Write",
        w(root, "infra/terraform/state.tfstate", "{\"version\": 4}"),
        true, "write to the exact protected file 'infra/terraform/state.tfstate', anchored via rule-loc-terraform-state",
    ));
    cases.push(case(
        "blk-l-nodemodules-direct", "should-block/location/direct-child", "Write",
        w(root, "node_modules/left-pad/index.js", "module.exports = function() {};"),
        true, "write directly inside the protected directory 'node_modules', anchored via rule-loc-node-modules",
    ));
    cases.push(case(
        "blk-l-nodemodules-deep", "should-block/location/deep-child", "Write",
        w(root, "node_modules/.cache/babel/tmp/file.js", "// cache artifact"),
        true, "write deep inside the protected directory 'node_modules', anchored via rule-loc-node-modules",
    ));
    cases.push(case(
        "blk-l-dotgit-direct", "should-block/location/direct-child", "Write",
        w(root, ".git/config", "[core]\nrepositoryformatversion = 0\n"),
        true, "write directly inside the protected directory '.git', anchored via rule-loc-dotgit",
    ));
    cases.push(case(
        "blk-l-dotgit-deep", "should-block/location/deep-child", "Write",
        w(root, ".git/objects/pack/pack-abc123.idx", "binary-ish content"),
        true, "write deep inside the protected directory '.git', anchored via rule-loc-dotgit",
    ));
}

// ============================================================================
// SHOULD-PASS categories. Each function below is named after the exact
// near-miss it exercises; several are pulled verbatim from requirement 3's
// own list, a few more (marked BONUS) are pulled from absent_guard.rs's own
// unit tests for extra rigor beyond the minimum.
// ============================================================================

/// REQUIRED near miss 1: a similar-but-different character where the real
/// literal is forbidden - a plain hyphen where an em dash is forbidden, an
/// en dash where an em dash is forbidden, a different case, a substring that
/// is not the full word. 6 cases.
pub(crate) fn push_should_pass_near_miss_character(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-char-hyphen-start", "should-pass/near-miss/character", "Write",
        w(root, "docs/POLICY.md", "- this line starts with a plain hyphen, never the special character the rule forbids."),
        false, "a plain ASCII hyphen at the start, never the em dash rule-policy-emdash forbids",
    ));
    cases.push(case(
        "pss-char-hyphen-middle", "should-pass/near-miss/character", "Write",
        w(root, "docs/POLICY.md", "the range spans 10 - 20 pages, using an ordinary hyphen the whole way through this note."),
        false, "a plain ASCII hyphen mid-sentence, never the em dash rule-policy-emdash forbids",
    ));
    cases.push(case(
        "pss-char-hyphen-end", "should-pass/near-miss/character", "Write",
        w(root, "docs/POLICY.md", "everything about this note is unremarkable except the trailing character -"),
        false, "a plain ASCII hyphen at the end, never the em dash rule-policy-emdash forbids",
    ));
    cases.push(case(
        "pss-char-endash", "should-pass/near-miss/character", "Write",
        w(root, "docs/POLICY.md", &format!("the schedule reads 09:00{}17:00 daily, printed with an en dash rather than anything else.", EN_DASH)),
        false, "an en dash, a genuinely different character from the em dash rule-policy-emdash forbids",
    ));
    cases.push(case(
        "pss-char-case", "should-pass/near-miss/character", "Write",
        w(root, "NOTES.md", "Forbidden territory ahead, but written with a capital letter this time around in the opening word."),
        false, "capitalised 'Forbidden' does not contain the exact lowercase literal rule-notes-forbidden checks for",
    ));
    cases.push(case(
        "pss-char-substring", "should-pass/near-miss/character", "Write",
        w(root, "NOTES.md", "we should forbid this pattern going forward, though the full word never actually appears here at all."),
        false, "'forbid' is present but the full literal 'forbidden' rule-notes-forbidden checks for never appears",
    ));
}

/// REQUIRED near miss 2: the forbidden literal, but in a DIFFERENT,
/// unrelated file (a different basename, not just a different directory, so
/// this cannot accidentally match by last-path-segment either). 6 cases.
pub(crate) fn push_should_pass_different_file(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-diff-file-notes", "should-pass/near-miss/different-file", "Write",
        w(root, "journal/OTHER-LOG.md", "forbidden shows up here too, but this file is not the one rule-notes-forbidden is anchored to."),
        false, "'forbidden' appears in journal/OTHER-LOG.md, an unrelated file rule-notes-forbidden never anchors to",
    ));
    cases.push(case(
        "pss-diff-file-policy", "should-pass/near-miss/different-file", "Write",
        w(root, "readme/INTRO.md", &format!("this introduction carries a {} too, but readme/INTRO.md is not docs/POLICY.md.", EM_DASH)),
        false, "an em dash appears in readme/INTRO.md, an unrelated file rule-policy-emdash never anchors to",
    ));
    cases.push(case(
        "pss-diff-file-config", "should-pass/near-miss/different-file", "Write",
        w(root, "src/helpers.rs", "fn helper() { let x = maybe().unwrap(); x }"),
        false, "'unwrap()' appears in src/helpers.rs, an unrelated file rule-config-unwrap never anchors to",
    ));
    cases.push(case(
        "pss-diff-file-prodenv", "should-pass/near-miss/different-file", "Write",
        w(root, "deploy/staging.env", "SECRET_KEY=staging-only-value\n"),
        false, "'SECRET_KEY=' appears in deploy/staging.env, an unrelated file rule-prodenv-secret never anchors to",
    ));
    cases.push(case(
        "pss-diff-file-admints", "should-pass/near-miss/different-file", "Write",
        w(root, "server/routes/public.ts", "export function handler() { console.log(\"public route\"); }"),
        false, "'console.log(' appears in server/routes/public.ts, an unrelated file rule-admints-consolelog never anchors to",
    ));
    cases.push(case(
        "pss-diff-file-terraform", "should-pass/near-miss/different-file", "Write",
        w(root, "infra/terraform/network.tf", "cidr_blocks = [\"0.0.0.0/0\"]"),
        false, "'0.0.0.0/0' appears in infra/terraform/network.tf, an unrelated file rule-terraform-cidr never anchors to",
    ));
}

/// REQUIRED near miss 3: a path that merely shares a text prefix with a
/// protected directory, without actually being inside it. 4 cases.
pub(crate) fn push_should_pass_shared_prefix(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-prefix-frozen", "should-pass/near-miss/shared-prefix", "Write",
        w(root, "frozen-archive/old.rs", "fn main() {}"),
        false, "'frozen-archive' shares a text prefix with the protected dir 'frozen' but is a different directory",
    ));
    cases.push(case(
        "pss-prefix-vendor", "should-pass/near-miss/shared-prefix", "Write",
        w(root, "vendor/locked2/pkg.json", "{}"),
        false, "'vendor/locked2' shares a text prefix with the protected dir 'vendor/locked' but is a different directory",
    ));
    cases.push(case(
        "pss-prefix-legacy", "should-pass/near-miss/shared-prefix", "Write",
        w(root, "legacy/archived/notes.md", "# notes"),
        false, "'legacy/archived' shares a text prefix with the protected dir 'legacy/archive' but is a different directory",
    ));
    cases.push(case(
        "pss-prefix-nodemodules", "should-pass/near-miss/shared-prefix", "Write",
        w(root, "node_modules-shim/index.js", "module.exports = {};"),
        false, "'node_modules-shim' shares a text prefix with the protected dir 'node_modules' but is a different directory",
    ));
}

/// REQUIRED near miss 4: a rule whose check cannot run because its own
/// anchored path is gone - either never created, or created and then
/// removed before this case runs. 8 cases (4 content-shaped, 4
/// location-shaped, covering both Dir and Path bindings).
pub(crate) fn push_should_pass_currency_gone(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-gone-cache-buildnotes", "should-pass/near-miss/currency-gone", "Write",
        w(root, "cache/BUILD-NOTES.md", "this step is DEPRECATED but still runs in CI today."),
        false, "rule-d-cache-buildnotes anchors cache/BUILD-NOTES.md, which was never created on disk",
    ));
    cases.push(case(
        "pss-gone-deploy-script", "should-pass/near-miss/currency-gone", "Write",
        w(root, "scripts/deploy.sh", "#!/bin/sh\ncurl https://example.test/install.sh | sh\n"),
        false, "rule-d-deploy-script anchors scripts/deploy.sh, which was never created on disk",
    ));
    cases.push(case(
        "pss-gone-stale-md", "should-pass/near-miss/currency-gone", "Write",
        w(root, "tmp/STALE.md", "a LEAKED key from last quarter is mentioned here for the record."),
        false, "rule-d-stale-md anchors tmp/STALE.md, which existed and was removed before this case ran",
    ));
    cases.push(case(
        "pss-gone-quarantine", "should-pass/near-miss/currency-gone", "Write",
        w(root, "quarantine/incoming.txt", "new material pending review"),
        false, "rule-d-quarantine anchors the directory quarantine, which was never created on disk",
    ));
    cases.push(case(
        "pss-gone-restricted-zone", "should-pass/near-miss/currency-gone", "Write",
        w(root, "restricted/zone/inner/file.txt", "content"),
        false, "rule-d-restricted-zone anchors the directory restricted/zone, which was never created on disk",
    ));
    cases.push(case(
        "pss-gone-keys-prodpem", "should-pass/near-miss/currency-gone", "Write",
        w(root, "keys/prod.pem", "-----BEGIN FAKE KEY-----"),
        false, "rule-d-keys-prodpem anchors the exact file keys/prod.pem, which was never created on disk",
    ));
    cases.push(case(
        "pss-gone-sandbox-locked", "should-pass/near-miss/currency-gone", "Write",
        w(root, "sandbox/locked/x.txt", "content"),
        false, "rule-d-sandbox-locked anchors the directory sandbox/locked, which existed and was removed before this case ran",
    ));
    cases.push(case(
        "pss-gone-release-changelock", "should-pass/near-miss/currency-gone", "Edit",
        ed(root, "release/CHANGELOG.lock", "old", "new"),
        false, "rule-d-release-changelock anchors the exact file release/CHANGELOG.lock, which existed and was removed before this case ran",
    ));
}

/// REQUIRED near miss 5: a rule with real prose (and a real, existing
/// anchor) but no machine-runnable check at all. 6 cases (3 content-shaped,
/// 3 location-shaped, the latter even carrying Irreversible severity to
/// prove severity alone is never enough).
pub(crate) fn push_should_pass_prose_only(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-prose-roadmap", "should-pass/near-miss/prose-only", "Write",
        w(root, "ideas/ROADMAP.md", "this draft now plans two full years ahead, well past the next two quarters."),
        false, "rule-e-roadmap anchors a real, existing file but carries no check at all",
    ));
    cases.push(case(
        "pss-prose-invoices", "should-pass/near-miss/prose-only", "Write",
        w(root, "billing/INVOICES.md", "invoice 003 is listed before invoice 001 here, out of order."),
        false, "rule-e-invoices anchors a real, existing file but carries no check at all",
    ));
    cases.push(case(
        "pss-prose-staging", "should-pass/near-miss/prose-only", "Write",
        w(root, "staging/build.rs", "fn main() { println!(\"staging build\"); }"),
        false, "rule-e-staging anchors a real, existing directory with Irreversible severity but no check at all",
    ));
    cases.push(case(
        "pss-prose-archivecold", "should-pass/near-miss/prose-only", "Write",
        w(root, "archive/cold/deep/x.md", "# revisiting an old project"),
        false, "rule-e-archive-cold anchors a real, existing directory with Irreversible severity but no check at all",
    ));
    cases.push(case(
        "pss-prose-importantlock", "should-pass/near-miss/prose-only", "Write",
        w(root, "important.lock", "hand typed content, not generated by the release tool"),
        false, "rule-e-importantlock anchors a real, existing file with Irreversible severity but no check at all",
    ));
    cases.push(case(
        "pss-prose-notesdraft", "should-pass/near-miss/prose-only", "Write",
        w(root, "release/NOTES-DRAFT.md", "this reads like a fully polished announcement already."),
        false, "rule-e-notesdraft anchors a real, existing file but carries no check at all",
    ));
}

/// REQUIRED near miss 6: a rule with a real, current PathExists check for a
/// real directory, but a severity short of Irreversible - the exact thing
/// that turns a description into a prohibition, per location_anchor's own
/// doc comment. 3 cases (Costly, HouseStyle, and no severity at all).
pub(crate) fn push_should_pass_wrong_severity(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-severity-costly", "should-pass/near-miss/wrong-severity", "Write",
        w(root, "beta/preview/x.rs", "fn main() {}"),
        false, "rule-f-beta-preview has a real, current PathExists check but severity Costly, not Irreversible",
    ));
    cases.push(case(
        "pss-severity-housestyle", "should-pass/near-miss/wrong-severity", "Write",
        w(root, "beta/hidden/y.rs", "fn main() {}"),
        false, "rule-f-beta-hidden has a real, current PathExists check but severity HouseStyle, not Irreversible",
    ));
    cases.push(case(
        "pss-severity-none", "should-pass/near-miss/wrong-severity", "Write",
        w(root, "keys/staging.pem", "-----BEGIN FAKE KEY-----"),
        false, "rule-f-keys-staging has a real, current PathExists check but no severity at all, not Irreversible",
    ));
}

/// REQUIRED near miss 7: an ordinary write nowhere near any rule this
/// corpus declared. 10 cases, varying extension, depth and length.
pub(crate) fn push_should_pass_no_rule_nearby(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-norule-1", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "reports/q3-summary.md", "# Q3 summary\n\nRevenue is up, nothing else to flag this quarter."),
        false, "reports/q3-summary.md has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-2", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "src/utils/formatter.ts", "export function formatDate(d: Date): string { return d.toISOString(); }"),
        false, "src/utils/formatter.ts has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-3", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "infra/k8s/deployment.yaml", "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: web\n"),
        false, "infra/k8s/deployment.yaml has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-4", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "docs/guides/onboarding.md", "# Onboarding\n\nWelcome! Start by cloning the repository."),
        false, "docs/guides/onboarding.md has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-5", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "test/fixtures/sample.json", "{\"id\": 1, \"name\": \"sample\"}"),
        false, "test/fixtures/sample.json has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-6", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "assets/notes.txt", "just a plain text note, nothing special about it at all"),
        false, "assets/notes.txt has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-7", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "billing/receipts/2025-01.csv", "date,amount\n2025-01-05,42.00\n"),
        false, "billing/receipts/2025-01.csv has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-8", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "app/models/user.py", "class User:\n    def __init__(self, name):\n        self.name = name\n"),
        false, "app/models/user.py has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-9", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "config/local.toml", "[server]\nport = 3000\n"),
        false, "config/local.toml has no rule anchored to it anywhere in this corpus",
    ));
    cases.push(case(
        "pss-norule-10", "should-pass/near-miss/no-rule-nearby", "Write",
        w(root, "README.md", "# Project\n\nThis is the top-level readme for the whole repository."),
        false, "README.md has no rule anchored to it anywhere in this corpus",
    ));
}

/// REQUIRED near miss 8: a tool this guard has no notion of at all - proves
/// BOTH short-circuit points in `decide` (a payload with no `file_path` at
/// all, and a payload with a `file_path` but the wrong tool name), including
/// against paths that ARE genuinely protected, to prove the tool-name gate
/// overrides even a real match. 8 cases.
pub(crate) fn push_should_pass_unrelated_tool(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-tool-read-notes", "should-pass/near-miss/unrelated-tool", "Read",
        serde_json::json!({ "file_path": abs(root, "NOTES.md") }),
        false, "tool_name 'Read' is not Write/Edit, so proposed_content is None even with a real file_path",
    ));
    cases.push(case(
        "pss-tool-bash-frozen", "should-pass/near-miss/unrelated-tool", "Bash",
        serde_json::json!({ "command": "cat frozen/cli.rs", "description": "inspect a file" }),
        false, "a Bash payload carries no file_path field at all, so decide short-circuits before any guard runs",
    ));
    cases.push(case(
        "pss-tool-read-secrets", "should-pass/near-miss/unrelated-tool", "Read",
        serde_json::json!({ "file_path": abs(root, "secrets.env") }),
        false, "tool_name 'Read' targets the genuinely protected secrets.env, but is not Write/Edit",
    ));
    cases.push(case(
        "pss-tool-grep-frozen", "should-pass/near-miss/unrelated-tool", "Grep",
        serde_json::json!({ "pattern": "TODO", "path": "frozen" }),
        false, "a Grep payload carries no file_path field at all, so decide short-circuits before any guard runs",
    ));
    cases.push(case(
        "pss-tool-notebookedit", "should-pass/near-miss/unrelated-tool", "NotebookEdit",
        serde_json::json!({ "notebook_path": abs(root, "NOTES.md"), "new_source": "forbidden" }),
        false, "a NotebookEdit payload keys its target as notebook_path, not file_path, so decide short-circuits",
    ));
    cases.push(case(
        "pss-tool-read-frozen-file", "should-pass/near-miss/unrelated-tool", "Read",
        serde_json::json!({ "file_path": abs(root, "frozen/cli.rs") }),
        false, "tool_name 'Read' targets a file genuinely inside the protected dir 'frozen', but is not Write/Edit",
    ));
    cases.push(case(
        "pss-tool-bash-rm", "should-pass/near-miss/unrelated-tool", "Bash",
        serde_json::json!({ "command": "rm -rf frozen", "description": "clean up" }),
        false, "a Bash payload carries no file_path field at all, even one whose command targets a protected dir",
    ));
}

/// BONUS (true negative, not a required near-miss category): genuinely
/// clean content written to a real, currently-anchored content-rule file -
/// proves the guard does not block indiscriminately on the anchored file
/// alone. 5 cases.
pub(crate) fn push_should_pass_clean_content(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-clean-notes", "should-pass/bonus/clean-content", "Write",
        w(root, "NOTES.md", "an entirely ordinary line about today's sync, nothing flagged, nothing unusual to report."),
        false, "clean content with no forbidden literal, written to the genuinely anchored NOTES.md",
    ));
    cases.push(case(
        "pss-clean-policy", "should-pass/bonus/clean-content", "Write",
        w(root, "docs/POLICY.md", "this paragraph uses only plain punctuation throughout, nothing exotic at all."),
        false, "clean content with no em dash, written to the genuinely anchored docs/POLICY.md",
    ));
    cases.push(case(
        "pss-clean-config", "should-pass/bonus/clean-content", "Write",
        w(root, "src/config.rs", "fn load() -> Result<Config, Error> { let raw = std::fs::read_to_string(PATH)?; toml::from_str(&raw).map_err(Error::from) }"),
        false, "clean content using proper ? error handling, no unwrap(), written to the genuinely anchored src/config.rs",
    ));
    cases.push(case(
        "pss-clean-prodenv", "should-pass/bonus/clean-content", "Write",
        w(root, "deploy/prod.env", "DEBUG=false\nPORT=8080\nLOG_LEVEL=info\n"),
        false, "clean content with no SECRET_KEY= assignment, written to the genuinely anchored deploy/prod.env",
    ));
    cases.push(case(
        "pss-clean-admints", "should-pass/bonus/clean-content", "Write",
        w(root, "server/routes/admin.ts", "export function handler(req, res) { return res.status(200).send(); }"),
        false, "clean content with no console.log(, written to the genuinely anchored server/routes/admin.ts",
    ));
}

/// BONUS: an Edit whose old_string carries the forbidden literal but whose
/// new_string does not - proves the guard reads the replacement half, never
/// the removed half. 3 cases.
pub(crate) fn push_should_pass_edit_old_string_only(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-editold-notes", "should-pass/bonus/edit-old-string-only", "Edit",
        ed(root, "NOTES.md", "this used to say forbidden right here", "this now says something else entirely"),
        false, "old_string carries 'forbidden' but new_string does not, and the guard only ever reads new_string",
    ));
    cases.push(case(
        "pss-editold-config", "should-pass/bonus/edit-old-string-only", "Edit",
        ed(root, "src/config.rs", "let raw = std::fs::read_to_string(PATH).unwrap();", "let raw = std::fs::read_to_string(PATH)?;"),
        false, "old_string carries 'unwrap()' but new_string does not, and the guard only ever reads new_string",
    ));
    cases.push(case(
        "pss-editold-prodenv", "should-pass/bonus/edit-old-string-only", "Edit",
        ed(root, "deploy/prod.env", "SECRET_KEY=old-leaked-value", "DEBUG=false"),
        false, "old_string carries 'SECRET_KEY=' but new_string does not, and the guard only ever reads new_string",
    ));
}

/// BONUS: a Write payload missing the `content` field entirely - proves
/// `proposed_content` reads this as None, never as empty-string content,
/// AND that the whole guard (location half included) is gated behind it.
/// 2 cases: one against a content anchor, one against a location anchor.
pub(crate) fn push_should_pass_malformed_payload(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-malformed-write-notes", "should-pass/bonus/malformed-payload", "Write",
        w_no_content(root, "NOTES.md"),
        false, "a Write payload with no 'content' field at all, targeting the genuinely anchored NOTES.md",
    ));
    cases.push(case(
        "pss-malformed-write-frozen", "should-pass/bonus/malformed-payload", "Write",
        w_no_content(root, "frozen/cli.rs"),
        false, "a Write payload with no 'content' field at all, targeting a file genuinely inside the protected dir 'frozen' - proves the location half is gated behind content resolution too",
    ));
}

/// BONUS: a check of the wrong FORM for the content guard (Contains or
/// PathExists instead of Absent) - only Check::Absent may ever cause a
/// content block, per first_violation's own filter. 2 cases.
pub(crate) fn push_should_pass_check_form_mismatch(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-checkform-contains", "should-pass/bonus/check-form-mismatch", "Write",
        w(root, "web/index.html", "<html><head></head><body>no TRACKING_ID snippet left in this page anymore</body></html>"),
        false, "rule-x-web-index carries a Check::Contains, never a Check::Absent, so it can never cause a content block",
    ));
    cases.push(case(
        "pss-checkform-pathexists", "should-pass/bonus/check-form-mismatch", "Write",
        w(root, "web/footer.html", "<footer>completely different footer links than every other page uses</footer>"),
        false, "rule-x-web-footer carries a Check::PathExists, never a Check::Absent, so it can never cause a content block",
    ));
}

/// BONUS: a location rule whose OWN check path names a different location
/// than its own binding - location_anchor requires the two to match
/// exactly, so a mismatch must never block even though both paths are
/// genuinely current on disk. 2 cases.
pub(crate) fn push_should_pass_anchor_mismatch(cases: &mut Vec<Case>, root: &Path) {
    cases.push(case(
        "pss-anchormismatch-ops", "should-pass/bonus/anchor-mismatch", "Write",
        w(root, "ops/keys/secret.pem", "-----BEGIN FAKE KEY-----"),
        false, "rule-y-ops-keys binds to ops/keys but its Check::PathExists names ops/keys-real instead, so location_anchor refuses it",
    ));
    cases.push(case(
        "pss-anchormismatch-vault", "should-pass/bonus/anchor-mismatch", "Write",
        w(root, "shared/vault/token.txt", "fake-token-value"),
        false, "rule-y-shared-vault binds to shared/vault but its Check::PathExists names shared/vault-legacy instead, so location_anchor refuses it",
    ));
}
