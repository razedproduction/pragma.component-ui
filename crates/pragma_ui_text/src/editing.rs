//! The editing model (`docs/architecture.md` §9, DECISIONS.md #54): a rope buffer and the
//! single-line editor the text field is built on.
//!
//! [`Rope`] is a B-tree of text chunks whose branches cache byte, char and line counts, so that
//! edits and index conversions cost `O(log n)` in the document size — the buffer a log viewer
//! or a script editor needs — while a short field stays a single leaf. [`TextEditor`] adds a
//! cursor and a selection that move by grapheme clusters (UAX #29) and words, insertion with
//! filters and a length limit, and undo/redo with coalescing. IME composition joins in roadmap
//! M5.

use core::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

const MAX_LEAF: usize = 512;
const MAX_CHILDREN: usize = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Info {
    bytes: usize,
    chars: usize,
    lines: usize,
}

impl Info {
    fn of(s: &str) -> Self {
        Self {
            bytes: s.len(),
            chars: s.chars().count(),
            lines: s.bytes().filter(|&b| b == b'\n').count(),
        }
    }

    fn add(self, o: Self) -> Self {
        Self {
            bytes: self.bytes + o.bytes,
            chars: self.chars + o.chars,
            lines: self.lines + o.lines,
        }
    }
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(String),
    Branch(Vec<(Info, Node)>),
}

impl Node {
    fn info(&self) -> Info {
        match self {
            Self::Leaf(s) => Info::of(s),
            Self::Branch(c) => c.iter().fold(Info::default(), |a, (i, _)| a.add(*i)),
        }
    }

    fn depth(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch(c) => 1 + c.iter().map(|(_, n)| n.depth()).max().unwrap_or(0),
        }
    }

    /// Inserts `text` at byte `at` (a char boundary); returns new siblings to place after
    /// this node when it split.
    fn insert(&mut self, at: usize, text: &str) -> Vec<Node> {
        match self {
            Self::Leaf(s) => {
                s.insert_str(at.min(s.len()), text);
                if s.len() <= MAX_LEAF {
                    return Vec::new();
                }
                let mut parts = split_chunks(s);
                let first = if parts.is_empty() {
                    String::new()
                } else {
                    parts.remove(0)
                };
                *s = first;
                parts.into_iter().map(Node::Leaf).collect()
            }
            Self::Branch(children) => {
                let mut offset = 0;
                let mut idx = children.len().saturating_sub(1);
                for (i, (info, _)) in children.iter().enumerate() {
                    if at <= offset + info.bytes {
                        idx = i;
                        break;
                    }
                    offset += info.bytes;
                }
                let extra = match children.get_mut(idx) {
                    Some((info, child)) => {
                        let extra = child.insert(at - offset, text);
                        *info = child.info();
                        extra
                    }
                    None => {
                        children.push((Info::of(text), Node::Leaf(text.to_owned())));
                        Vec::new()
                    }
                };
                for (k, n) in extra.into_iter().enumerate() {
                    children.insert(idx + 1 + k, (n.info(), n));
                }
                let mut out = Vec::new();
                while children.len() > MAX_CHILDREN {
                    let tail = children.split_off(MAX_CHILDREN / 2);
                    out.push(Node::Branch(tail));
                }
                // Keep sibling order: the splits were taken from the end backwards.
                if out.len() > 1 {
                    let mut ordered = Vec::new();
                    let mut rest: Vec<(Info, Node)> = Vec::new();
                    for n in out.into_iter().rev() {
                        if let Node::Branch(c) = n {
                            rest.extend(c);
                        }
                    }
                    for chunk in rest.chunks(MAX_CHILDREN / 2) {
                        ordered.push(Node::Branch(chunk.to_vec()));
                    }
                    return ordered;
                }
                out
            }
        }
    }

    /// Removes the bytes `range` (char boundaries, relative to this node).
    fn remove(&mut self, range: Range<usize>) {
        match self {
            Self::Leaf(s) => {
                let end = range.end.min(s.len());
                let start = range.start.min(end);
                s.replace_range(start..end, "");
            }
            Self::Branch(children) => {
                let mut offset = 0;
                for (info, child) in children.iter_mut() {
                    let (cs, ce) = (offset, offset + info.bytes);
                    offset = ce;
                    let s = range.start.max(cs);
                    let e = range.end.min(ce);
                    if s < e {
                        child.remove(s - cs..e - cs);
                        *info = child.info();
                    }
                }
                children.retain(|(i, _)| i.bytes > 0);
            }
        }
    }

    fn push_str(&self, out: &mut String) {
        match self {
            Self::Leaf(s) => out.push_str(s),
            Self::Branch(c) => c.iter().for_each(|(_, n)| n.push_str(out)),
        }
    }
}

