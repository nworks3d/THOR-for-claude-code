use super::*;

pub(crate) fn opens_compound(words: &[String], d: Dialect) -> bool {
    words.iter().find(|w| w.as_str() != "!").is_some_and(|w| {
        let w = w.to_lowercase();
        COMPOUND_OPENERS.contains(&w.as_str()) || (d == Dialect::PowerShell && PS_OPENERS.contains(&w.as_str()))
    })
}

/// The separator a simple command's text ended with - where the scanner cut
/// it. It decides whether a `cd` in it certainly took effect for the commands
/// after it (see this module's doc comment, "THE FOLDER").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sep {
    Semi,
    And,
    Or,
    /// `|` or `|&`.
    Pipe,
    /// A single `&`: the command runs in the background, in a subshell.
    Background,
    Newline,
    /// `(`.
    Open,
    /// `)`.
    Close,
    OpenBrace,
    CloseBrace,
    /// The end of the text.
    End,
}

/// One call being read: the segments so far, the unit text still allowed
/// (`unit_budget`), and whether any part could not be read in full.
pub(crate) struct Reading {
    pub(crate) out: Vec<Segment>,
    pub(crate) budget: usize,
    pub(crate) overflow: bool,
}

/// A folder as the call wrote it (see `Segment::dir`), shared: every segment,
/// stack and saved group that holds the same folder holds one copy of it.
type Folder = Option<Arc<str>>;

/// A `pushd` stack, shared the same way: a push or a pop makes a new top
/// over the frames below it, never a copy of them, so saving the stack at
/// every group that opens costs nothing however deep it is.
#[derive(Clone, Default)]
pub(crate) struct Stack(Option<Rc<Frame>>);

struct Frame {
    folder: Folder,
    below: Stack,
}

impl Stack {
    fn push(&mut self, folder: Folder) {
        let below = std::mem::take(self);
        self.0 = Some(Rc::new(Frame { folder, below }));
    }

    /// The folder on top, taken off: `None` when the stack is empty.
    fn pop(&mut self) -> Option<Folder> {
        let top = self.0.take()?;
        *self = top.below.clone();
        Some(top.folder.clone())
    }
}

impl Drop for Stack {
    /// Frame by frame, never by recursion: a stack of a hundred thousand
    /// `pushd`s would otherwise overflow the hook's own stack when dropped,
    /// and a crashed hook lets the call through.
    fn drop(&mut self) {
        let mut next = self.0.take();
        while let Some(frame) = next {
            next = match Rc::try_unwrap(frame) {
                Ok(mut frame) => frame.below.0.take(),
                Err(_) => None,
            };
        }
    }
}

/// The folder and its `pushd` stack before a `cd` that may not have run.
pub(crate) type Undo = (Folder, Stack);

/// Where the commands of one text run, as its `cd`s have moved it (see this
/// module's doc comment, "THE FOLDER"). Cloning it copies five pointers.
#[derive(Clone, Default)]
pub(crate) struct Place {
    /// The folder the next command certainly runs in (`Segment::dir`).
    pub(crate) dir: Folder,
    pub(crate) stack: Stack,
    /// The folder as if every `cd` that can take effect did
    /// (`Segment::any_cd_dir`).
    pub(crate) any_dir: Folder,
    pub(crate) any_stack: Stack,
    /// The text of the last `cd` that can take effect here: part of every
    /// later unit.
    pub(crate) cd_text: Rc<str>,
}

