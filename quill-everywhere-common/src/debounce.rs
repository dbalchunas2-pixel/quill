use std::time::{Duration, Instant};

/// Trailing-edge debouncer with a maximum wait: a callback fires only after
/// `delay` of quiet, but never later than `max_wait` after the first
/// un-flushed change (so a fast typist still sees checks appear).
#[derive(Debug)]
pub struct Debouncer {
    delay: Duration,
    max_wait: Duration,
    first_change: Option<Instant>,
    last_change: Option<Instant>,
}

impl Debouncer {
    pub fn new(delay: Duration, max_wait: Duration) -> Self {
        Self { delay, max_wait, first_change: None, last_change: None }
    }

    /// Record a change. Returns true when the caller should flush now.
    pub fn changed(&mut self, now: Instant) -> bool {
        if self.first_change.is_none() {
            self.first_change = Some(now);
        }
        self.last_change = Some(now);
        self.should_flush(now)
    }

    /// Whether the pending change is due to be flushed.
    pub fn should_flush(&self, now: Instant) -> bool {
        let Some(first) = self.first_change else { return false };
        let Some(last) = self.last_change else { return false };
        now.duration_since(last) >= self.delay || now.duration_since(first) >= self.max_wait
    }

    /// Clear pending state after a flush.
    pub fn flush(&mut self) {
        self.first_change = None;
        self.last_change = None;
    }

    /// True when there is an un-flushed change.
    pub fn is_pending(&self) -> bool {
        self.first_change.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn no_flush_before_delay() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(300), ms(1000));
assert!(!d.changed(t0));
        assert!(!d.should_flush(t0 + ms(200)));
    }

    #[test]
    fn flush_after_quiet_period() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(300), ms(1000));
        d.changed(t0);
        assert!(d.should_flush(t0 + ms(300)));
    }

    #[test]
    fn trailing_edge_resets() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(300), ms(10_000));
        d.changed(t0);
        d.changed(t0 + ms(250)); // typing continues
        assert!(!d.should_flush(t0 + ms(300)));
        assert!(d.should_flush(t0 + ms(550)));
    }

    #[test]
    fn max_wait_bounds_the_wait() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(300), ms(1000));
        d.changed(t0);
        // Continuous typing: last change is recent, but max_wait has passed.
        d.changed(t0 + ms(990));
        assert!(d.should_flush(t0 + ms(1000)));
    }

    #[test]
    fn flush_clears_pending() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(300), ms(1000));
        d.changed(t0);
        assert!(d.is_pending());
        d.flush();
        assert!(!d.is_pending());
        assert!(!d.should_flush(t0));
    }
}