/// Splits a string into chunks of at most `MAX_LEAF` bytes at char boundaries.
fn split_chunks(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while rest.len() > MAX_LEAF {
        let mut cut = MAX_LEAF / 2;
        while !rest.is_char_boundary(cut) {
            cut += 1;
        }
        let (a, b) = rest.split_at(cut);
        out.push(a.to_owned());
        rest = b;
    }
    out.push(rest.to_owned());
    out
}

/// A rope: text in a B-tree of chunks with byte, char and line counts in its branches.
///
/// ```
/// use pragma_ui_text::editing::Rope;
///
/// let mut r = Rope::from_text("hello world");
/// r.insert(5, ",");
/// r.remove(6..12);
/// assert_eq!(r.to_string(), "hello,");
/// assert_eq!((r.len_bytes(), r.len_chars(), r.len_lines()), (6, 6, 1));
/// let big: String = "строка\n".repeat(1000);
/// let r = Rope::from_text(&big);
/// assert_eq!(r.len_lines(), 1001);
/// assert_eq!(r.char_to_byte(7), "строка\n".len());
/// ```
#[derive(Debug, Clone)]
pub struct Rope {
    root: Node,
}

impl Default for Rope {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Display for Rope {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut s = String::new();
        self.root.push_str(&mut s);
        f.write_str(&s)
    }
}

impl Rope {
    /// An empty rope.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            root: Node::Leaf(String::new()),
        }
    }

    /// A rope holding `s`.
    #[must_use]
    pub fn from_text(s: &str) -> Self {
        let mut r = Self::new();
        r.insert(0, s);
        r
    }

    /// The length in bytes.
    #[must_use]
    pub fn len_bytes(&self) -> usize {
        self.root.info().bytes
    }

    /// The length in chars.
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.root.info().chars
    }

    /// The number of lines (line breaks plus one).
    #[must_use]
    pub fn len_lines(&self) -> usize {
        self.root.info().lines + 1
    }

    /// Whether the rope is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len_bytes() == 0
    }

    /// The tree's depth (for tests: it stays logarithmic).
    #[must_use]
    pub fn depth(&self) -> usize {
        self.root.depth()
    }

    /// Inserts `text` at byte `at`, rounded down to a char boundary and clamped.
    pub fn insert(&mut self, at: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let at = self.floor_boundary(at);
        // Insert large text in leaf-sized pieces so that the tree stays balanced.
        let mut pos = at;
        for chunk in split_chunks(text) {
            let extra = self.root.insert(pos, &chunk);
            pos += chunk.len();
            if !extra.is_empty() {
                let old = core::mem::replace(&mut self.root, Node::Leaf(String::new()));
                let mut children = vec![(old.info(), old)];
                children.extend(extra.into_iter().map(|n| (n.info(), n)));
                let mut root = Node::Branch(Vec::new());
                if children.len() > MAX_CHILDREN {
                    let groups: Vec<_> = children
                        .chunks(MAX_CHILDREN / 2)
                        .map(|c| {
                            let n = Node::Branch(c.to_vec());
                            (n.info(), n)
                        })
                        .collect();
                    root = Node::Branch(groups);
                } else if let Node::Branch(c) = &mut root {
                    *c = children;
                }
                self.root = root;
            }
        }
    }

    /// Removes the bytes in `range`, rounded to char boundaries and clamped.
    pub fn remove(&mut self, range: Range<usize>) {
        let start = self.floor_boundary(range.start);
        let end = self.floor_boundary(range.end.max(range.start));
        if start < end {
            self.root.remove(start..end);
            // Collapse a root with one child.
            while let Node::Branch(c) = &mut self.root {
                match c.len() {
                    0 => self.root = Node::Leaf(String::new()),
                    1 => {
                        if let Some((_, n)) = c.pop() {
                            self.root = n;
                        }
                    }
                    _ => break,
                }
            }
        }
    }

    /// The byte offset of char `index` (clamped to the end).
    #[must_use]
    pub fn char_to_byte(&self, index: usize) -> usize {
        let mut node = &self.root;
        let (mut bytes, mut chars) = (0, 0);
        loop {
            match node {
                Node::Leaf(s) => {
                    return bytes
                        + s.char_indices()
                            .nth(index - chars)
                            .map_or(s.len(), |(b, _)| b);
                }
                Node::Branch(c) => {
                    let mut next = None;
                    for (info, child) in c {
                        if index < chars + info.chars {
                            next = Some(child);
                            break;
                        }
                        chars += info.chars;
                        bytes += info.bytes;
                    }
                    match next {
                        Some(n) => node = n,
                        None => return bytes,
                    }
                }
            }
        }
    }

    /// The largest char boundary at or below byte `at`.
    #[must_use]
    pub fn floor_boundary(&self, at: usize) -> usize {
        let mut node = &self.root;
        let mut base = 0;
        let at = at.min(self.len_bytes());
        loop {
            match node {
                Node::Leaf(s) => {
                    let mut i = (at - base).min(s.len());
                    while i > 0 && !s.is_char_boundary(i) {
                        i -= 1;
                    }
                    return base + i;
                }
                Node::Branch(c) => {
                    let mut next = None;
                    for (info, child) in c {
                        if at < base + info.bytes {
                            next = Some(child);
                            break;
                        }
                        base += info.bytes;
                    }
                    match next {
                        Some(n) => node = n,
                        None => return base,
                    }
                }
            }
        }
    }

    /// Writes the text into `out` (cleared first), reusing its memory.
    pub fn write_to(&self, out: &mut String) {
        out.clear();
        self.root.push_str(out);
    }
}

