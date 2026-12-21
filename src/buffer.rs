use std::collections::VecDeque;

/// A bounded scrollback which keeps the user's historical position stable on new output.
#[derive(Debug)]
pub struct Scrollback<T> {
    lines: VecDeque<T>,
    capacity: usize,
    weights: VecDeque<usize>,
    weight: usize,
    offset: usize,
    // Exclusive wrapped row within the bottom line, or the pending prompt.
    page_end: Option<(usize, usize)>,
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
            page_end: None,
            recoverable: 0,
        }
    }
    pub fn push(&mut self, line: T) {
        self.push_weighted(line, 1, usize::MAX);
    }
    pub fn push_weighted(&mut self, line: T, weight: usize, budget: usize) {
        if self.offset > 0 && self.page_end.is_none() {
            self.offset = self.offset.saturating_add(1);
        }
        self.lines.push_back(line);
        self.weights.push_back(weight);
        self.weight = self.weight.saturating_add(weight);
        while self.lines.len() > self.capacity || (self.weight > budget && self.lines.len() > 1) {
            self.evict_front();
        }
        self.recoverable = (self.recoverable + 1).min(self.lines.len());
        self.update_offset();
    }
    fn evict_front(&mut self) {
        self.lines.pop_front();
        self.weight = self
            .weight
            .saturating_sub(self.weights.pop_front().unwrap_or_default());
        if let Some((index, row)) = self.page_end {
            self.page_end = index.checked_sub(1).map(|i| (i, row));
        }
    }
    fn update_offset(&mut self) {
        self.offset = match self.page_end {
            Some((index, _)) => self.lines.len().saturating_sub(index + 1),
            None => self.offset.min(self.lines.len().saturating_sub(1)),
        };
    }
    pub(crate) fn at_live(&self) -> bool {
        self.offset == 0 && self.page_end.is_none()
    }
    pub(crate) fn page_position(&self) -> (usize, usize) {
        self.page_end.unwrap_or_else(|| {
            let index = if self.offset == 0 {
                self.len()
            } else {
                self.len() - self.offset - 1
            };
            (index, usize::MAX)
        })
    }
    pub(crate) fn set_page_position(&mut self, index: usize, row: usize) {
        self.page_end = Some((index, row));
        self.update_offset();
    }
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.lines.len() > self.capacity {
            self.evict_front();
        }
        self.recoverable = self.recoverable.min(self.lines.len());
        self.update_offset();
    }
    pub(crate) fn forget_saved_lines(&mut self) {
        self.recoverable = 0;
    }
    pub(crate) fn recoverable_lines(&self) -> impl Iterator<Item = &T> {
        self.visible_at(self.recoverable, 0)
    }
    pub fn scroll_up(&mut self, count: usize) {
        self.page_end = None;
        self.offset = self
            .offset
            .saturating_add(count)
            .min(self.lines.len().saturating_sub(1));
    }
    pub fn scroll_down(&mut self, count: usize) {
        self.page_end = None;
        self.offset = self.offset.saturating_sub(count);
    }
    pub fn live(&mut self) {
        self.page_end = None;
        self.offset = 0;
    }
    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        self.lines.get(index)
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
