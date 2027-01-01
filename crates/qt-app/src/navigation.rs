//! Small, UI-independent browser-style navigation history for a shell window.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct History<T> {
    current: T,
    back: Vec<T>,
    forward: Vec<T>,
}

impl<T: Clone + PartialEq> History<T> {
    pub(super) fn new(current: T) -> Self {
        Self {
            current,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    pub(super) fn restore(current: T, back: Vec<T>, forward: Vec<T>) -> Self {
        Self {
            current,
            back,
            forward,
        }
    }
    pub(super) fn stacks(&self) -> (&[T], &[T]) {
        (&self.back, &self.forward)
    }
    pub(super) fn remove(&mut self, stale: &T) {
        self.back.retain(|p| p != stale);
        self.forward.retain(|p| p != stale);
    }
    pub(super) fn retain_stacks(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.back.retain(&mut keep);
        self.forward.retain(keep);
    }
    pub(super) fn replace(&mut self, current: T) {
        self.current = current;
    }
    pub(super) fn current(&self) -> &T {
        &self.current
    }
    pub(super) fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub(super) fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Visit a new location. Revisiting the current one intentionally does
    /// not manufacture a history step (for example, opening a new thread).
    pub(super) fn visit(&mut self, next: T) {
        if self.current == next {
            return;
        }
        self.back.push(std::mem::replace(&mut self.current, next));
        self.forward.clear();
        if self.back.len() > 64 {
            self.back.remove(0);
        }
    }

    /// Move backward, dropping entries that no longer exist.
    pub(super) fn back(&mut self, mut exists: impl FnMut(&T) -> bool) -> Option<&T> {
        while let Some(previous) = self.back.pop() {
            if exists(&previous) {
                self.forward
                    .push(std::mem::replace(&mut self.current, previous));
                return Some(&self.current);
            }
        }
        None
    }

    /// Move forward, dropping entries that no longer exist.
    pub(super) fn forward(&mut self, mut exists: impl FnMut(&T) -> bool) -> Option<&T> {
        while let Some(next) = self.forward.pop() {
            if exists(&next) {
                self.back.push(std::mem::replace(&mut self.current, next));
                return Some(&self.current);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn traverses_multiple_steps_and_clears_forward_on_new_visit() {
        let mut history = History::new("portfolio");
        history.visit("alpha");
        history.visit("beta");
        assert_eq!(history.back(|_| true), Some(&"alpha"));
        assert_eq!(history.back(|_| true), Some(&"portfolio"));
        assert_eq!(history.forward(|_| true), Some(&"alpha"));
        history.visit("gamma");
        assert!(!history.can_forward());
        assert_eq!(history.current(), &"gamma");
    }

    #[test]
    fn skips_missing_locations_without_losing_reachable_history() {
        let mut history = History::new("a");
        history.visit("gone");
        history.visit("b");
        assert_eq!(history.back(|item| *item != "gone"), Some(&"a"));
        assert_eq!(history.forward(|item| *item != "gone"), Some(&"b"));
    }
}
