use std::collections::VecDeque;

/// A bounded scrollback which keeps the user's historical position stable on new output.
#[derive(Debug)]
pub struct Scrollback<T> {
    lines: VecDeque<T>,
    capacity: usize,
    weights: VecDeque<usize>,
    weight: usize,
    offset: usize,
    // Number of newest lines eligible for the next recovery checkpoint.
    recoverable: usize,
}
impl<T> Scrollback<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            capacity: capacity.max(1),
            weights: VecDeque::new(),
            weight: 0,
            offset: 0,
            recoverable: 0,
        }
    }
    pub fn push(&mut self, line: T) {
        self.push_weighted(line, 1, usize::MAX);
    }
    pub fn push_weighted(&mut self, line: T, weight: usize, budget: usize) {
        if self.offset > 0 {
            self.offset = self.offset.saturating_add(1);
        }
        self.lines.push_back(line);
        self.weights.push_back(weight);
        self.weight = self.weight.saturating_add(weight);
        while self.lines.len() > self.capacity || (self.weight > budget && self.lines.len() > 1) {
            self.lines.pop_front();
            self.weight = self
                .weight
                .saturating_sub(self.weights.pop_front().unwrap_or(0));
        }
        self.recoverable = (self.recoverable + 1).min(self.lines.len());
        self.offset = self.offset.min(self.lines.len().saturating_sub(1));
    }
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.lines.len() > self.capacity {
            self.lines.pop_front();
            self.weight = self
                .weight
                .saturating_sub(self.weights.pop_front().unwrap_or_default());
        }
        self.recoverable = self.recoverable.min(self.lines.len());
        self.offset = self.offset.min(self.lines.len().saturating_sub(1));
    }
    pub(crate) fn forget_saved_lines(&mut self) {
        self.recoverable = 0;
    }
    pub(crate) fn recoverable_lines(&self) -> impl Iterator<Item = &T> {
        self.visible_at(self.recoverable, 0)
    }
    pub fn scroll_up(&mut self, count: usize) {
        self.offset = self
            .offset
            .saturating_add(count)
            .min(self.lines.len().saturating_sub(1));
    }
    pub fn scroll_down(&mut self, count: usize) {
        self.offset = self.offset.saturating_sub(count);
    }
    pub fn live(&mut self) {
        self.offset = 0;
    }
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }
    pub fn offset(&self) -> usize {
        self.offset
    }
    pub fn visible(&self, height: usize) -> impl Iterator<Item = &T> {
        self.visible_at(height, self.offset)
    }
    pub fn visible_at(&self, height: usize, offset: usize) -> impl Iterator<Item = &T> {
        let end = self.lines.len().saturating_sub(offset);
        self.lines
            .iter()
            .skip(end.saturating_sub(height))
            .take(height.min(end))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weighted_budget_evicts_oldest_entries() {
        let mut b = Scrollback::new(10);
        b.push_weighted("one", 3, 5);
        b.push_weighted("two", 3, 5);
        assert_eq!(b.visible(10).copied().collect::<Vec<_>>(), vec!["two"]);
    }
    #[test]
    fn scrollback_stays_anchored_and_bounded() {
        let mut b = Scrollback::new(4);
        for i in 0..4 {
            b.push(i);
        }
        b.scroll_up(1);
        b.push(4);
        assert_eq!(b.visible(2).copied().collect::<Vec<_>>(), vec![1, 2]);
        b.live();
        assert_eq!(b.visible(2).copied().collect::<Vec<_>>(), vec![3, 4]);
    }
}