/// Characters a field accepts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputFilter {
    /// Any text; line breaks become spaces in a single-line editor.
    #[default]
    Any,
    /// Digits, one leading minus, one decimal point.
    Numeric,
}

#[derive(Debug, Clone)]
struct Snapshot {
    text: String,
    cursor: usize,
    anchor: usize,
}

/// What an edit asks of the owner: text for the clipboard, or a paste.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditOutcome {
    /// The text changed.
    pub changed: bool,
    /// The cursor or selection moved.
    pub moved: bool,
    /// Put this on the clipboard (copy, cut).
    pub copy: Option<String>,
    /// The clipboard's text is wanted (paste): answer with [`TextEditor::insert`].
    pub paste: bool,
}

/// A single-line editor on a [`Rope`]: cursor and selection by grapheme clusters and words,
/// filters, a length limit, undo and redo.
///
/// ```
/// use pragma_ui_text::editing::{EditKey, TextEditor};
///
/// let mut ed = TextEditor::new("Привет");
/// ed.apply(EditKey::End, false);
/// ed.insert(", мир");
/// ed.apply(EditKey::WordLeft, true); // select "мир"
/// assert_eq!(ed.selected_text(), "мир");
/// ed.insert("world");
/// assert_eq!(ed.text(), "Привет, world");
/// ed.undo();
/// assert_eq!(ed.text(), "Привет, мир");
/// ```
#[derive(Debug, Clone)]
pub struct TextEditor {
    rope: Rope,
    text: String,
    cursor: usize,
    anchor: usize,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    coalesce: bool,
    max_chars: Option<usize>,
    filter: InputFilter,
}

/// An editing command, from keys the owner maps (the text field maps arrows, Home/End,
/// Backspace/Delete, Ctrl+A/C/X/V/Z/Y).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditKey {
    /// One grapheme left.
    Left,
    /// One grapheme right.
    Right,
    /// To the previous word start.
    WordLeft,
    /// To the next word end.
    WordRight,
    /// To the start.
    Home,
    /// To the end.
    End,
    /// Delete the selection or the grapheme before the cursor.
    Backspace,
    /// Delete the selection or the grapheme after the cursor.
    Delete,
    /// Delete the word before the cursor.
    BackspaceWord,
    /// Select everything.
    SelectAll,
    /// Copy the selection.
    Copy,
    /// Cut the selection.
    Cut,
    /// Ask for the clipboard.
    Paste,
    /// Undo.
    Undo,
    /// Redo.
    Redo,
}

const MAX_UNDO: usize = 100;

