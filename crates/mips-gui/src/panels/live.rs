//! A value computed once per live snapshot (`RunView::snapshot_gen`, PLAN D65).

/// Caches a value computed from the machine until the snapshot generation changes.
#[derive(Clone, Debug)]
pub struct LiveSnapshot<T> {
    generation: Option<u64>,
    value: Option<T>,
}

impl<T> Default for LiveSnapshot<T> {
    fn default() -> Self {
        Self { generation: None, value: None }
    }
}

impl<T> LiveSnapshot<T> {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached value for `generation`, recomputed with `f` when the generation changed.
    pub fn get_or_update(&mut self, generation: u64, f: impl FnOnce() -> T) -> &T {
        if self.generation != Some(generation) {
            self.value = None;
            self.generation = Some(generation);
        }
        self.value.get_or_insert_with(f)
    }

    /// Forget the cached value.
    pub fn invalidate(&mut self) {
        self.generation = None;
        self.value = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recomputes_only_when_the_generation_changes() {
        let mut snap = LiveSnapshot::new();
        let mut calls = 0;
        for _ in 0..3 {
            snap.get_or_update(1, || {
                calls += 1;
                10
            });
        }
        assert_eq!(calls, 1);
        assert_eq!(*snap.get_or_update(2, || 20), 20);
        assert_eq!(*snap.get_or_update(2, || 30), 20);
        snap.invalidate();
        assert_eq!(*snap.get_or_update(2, || 40), 40);
    }
}
