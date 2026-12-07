//! The edit history of the cut list. Every change keeps the state before it, so
//! Undo brings a moved marker, a split, a join, a new title or even a new detection
//! back. Nothing is written to disk until "Save"; the history lives in memory and
//! belongs to the opened side (a new side starts a new history).
//!
//! The history is generic over the saved state so it can be tested with a simple
//! value; `SlicerApp` stores a `Doc` (the cut list, its titles and the detection
//! that produced it).

/// How many steps are kept. A whole side with twenty tracks needs about two
/// kilobytes per step.
pub const LIMIT: usize = 200;

#[derive(Debug, PartialEq)]
struct Entry<T> {
    state: T,
    /// What the person did to reach this state (empty for the first one).
    label: String,
}

#[derive(Debug, Default)]
pub struct History<T> {
    /// The states in order; the first one is the state after loading, nothing lies
    /// before it.
    states: Vec<Entry<T>>,
    /// Index of the current state.
    cursor: usize,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new() -> Self {
        Self { states: Vec::new(), cursor: 0 }
    }

    /// Forgets everything and starts with `state` as the first state.
    pub fn reset(&mut self, state: T) {
        self.states.clear();
        self.states.push(Entry { state, label: String::new() });
        self.cursor = 0;
    }

    pub fn current(&self) -> Option<&T> {
        self.states.get(self.cursor).map(|e| &e.state)
    }

    /// Records `state` as a new step when it differs from the current one. Steps
    /// that were undone are dropped. Returns whether a step was added.
    pub fn commit(&mut self, state: T, label: impl Into<String>) -> bool {
        if self.is_current(&state) {
            return false;
        }
        self.push(state, label.into())
    }

    /// Like `commit`, but when the current step has the same label it is replaced
    /// instead: many detection runs from one slider drag become one step.
    pub fn coalesce(&mut self, state: T, label: &str) -> bool {
        if self.is_current(&state) {
            return false;
        }
        if self.cursor > 0 && self.states[self.cursor].label == label {
            self.states[self.cursor].state = state;
            return true;
        }
        self.push(state, label.to_owned())
    }

    fn is_current(&self, state: &T) -> bool {
        self.states.get(self.cursor).is_some_and(|e| &e.state == state)
    }

    fn push(&mut self, state: T, label: String) -> bool {
        self.states.truncate(self.cursor + 1);
        self.states.push(Entry { state, label });
        if self.states.len() > LIMIT {
            self.states.remove(0);
        }
        self.cursor = self.states.len() - 1;
        true
    }

    /// Goes back one step: the state now current and the label of the step that
    /// was undone (None at the first state).
    pub fn undo(&mut self) -> Option<(&T, &str)> {
        if self.cursor == 0 {
            return None;
        }
        let undone = &self.states[self.cursor];
        self.cursor -= 1;
        Some((&self.states[self.cursor].state, undone.label.as_str()))
    }

    /// Goes forward one step that was undone before: the state now current and
    /// its label.
    pub fn redo(&mut self) -> Option<(&T, &str)> {
        let next = self.states.get(self.cursor + 1)?;
        self.cursor += 1;
        Some((&self.states[self.cursor].state, next.label.as_str()))
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.states.len()
    }

    /// The step Undo will take back (for the tooltip).
    pub fn undo_label(&self) -> Option<&str> {
        self.cursor.checked_sub(1).map(|_| self.states[self.cursor].label.as_str()).filter(|l| !l.is_empty())
    }

    /// The step Redo will bring back (for the tooltip).
    pub fn redo_label(&self) -> Option<&str> {
        self.states.get(self.cursor + 1).map(|e| e.label.as_str()).filter(|l| !l.is_empty())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.states.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{History, LIMIT};

    #[test]
    fn the_first_state_has_nothing_to_undo() {
        let mut h = History::new();
        assert!(!h.can_undo());
        h.reset(vec![1]);
        assert_eq!(h.current(), Some(&vec![1]));
        assert!(!h.can_undo() && !h.can_redo());
        assert!(h.undo().is_none());
    }

    #[test]
    fn a_change_becomes_a_step_and_an_unchanged_state_does_not() {
        let mut h = History::new();
        h.reset(vec![1, 2]);
        assert!(!h.commit(vec![1, 2], "nothing moved"));
        assert!(!h.can_undo());
        assert!(h.commit(vec![1, 3], "moved"));
        assert_eq!(h.undo_label(), Some("moved"));
    }

    #[test]
    fn undo_and_redo_walk_the_steps_in_order() {
        let mut h = History::new();
        h.reset(0);
        h.commit(1, "one");
        h.commit(2, "two");
        assert_eq!(h.undo(), Some((&1, "two")));
        assert_eq!(h.undo(), Some((&0, "one")));
        assert!(!h.can_undo());
        assert_eq!(h.redo_label(), Some("one"));
        assert_eq!(h.redo(), Some((&1, "one")));
        assert_eq!(h.redo(), Some((&2, "two")));
        assert!(!h.can_redo());
    }

    #[test]
    fn a_new_change_after_undo_drops_the_undone_steps() {
        let mut h = History::new();
        h.reset(0);
        h.commit(1, "one");
        h.commit(2, "two");
        h.undo();
        assert!(h.commit(3, "three"));
        assert!(!h.can_redo());
        assert_eq!(h.undo(), Some((&1, "three")));
        assert_eq!(h.redo(), Some((&3, "three")));
        assert_eq!(h.undo_label(), Some("three"));
        assert_eq!(h.undo(), Some((&1, "three")));
        assert_eq!(h.undo_label(), Some("one"));
    }

    #[test]
    fn coalescing_replaces_a_repeated_step_and_otherwise_adds_one() {
        let mut h = History::new();
        h.reset(0);
        h.commit(1, "moved");
        assert!(h.coalesce(2, "detected"));
        assert!(h.coalesce(3, "detected"));
        assert!(!h.coalesce(3, "detected"));
        assert_eq!(h.len(), 3);
        assert_eq!(h.current(), Some(&3));
        assert_eq!(h.undo(), Some((&1, "detected")));
        assert!(h.coalesce(4, "detected"));
        // "moved" is not the same step: a new one is added.
        assert_eq!(h.len(), 3);
        assert_eq!(h.undo(), Some((&1, "detected")));
        assert_eq!(h.undo(), Some((&0, "moved")));
    }

    #[test]
    fn the_first_steps_are_dropped_when_the_limit_is_reached() {
        let mut h = History::new();
        h.reset(0);
        for i in 1..=(LIMIT + 5) {
            h.commit(i as u32, "step");
        }
        assert_eq!(h.len(), LIMIT);
        assert_eq!(h.current(), Some(&((LIMIT + 5) as u32)));
        for _ in 0..(LIMIT - 1) {
            assert!(h.undo().is_some());
        }
        assert!(!h.can_undo());
        assert_eq!(h.current(), Some(&6));
    }
}
