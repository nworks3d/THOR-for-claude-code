use super::*;

// ------------------------------------------------------------------ matching

/// Whether `word`, lowercased, is `lower` - without building the lowercased
/// word (this runs for every anchor against every segment of a call).
fn eq_lower(word: &str, lower: &str) -> bool {
    word.chars().flat_map(char::to_lowercase).eq(lower.chars())
}

/// Whether the call's `word` is the anchor's `anchor` word (already lowercased).
///
/// A word that is a PATH (it holds a slash or a backslash) is compared with
/// both separators read as one: `tools\push.mjs` and `tools/push.mjs` name the
/// same file, and a Windows caller types the first where the anchor, written
/// once, holds the second. A leading `./` or `.\` on the call's word is the
/// same file too, so it is dropped when the anchor has none. Exact words, never
/// a glob and never a substring: `tools/pushx.mjs` and `other/push.mjs` are
/// other files.
fn word_eq(word: &str, anchor: &str) -> bool {
    if eq_lower(word, anchor) {
        return true;
    }
    let is_sep = |c: char| c == '/' || c == '\\';
    if !word.contains(is_sep) && !anchor.contains(is_sep) {
        return false;
    }
    let (word, anchor) = (slashed(word), slashed(anchor));
    let word = if anchor.starts_with("./") { word.as_str() } else { word.strip_prefix("./").unwrap_or(&word) };
    word == anchor
}

/// `text` as `word_eq` compares a path: lowercase, with one kind of separator.
fn slashed(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).map(|c| if c == '\\' { '/' } else { c }).collect()
}

pub(crate) fn prefix(words: &[String], anchor: &[String]) -> bool {
    words.len() >= anchor.len() && words.iter().zip(anchor).all(|(w, a)| word_eq(w, a))
}

/// An anchor, read once.
pub(crate) struct Anchor {
    /// Its words, lowercased.
    words: Vec<String>,
    /// Its first word when that word ends in `.exe` (directory dropped,
    /// lowercased): then only a call whose program is exactly that name is
    /// reached.
    exe: Option<String>,
    /// More than one simple command (it carries `&&`, `;`, `|`, `$(`...).
    compound: bool,
}

thread_local! {
    /// Every anchor read so far on this thread, so a call of many segments
    /// reads each anchor once, not once per segment.
    static ANCHORS: RefCell<HashMap<String, Rc<Anchor>>> = RefCell::new(HashMap::new());
}

/// `anchor`, read once per thread (`parse_anchor`).
fn anchor_of(anchor: &str) -> Rc<Anchor> {
    ANCHORS.with(|cache| {
        if let Some(read) = cache.borrow().get(anchor) {
            return Rc::clone(read);
        }
        let read = Rc::new(parse_anchor(anchor));
        let mut cache = cache.borrow_mut();
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(anchor.to_string(), Rc::clone(&read));
        read
    })
}

fn parse_anchor(anchor: &str) -> Anchor {
    // Backslash is literal in an anchor: a Windows path is written as typed.
    let (parsed, _) = Scanner::new(anchor, Dialect::PowerShell).run();
    let nonempty: Vec<&Raw> = parsed.iter().filter(|r| !r.words.is_empty()).collect();
    if nonempty.len() != 1 || !nonempty[0].subs.is_empty() {
        return Anchor { words: Vec::new(), exe: None, compound: true };
    }
    let words: Vec<String> = nonempty[0].words.iter().map(|w| w.to_lowercase()).collect();
    let exe = words.first().map(|w| w.rsplit(['/', '\\']).next().unwrap_or(w).to_string()).filter(|w| w.ends_with(".exe"));
    Anchor { words, exe, compound: false }
}

/// The old whole-text comparison, kept for an anchor that is itself more than
/// one simple command: its words are the first words of `raw`, as typed or
/// with a leading `sudo`, `NAME=value`, directory and `.exe` taken off.
fn raw_anchor_names(anchor: &str, raw: &str) -> bool {
    let anchor_words: Vec<String> = anchor.split_whitespace().map(str::to_lowercase).collect();
    if anchor_words.is_empty() {
        return false;
    }
    let first_words = |text: &str| -> Vec<String> {
        text.split_whitespace().take(anchor_words.len()).map(str::to_lowercase).collect()
    };
    if first_words(raw) == anchor_words {
        return true;
    }
    let mut words: Vec<&str> = raw.split_whitespace().collect();
    while let Some(first) = words.first() {
        if *first == "sudo" || (first.contains('=') && !first.starts_with('-')) {
            words.remove(0);
        } else {
            break;
        }
    }
    let mut stripped: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    if let Some(first) = stripped.first_mut() {
        let base = first.rsplit(['/', '\\']).next().unwrap_or(first).to_string();
        *first = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(&base).to_string();
    }
    first_words(&stripped.join(" ")) == anchor_words
}

/// The words of `seg` after `anchor`, when `anchor` reaches it; `None` when it
/// does not. For an anchor that is itself compound (whole-text comparison)
/// the rest is empty.
pub(crate) fn rest_after<'s>(anchor: &str, seg: &'s Segment) -> Option<&'s [String]> {
    rest_after_parsed(&anchor_of(anchor), anchor, seg)
}

