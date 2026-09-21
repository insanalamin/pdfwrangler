//! What the writer must remember between `Device` calls.
//!
//! PDF has one `q`/`Q` stack for everything: transform, clip, colour, line
//! width. `Device` instead hands over a full transform with every call and
//! pushes clips and groups independently. So the writer keeps its own stack
//! and decides where the `q` and `Q` pairs go.
//!
//! The rule it follows is the simple one: each painting call is wrapped in
//! its own `q`/`Q`, so the transform it carries cannot leak into the next
//! call. Clips and groups are the exception, because they must outlive the
//! call that created them; those push a level that is closed later.

/// A level of the writer's own stack, mirroring one unclosed `q`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Opened by `clip_path`, closed by `pop_clip`.
    Clip,
    /// Opened by `begin_group`, closed by `end_group`.
    Group,
}

/// The open levels, outermost first.
#[derive(Debug, Default, Clone)]
pub struct StateStack {
    levels: Vec<Level>,
}

impl StateStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, level: Level) {
        self.levels.push(level);
    }

    /// Closes the innermost level of that kind if it is the innermost level
    /// at all. A mismatched pop answers `false` rather than unbalancing the
    /// stream: a reader given stray `Q` operators rejects the whole page.
    pub fn pop(&mut self, level: Level) -> bool {
        if self.levels.last() == Some(&level) {
            self.levels.pop();
            true
        } else {
            false
        }
    }

    pub fn depth(&self) -> usize {
        self.levels.len()
    }

    /// Everything still open, innermost first, for closing a page cleanly.
    pub fn drain(&mut self) -> Vec<Level> {
        let mut out = std::mem::take(&mut self.levels);
        out.reverse();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_close_in_order_and_a_mismatch_is_refused() {
        let mut s = StateStack::new();
        s.push(Level::Group);
        s.push(Level::Clip);
        assert_eq!(s.depth(), 2);
        assert!(!s.pop(Level::Group), "the clip is innermost, not the group");
        assert!(s.pop(Level::Clip));
        assert!(s.pop(Level::Group));
        assert_eq!(s.depth(), 0);
        assert!(!s.pop(Level::Clip), "nothing is open");
    }

    #[test]
    fn what_is_left_open_drains_innermost_first() {
        let mut s = StateStack::new();
        s.push(Level::Group);
        s.push(Level::Clip);
        assert_eq!(s.drain(), vec![Level::Clip, Level::Group]);
        assert_eq!(s.depth(), 0);
    }
}
