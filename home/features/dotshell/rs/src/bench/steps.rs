// What was done on the bench, step by step: undoing takes the last one away,
// and it can be had back until another is made. What a step is, is for what
// lies there to say; how it looks after so many of them is worked out from
// those that are left.

/// The steps in the order they were made, and those that were undone.
#[derive(Clone, PartialEq, Debug)]
pub struct Steps<T> {
    all: Vec<T>,
    n: usize,
}

impl<T> Default for Steps<T> {
    fn default() -> Steps<T> {
        Steps { all: vec![], n: 0 }
    }
}

impl<T: Clone + PartialEq> Steps<T> {
    /// Those that count.
    pub fn made(&self) -> &[T] {
        &self.all[..self.n]
    }
    /// Those that were undone too.
    pub fn every(&self) -> &[T] {
        &self.all
    }
    pub fn add(&mut self, step: T) {
        self.all.truncate(self.n);
        self.all.push(step);
        self.n += 1;
    }
    /// The one that goes.
    pub fn undo(&mut self) -> Option<&T> {
        self.n = self.n.checked_sub(1)?;
        self.all.get(self.n)
    }
    pub fn more(&self) -> bool {
        self.n < self.all.len()
    }
    /// The one that is back.
    pub fn redo(&mut self) -> Option<&T> {
        self.more().then(|| self.n += 1)?;
        self.all.get(self.n - 1)
    }
    /// As it was then. What has been done on top since counts as undone: a
    /// slip of the finger on Escape costs nothing.
    pub fn back_to(&mut self, then: &Steps<T>) {
        if self.all.len() >= then.n && self.all[..then.n] == then.all[..then.n] {
            self.n = then.n;
        } else {
            *self = then.clone();
        }
    }
}