pub(crate) fn rest_after_parsed<'s>(a: &Anchor, anchor: &str, seg: &'s Segment) -> Option<&'s [String]> {
    // A tool call's pseudo-segment is reached by the tool's own name, spelled
    // exactly: the anchor `grep` names the shell program, never the Grep tool.
    if seg.tool {
        // The field condition of `SendMessage to=<helper>` is judged by the caller
        // that has the call's fields; here the anchor names the tool.
        let tool = helper_condition(anchor).map_or(anchor.trim(), |(tool, _)| tool);
        return (seg.words.first().map(String::as_str) == Some(tool)).then(|| &seg.words[1..]);
    }
    if a.compound {
        return raw_anchor_names(anchor, &seg.raw).then_some(&seg.words[seg.words.len()..]);
    }
    if a.words.is_empty() {
        return None;
    }
    if seg.flat {
        return flat_rest(a, seg);
    }
    if let Some(exe) = &a.exe {
        let reached = seg.program == *exe && prefix(seg.head.get(1..).unwrap_or(&[]), &a.words[1..]);
        return reached.then(|| &seg.head[a.words.len().min(seg.head.len())..]);
    }
    if prefix(&seg.head, &a.words) {
        return Some(&seg.head[a.words.len()..]);
    }
    if prefix(&seg.words, &a.words) {
        return Some(&seg.words[a.words.len()..]);
    }
    None
}

/// The words of a flat segment after `a`, found wherever its words stand:
/// the first word compared as typed or without its folder and `.exe` (an
/// anchor written with `.exe` needs that exact program name), every other
/// word as typed, all ignoring case.
pub(crate) fn flat_rest<'s>(a: &Anchor, seg: &'s Segment) -> Option<&'s [String]> {
    let len = a.words.len();
    if seg.words.len() < len {
        return None;
    }
    (0..=seg.words.len() - len)
        .find(|&p| {
            let first = &seg.words[p];
            let first_ok = match &a.exe {
                Some(exe) => first.rsplit(['/', '\\']).next().is_some_and(|base| eq_lower(base, exe)),
                None => seg.head.get(p).is_some_and(|base| *base == a.words[0]) || eq_lower(first, &a.words[0]),
            };
            first_ok && seg.words[p + 1..p + len].iter().zip(&a.words[1..]).all(|(w, x)| word_eq(w, x))
        })
        .map(|p| &seg.words[p + len..])
}

/// Whether `anchor` reaches `seg`: its words are a prefix of the segment's
/// words as typed or of its head (see this module's doc comment, "THE HEAD"),
/// or - in a flat segment - stand anywhere in it.
pub fn anchor_reaches(anchor: &str, seg: &Segment) -> bool {
    rest_after(anchor, seg).is_some()
}

/// Whether `anchor` reaches any of `segs` (the anchor is read once).
pub fn reaches_any(anchor: &str, segs: &[Segment]) -> bool {
    let a = anchor_of(anchor);
    segs.iter().any(|s| rest_after_parsed(&a, anchor, s).is_some())
}

/// Where in a list of calls an anchor can only be found: the simple commands
/// are filed under the first word of their head and of their words, so asking
/// whether an anchor reaches ANY of many calls looks at the few commands that
/// start with its first word instead of at every one. What it answers is what
/// `reaches_any` over every call answers; only the commands that cannot be
/// filed (a tool call, a flat segment) are always looked at, and an anchor
/// that cannot be looked up by its first word (an `.exe`, a compound or empty
/// one, a first word that is not ASCII) looks at every command.
pub struct ReachIndex {
    /// Under a first word as `word_eq` compares it, and under that word without
    /// a leading `./`: (call, segment) of each command that starts with it.
    by_first_word: HashMap<String, Vec<(usize, usize)>>,
    /// The commands that are not filed by a first word.
    unfiled: Vec<(usize, usize)>,
    /// How many calls there are.
    calls: usize,
}

impl ReachIndex {
    /// Index the commands of `calls`, each call being a list of simple commands.
    pub fn new<'s>(calls: impl IntoIterator<Item = &'s [Segment]>) -> Self {
        let mut index = ReachIndex { by_first_word: HashMap::new(), unfiled: Vec::new(), calls: 0 };
        for (call, segs) in calls.into_iter().enumerate() {
            index.calls = call + 1;
            for (at, seg) in segs.iter().enumerate() {
                if seg.tool || seg.flat {
                    index.unfiled.push((call, at));
                    continue;
                }
                for first in [seg.head.first(), seg.words.first()].into_iter().flatten() {
                    let word = slashed(first);
                    if let Some(bare) = word.strip_prefix("./") {
                        index.by_first_word.entry(bare.to_string()).or_default().push((call, at));
                    }
                    index.by_first_word.entry(word).or_default().push((call, at));
                }
            }
        }
        index
    }

    /// Whether `anchor` reaches any command of the calls this index was built
    /// from; `call(n)` gives the n-th of them.
    pub fn reaches_any<'s>(&self, anchor: &str, call: impl Fn(usize) -> &'s [Segment]) -> bool {
        let a = anchor_of(anchor);
        let first = a.words.first().filter(|w| w.is_ascii() && !a.compound && a.exe.is_none());
        let Some(first) = first else {
            return (0..self.calls).any(|c| call(c).iter().any(|seg| rest_after_parsed(&a, anchor, seg).is_some()));
        };
        let filed = self.by_first_word.get(&slashed(first)).map(Vec::as_slice).unwrap_or_default();
        filed.iter().chain(&self.unfiled).any(|&(c, s)| rest_after_parsed(&a, anchor, &call(c)[s]).is_some())
    }
}
