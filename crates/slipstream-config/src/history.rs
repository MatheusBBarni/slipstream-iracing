//! Snapshot-based undo/redo for the layout editor (EDIT-06).

use std::collections::VecDeque;

/// Undo steps kept by default (EDIT-06).
pub const HISTORY_LIMIT: usize = 50;

/// Undo/redo over whole-state snapshots. `push` records a new state; `undo` and `redo` move
/// through the recorded states. At most `limit` undo steps are kept; the oldest are dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct History<T: Clone> {
    past: VecDeque<T>,
    present: T,
    future: Vec<T>,
    limit: usize,
}

impl<T: Clone> History<T> {
    /// A history at `initial` with [`HISTORY_LIMIT`] undo steps.
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self::with_limit(initial, HISTORY_LIMIT)
    }

    /// A history at `initial` keeping `limit` undo steps (at least 1).
    #[must_use]
    pub fn with_limit(initial: T, limit: usize) -> Self {
        Self {
            past: VecDeque::new(),
            present: initial,
            future: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// The current state.
    #[must_use]
    pub fn current(&self) -> &T {
        &self.present
    }

    /// Records `state` as the new current state. Clears the redo stack.
    pub fn push(&mut self, state: T) {
        let previous = std::mem::replace(&mut self.present, state);
        self.past.push_back(previous);
        while self.past.len() > self.limit {
            self.past.pop_front();
        }
        self.future.clear();
    }

    /// Steps back; returns the new current state, or `None` if there is nothing to undo.
    pub fn undo(&mut self) -> Option<&T> {
        let previous = self.past.pop_back()?;
        let current = std::mem::replace(&mut self.present, previous);
        self.future.push(current);
        Some(&self.present)
    }

    /// Steps forward; returns the new current state, or `None` if there is nothing to redo.
    pub fn redo(&mut self) -> Option<&T> {
        let next = self.future.pop()?;
        let current = std::mem::replace(&mut self.present, next);
        self.past.push_back(current);
        Some(&self.present)
    }

    /// Whether [`History::undo`] would do anything.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// Whether [`History::redo`] would do anything.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Number of undo steps available.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.past.len()
    }

    /// Number of redo steps available.
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.future.len()
    }

    /// Replaces the state and forgets all history (e.g. after switching profile).
    pub fn reset(&mut self, state: T) {
        self.present = state;
        self.past.clear();
        self.future.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn undo_and_redo_walk_the_states() {
        let mut history = History::new(0);
        history.push(1);
        history.push(2);
        assert_eq!(history.undo(), Some(&1));
        assert_eq!(history.undo(), Some(&0));
        assert_eq!(history.undo(), None);
        assert_eq!(history.redo(), Some(&1));
        assert_eq!(history.redo(), Some(&2));
        assert_eq!(history.redo(), None);
    }

    #[test]
    fn push_clears_redo() {
        let mut history = History::new(0);
        history.push(1);
        history.undo();
        history.push(5);
        assert!(!history.can_redo());
        assert_eq!(history.current(), &5);
    }

    #[test]
    fn keeps_fifty_steps() {
        let mut history = History::new(0);
        for i in 1..=80 {
            history.push(i);
        }
        assert_eq!(history.undo_len(), 50);
        while history.undo().is_some() {}
        assert_eq!(history.current(), &30);
    }

    #[test]
    fn reset_forgets_everything() {
        let mut history = History::new(0);
        history.push(1);
        history.reset(9);
        assert!(!history.can_undo());
        assert_eq!(history.current(), &9);
    }

    proptest! {
        #[test]
        fn undo_never_exceeds_limit(ops in prop::collection::vec(0u8..3, 0..200)) {
            let mut history = History::new(0u32);
            let mut next = 1;
            for op in ops {
                match op {
                    0 => { history.push(next); next += 1; }
                    1 => { history.undo(); }
                    _ => { history.redo(); }
                }
                prop_assert!(history.undo_len() <= HISTORY_LIMIT);
            }
        }
    }
}