impl TextEditor {
    /// An editor holding `text` with the cursor at its end.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let rope = Rope::from_text(text);
        let mut s = String::new();
        rope.write_to(&mut s);
        let end = s.len();
        Self {
            rope,
            text: s,
            cursor: end,
            anchor: end,
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce: false,
            max_chars: None,
            filter: InputFilter::Any,
        }
    }

    /// Limits the length in chars.
    pub fn set_max_chars(&mut self, max: Option<usize>) {
        self.max_chars = max;
    }

    /// Sets the input filter.
    pub fn set_filter(&mut self, filter: InputFilter) {
        self.filter = filter;
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The rope.
    #[must_use]
    pub const fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The cursor's byte offset.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// The selection as a byte range (empty when nothing is selected).
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// The selected text.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        self.text.get(self.selection()).unwrap_or_default()
    }

    /// Replaces the whole text (not undoable: the owner changed the value), keeping the
    /// cursor where possible.
    pub fn set_text(&mut self, text: &str) {
        if text == self.text {
            return;
        }
        self.rope = Rope::from_text(text);
        self.rope.write_to(&mut self.text);
        self.cursor = self.floor(self.cursor.min(self.text.len()));
        self.anchor = self.floor(self.anchor.min(self.text.len()));
        self.undo.clear();
        self.redo.clear();
        self.coalesce = false;
    }

    /// Places the cursor at byte `at` (rounded to a grapheme boundary); with `select`, the
    /// anchor stays.
    pub fn set_cursor(&mut self, at: usize, select: bool) {
        self.cursor = self.floor(at.min(self.text.len()));
        if !select {
            self.anchor = self.cursor;
        }
        self.coalesce = false;
    }

    fn floor(&self, at: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .take_while(|&i| i <= at)
            .last()
            .map_or(0, |i| {
                if at >= self.text.len() {
                    self.text.len()
                } else {
                    i
                }
            })
    }

    fn prev_grapheme(&self, at: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .take_while(|&i| i < at)
            .last()
            .unwrap_or(0)
    }

    fn next_grapheme(&self, at: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i > at)
            .unwrap_or(self.text.len())
    }

    fn prev_word(&self, at: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .filter(|(i, w)| *i < at && w.chars().any(char::is_alphanumeric))
            .map(|(i, _)| i)
            .next_back()
            .unwrap_or(0)
    }

    fn next_word(&self, at: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .map(|(i, w)| (i + w.len(), w))
            .find(|(end, w)| *end > at && w.chars().any(char::is_alphanumeric))
            .map_or(self.text.len(), |(end, _)| end)
    }

    fn snapshot(&mut self, coalesce: bool) {
        if coalesce && self.coalesce {
            return;
        }
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.redo.clear();
        self.coalesce = coalesce;
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.rope.remove(range.clone());
        self.rope.insert(range.start, text);
        self.rope.write_to(&mut self.text);
        self.cursor = range.start + text.len();
        self.anchor = self.cursor;
    }

    /// Inserts typed or pasted text over the selection, filtered and limited. Returns whether
    /// the text changed.
    pub fn insert(&mut self, text: &str) -> bool {
        let sel = self.selection();
        let mut accepted = String::new();
        let mut room = self.max_chars.map_or(usize::MAX, |m| {
            let kept = self.text.chars().count()
                - self.text.get(sel.clone()).map_or(0, |s| s.chars().count());
            m.saturating_sub(kept)
        });
        let mut has_point = self.text.contains('.') && !self.selected_text().contains('.');
        for c in text.chars() {
            if room == 0 {
                break;
            }
            let c = if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            };
            if c.is_control() {
                continue;
            }
            let ok = match self.filter {
                InputFilter::Numeric => {
                    c.is_ascii_digit()
                        || (c == '-' && sel.start == 0 && accepted.is_empty())
                        || (c == '.' && !has_point)
                }
                _ => true,
            };
            if ok {
                if c == '.' {
                    has_point = true;
                }
                accepted.push(c);
                room -= 1;
            }
        }
        if accepted.is_empty() && sel.is_empty() {
            return false;
        }
        let word_boundary = accepted.contains(' ');
        self.snapshot(!word_boundary && sel.is_empty());
        self.replace(sel, &accepted);
        true
    }

    /// Applies an editing command; `select` extends the selection for movements.
    pub fn apply(&mut self, key: EditKey, select: bool) -> EditOutcome {
        let mut out = EditOutcome::default();
        let sel = self.selection();
        let before = (self.cursor, self.anchor);
        match key {
            EditKey::Left
            | EditKey::Right
            | EditKey::WordLeft
            | EditKey::WordRight
            | EditKey::Home
            | EditKey::End => {
                let target = match key {
                    EditKey::Left if !select && !sel.is_empty() => sel.start,
                    EditKey::Right if !select && !sel.is_empty() => sel.end,
                    EditKey::Left => self.prev_grapheme(self.cursor),
                    EditKey::Right => self.next_grapheme(self.cursor),
                    EditKey::WordLeft => self.prev_word(self.cursor),
                    EditKey::WordRight => self.next_word(self.cursor),
                    EditKey::Home => 0,
                    _ => self.text.len(),
                };
                self.cursor = target;
                if !select {
                    self.anchor = target;
                }
                self.coalesce = false;
            }
            EditKey::Backspace | EditKey::Delete | EditKey::BackspaceWord => {
                let range = if !sel.is_empty() {
                    sel
                } else {
                    match key {
                        EditKey::Backspace => self.prev_grapheme(self.cursor)..self.cursor,
                        EditKey::BackspaceWord => self.prev_word(self.cursor)..self.cursor,
                        _ => self.cursor..self.next_grapheme(self.cursor),
                    }
                };
                if !range.is_empty() {
                    self.snapshot(false);
                    self.replace(range, "");
                    out.changed = true;
                }
            }
            EditKey::SelectAll => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            EditKey::Copy | EditKey::Cut => {
                if !sel.is_empty() {
                    out.copy = Some(self.selected_text().to_owned());
                    if key == EditKey::Cut {
                        self.snapshot(false);
                        self.replace(sel, "");
                        out.changed = true;
                    }
                }
            }
            EditKey::Paste => out.paste = true,
            EditKey::Undo => out.changed = self.undo(),
            EditKey::Redo => out.changed = self.redo(),
        }
        out.moved = before != (self.cursor, self.anchor);
        out
    }

    /// Undoes the last edit. Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else {
            return false;
        };
        self.redo.push(Snapshot {
            text: core::mem::take(&mut self.text),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.rope = Rope::from_text(&s.text);
        self.text = s.text;
        self.cursor = s.cursor;
        self.anchor = s.anchor;
        self.coalesce = false;
        true
    }

    /// Redoes the last undone edit. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else {
            return false;
        };
        self.undo.push(Snapshot {
            text: core::mem::take(&mut self.text),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.rope = Rope::from_text(&s.text);
        self.text = s.text;
        self.cursor = s.cursor;
        self.anchor = s.anchor;
        self.coalesce = false;
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// The rope equals a `String` under any sequence of edits, and stays shallow.
        #[test]
        fn rope_matches_string(ops in proptest::collection::vec(
            (any::<bool>(), 0_usize..5000, 0_usize..300, "[a-zа-я\n ]{0,700}"), 1..60)
        ) {
            let mut rope = Rope::new();
            let mut model = String::new();
            for (ins, at, len, text) in ops {
                let floor = |s: &String, mut i: usize| { i = i.min(s.len()); while !s.is_char_boundary(i) { i -= 1; } i };
                if ins {
                    let at = floor(&model, at);
                    rope.insert(at, &text);
                    model.insert_str(at, &text);
                } else {
                    let s = floor(&model, at);
                    let e = floor(&model, s + len);
                    rope.remove(s..e);
                    model.replace_range(s..e, "");
                }
                prop_assert_eq!(rope.to_string(), model.clone());
                prop_assert_eq!(rope.len_chars(), model.chars().count());
                prop_assert_eq!(rope.len_lines(), model.matches('\n').count() + 1);
            }
            prop_assert!(rope.depth() <= 8, "depth {}", rope.depth());
        }
    }

    #[test]
    fn graphemes_words_and_filters() {
        let mut ed = TextEditor::new("e\u{301}x");
        ed.set_cursor(0, false);
        ed.apply(EditKey::Right, false);
        assert_eq!(ed.cursor(), 3); // over "e" + combining acute
        ed.apply(EditKey::Backspace, false);
        assert_eq!(ed.text(), "x");

        let mut ed = TextEditor::new("");
        ed.set_filter(InputFilter::Numeric);
        ed.set_max_chars(Some(5));
        ed.insert("-1a2.3.4\n5");
        assert_eq!(ed.text(), "-12.3");
        let out = ed.apply(EditKey::SelectAll, false);
        assert!(out.moved);
        let out = ed.apply(EditKey::Cut, false);
        assert_eq!(out.copy.as_deref(), Some("-12.3"));
        assert_eq!(ed.text(), "");
        assert!(ed.apply(EditKey::Undo, false).changed);
        assert_eq!(ed.text(), "-12.3");
        assert!(ed.apply(EditKey::Redo, false).changed);
        assert_eq!(ed.text(), "");
    }

    #[test]
    fn typing_coalesces_into_one_undo_step() {
        let mut ed = TextEditor::new("");
        for c in ["a", "b", "c"] {
            ed.insert(c);
        }
        ed.insert(" ");
        ed.insert("d");
        assert_eq!(ed.text(), "abc d");
        ed.undo();
        assert_eq!(ed.text(), "abc ");
        ed.undo();
        assert_eq!(ed.text(), "abc");
        ed.undo();
        assert_eq!(ed.text(), "");
    }
}
