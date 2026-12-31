//! Pace of the analysis loop: names the step that kept it from draining the rings.

use std::time::{Duration, Instant};

/// Half of the 500 ms the ETW callback waits for room in a ring.
const LATE: Duration = Duration::from_millis(250);

pub struct Pace {
    drained: Instant,
    last: Instant,
    worst: (Duration, &'static str),
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self {
            drained: now,
            last: now,
            worst: (Duration::ZERO, "none"),
        }
    }

    /// The step `name` just ended.
    pub fn step(&mut self, name: &'static str) {
        self.step_at(name, Instant::now());
    }

    /// The rings were just drained: a line to log when that came late.
    pub fn drained(&mut self) -> Option<String> {
        self.drained_at(Instant::now())
    }

    fn step_at(&mut self, name: &'static str, now: Instant) {
        self.worst = self.worst.max((now - self.last, name));
        self.last = now;
    }

    fn drained_at(&mut self, now: Instant) -> Option<String> {
        self.step_at("drain", now);
        let (total, (longest, name)) = (now - self.drained, self.worst);
        *self = Self::new(now);
        (total >= LATE).then(|| {
            format!(
                "analysis late: {} ms between two drains, longest step {name} {} ms",
                total.as_millis(),
                longest.as_millis()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_drain_names_its_longest_step_and_starts_afresh() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut p = Pace::new(t);
        p.step_at("jobs", at(10));
        assert_eq!(p.drained_at(at(249)), None);
        p.step_at("sleep", at(549));
        p.step_at("jobs", at(560));
        assert_eq!(
            p.drained_at(at(600)).as_deref(),
            Some("analysis late: 351 ms between two drains, longest step sleep 300 ms")
        );
        assert_eq!(p.drained_at(at(620)), None);
    }
}