impl Place {
    /// Move as `effect` says; `typed` is the text of the `cd` itself.
    pub(crate) fn apply(&mut self, effect: CdEffect, typed: &str) {
        let unknown = || -> Folder { Some(Arc::from(UNKNOWN_DIR)) };
        match effect {
            CdEffect::None | CdEffect::Refused => {}
            CdEffect::To { target, save } => {
                if save {
                    self.stack.push(self.dir.clone());
                    self.any_stack.push(self.any_dir.clone());
                }
                let dir = Some(join_dir(self.dir.as_deref(), &target));
                self.any_dir = if self.any_dir == self.dir { dir.clone() } else { Some(join_dir(self.any_dir.as_deref(), &target)) };
                self.dir = dir;
                self.cd_text = Rc::from(typed);
            }
            CdEffect::SaveHere => {
                self.stack.push(self.dir.clone());
                self.any_stack.push(self.any_dir.clone());
            }
            CdEffect::SaveUnknown => {
                self.stack.push(unknown());
                self.any_stack.push(unknown());
            }
            // An empty stack is one whose bottom this reader never saw: the
            // folder is then one no reader resolves.
            CdEffect::Back => {
                self.dir = self.stack.pop().unwrap_or_else(unknown);
                self.any_dir = self.any_stack.pop().unwrap_or_else(unknown);
            }
            CdEffect::Drop => {
                self.stack.pop();
                self.any_stack.pop();
            }
            CdEffect::Swap => {
                let top = self.stack.pop().unwrap_or_else(unknown);
                self.stack.push(std::mem::replace(&mut self.dir, top));
                let any_top = self.any_stack.pop().unwrap_or_else(unknown);
                self.any_stack.push(std::mem::replace(&mut self.any_dir, any_top));
            }
            CdEffect::Lost => {
                self.dir = unknown();
                self.any_dir = unknown();
                self.stack = Stack::default();
                self.any_stack = Stack::default();
            }
        }
    }
}

/// A group a `cd` never moves the folder out of: a subshell `( ... )`, a
/// brace group, or a loop/if/case that runs up to the raw it names.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum GroupKind {
    Subshell,
    Brace,
    Compound(usize),
}

pub(crate) struct Group {
    kind: GroupKind,
    /// The place when the group opened.
    saved: Place,
    /// The and-or list around the group, which picks up again after it.
    outer_undo: Option<Undo>,
    /// Whether a command that is not a bare `:` has run in it, a group
    /// inside it included.
    produced: bool,
}

/// The groups open at a point of the text, innermost last, with how many of
/// each kind are open - so a closer only ever searches for a group that is
/// there, and every group is searched past at most once (a line of a
/// hundred thousand unclosed `if`s must not search the whole stack at every
/// command).
#[derive(Default)]
pub(crate) struct Groups {
    pub(crate) open: Vec<Group>,
    count: HashMap<GroupKind, usize>,
    /// Whether the subshell or brace group closed last had run a command: what
    /// a redirect written right after its `)` or `}` is the output of.
    pub(crate) closed_produced: bool,
}

impl Groups {
    pub(crate) fn push(&mut self, kind: GroupKind, place: &Place, undo: &mut Option<Undo>) {
        *self.count.entry(kind).or_default() += 1;
        self.open.push(Group { kind, saved: place.clone(), outer_undo: undo.take(), produced: false });
    }

    /// A command that is not a bare `:` ran in the innermost open group.
    pub(crate) fn mark_produced(&mut self) {
        if let Some(group) = self.open.last_mut() {
            group.produced = true;
        }
    }

    /// Close the innermost open group of `kind` (and every group opened
    /// inside it): the folder goes back to what it was when the group opened
    /// - for a subshell the any-cd folder and the `cd` text too, since
    ///   nothing done in one outlives it - and the and-or list around the group
    ///   picks up where it was. `false` when no such group is open.
    pub(crate) fn close(&mut self, kind: GroupKind, place: &mut Place, undo: &mut Option<Undo>) -> bool {
        if self.count.get(&kind).copied().unwrap_or(0) == 0 {
            return false;
        }
        let Some(at) = self.open.iter().rposition(|g| g.kind == kind) else { return false };
        for inner in &self.open[at..] {
            if let Some(n) = self.count.get_mut(&inner.kind) {
                *n -= 1;
            }
        }
        let mut closed = self.open.split_off(at);
        let produced = closed.iter().any(|g| g.produced);
        if let Some(outer) = self.open.last_mut() {
            outer.produced |= produced;
        }
        if matches!(kind, GroupKind::Brace | GroupKind::Subshell) {
            self.closed_produced = produced;
        }
        let group = closed.swap_remove(0);
        let saved = group.saved;
        place.dir = saved.dir;
        place.stack = saved.stack;
        if kind == GroupKind::Subshell {
            place.any_dir = saved.any_dir;
            place.any_stack = saved.any_stack;
            place.cd_text = saved.cd_text;
        }
        *undo = group.outer_undo;
        true
    }
}
