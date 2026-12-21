//! Where and how often an in-game probe may run (O4). Fed by context switches only: no process handle, ever.
//! Everything fails closed: a CPU whose load is unknown is not probed, and neither is its SMT sibling.

pub const MAX_CPUS: usize = 64;
/// A CPU hosts a hot game thread when game threads ran on it for more than this share of the period (calibrate).
pub const GAME_HOT: f32 = 0.05;
/// An SMT sibling busier than this biases the frequency probe (about -9 %) (calibrate).
pub const SIBLING_BUSY: f32 = 0.10;
/// A probe is followed by this many times its own duration of rest: a duty cycle of at most 0.01 %.
const REST: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// Share of the period spent outside the idle thread.
    pub busy: f32,
    pub game: f32,
}

#[derive(Clone, Copy, Default)]
struct Cpu {
    /// Since when the running thread is known, and whether it is idle / a game thread.
    running: Option<(u64, bool, bool)>,
    busy: u64,
    game: u64,
}

impl Cpu {
    fn account(&mut self, now: u64) {
        if let Some((since, idle, game)) = &mut self.running {
            let d = now.saturating_sub(*since);
            self.busy += if *idle { 0 } else { d };
            self.game += if *game { d } else { 0 };
            *since = now.max(*since);
        }
    }
}

pub struct CpuUsage {
    cpus: [Cpu; MAX_CPUS],
    since: u64,
}

impl CpuUsage {
    pub fn new(now: u64) -> Self {
        Self {
            cpus: [Cpu::default(); MAX_CPUS],
            since: now,
        }
    }

    /// One context switch on `cpu`: thread `tid` (0 = idle) starts running.
    pub fn switch(&mut self, cpu: u16, ts: u64, tid: u32, is_game: bool) {
        if let Some(c) = self.cpus.get_mut(usize::from(cpu)) {
            c.account(ts);
            c.running = Some((ts, tid == 0, is_game));
        }
    }

    /// The loads since the previous call; `None` for a CPU that never switched.
    pub fn take(&mut self, now: u64) -> [Option<Load>; MAX_CPUS] {
        let period = now.saturating_sub(self.since).max(1) as f32;
        self.since = now;
        std::array::from_fn(|i| {
            let c = &mut self.cpus[i];
            c.account(now);
            let load = c.running.map(|_| Load {
                busy: c.busy as f32 / period,
                game: c.game as f32 / period,
            });
            (c.busy, c.game) = (0, 0);
            load
        })
    }
}

/// Bit mask of the CPUs that may be probed. `cpus` lists `(logical index, physical core)`.
pub fn eligible(cpus: &[(u32, u32)], loads: &[Option<Load>; MAX_CPUS]) -> u64 {
    let load = |i: u32| loads.get(i as usize).copied().flatten();
    cpus.iter()
        .filter(|&&(i, core)| {
            load(i).is_some_and(|l| l.game <= GAME_HOT)
                && cpus
                    .iter()
                    .filter(|&&(j, other)| j != i && other == core)
                    .all(|&(j, _)| load(j).is_some_and(|l| l.busy <= SIBLING_BUSY))
        })
        .fold(0, |mask, &(i, _)| mask | 1 << i)
}

/// Caps the duty cycle per CPU: at most about 2 samples per second, and at most 0.01 % of the time.
pub struct Duty {
    hz: u64,
    next: [u64; MAX_CPUS],
}

impl Duty {
    pub fn new(tick_hz: u64) -> Self {
        Self {
            hz: tick_hz,
            next: [0; MAX_CPUS],
        }
    }

    pub fn ready(&self, cpu: usize, now: u64) -> bool {
        self.next.get(cpu).is_some_and(|&n| now >= n)
    }

    /// A probe ran on `cpu` from `start` for `ticks`.
    pub fn ran(&mut self, cpu: usize, start: u64, ticks: u64) {
        if let Some(n) = self.next.get_mut(cpu) {
            *n = start + (self.hz / 2).max(ticks.saturating_mul(REST));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loads(list: &[(f32, f32)]) -> [Option<Load>; MAX_CPUS] {
        std::array::from_fn(|i| list.get(i).map(|&(busy, game)| Load { busy, game }))
    }

    const SMT: [(u32, u32); 4] = [(0, 0), (1, 0), (2, 1), (3, 1)];

    #[test]
    fn a_game_thread_or_a_busy_sibling_excludes_a_cpu() {
        // CPU 0 hosts a game thread, so 0 is out (game) and 1 is out (busy sibling); core 1 is free.
        let l = loads(&[(0.5, 0.5), (0.0, 0.0), (0.0, 0.0), (0.05, 0.0)]);
        assert_eq!(eligible(&SMT, &l), 0b1100);
        // A sibling busy with any process excludes the other one; the busy one itself has a free sibling.
        let l = loads(&[(0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (0.9, 0.0)]);
        assert_eq!(eligible(&SMT, &l), 0b1011);
    }

    #[test]
    fn without_smt_and_on_hybrid_parts_only_real_siblings_count() {
        let no_smt = [(0, 0), (1, 1)];
        assert_eq!(eligible(&no_smt, &loads(&[(0.9, 0.9), (0.9, 0.0)])), 0b10);
        // One SMT P-core (0, 1) and two E-cores (2, 3).
        let hybrid = [(0, 0), (1, 0), (2, 1), (3, 2)];
        let l = loads(&[(0.9, 0.9), (0.0, 0.0), (0.0, 0.0), (0.9, 0.9)]);
        assert_eq!(eligible(&hybrid, &l), 0b0100);
    }

    #[test]
    fn an_unknown_load_fails_closed() {
        assert_eq!(eligible(&SMT, &loads(&[(0.0, 0.0)])), 0);
    }

    #[test]
    fn switches_give_busy_and_game_shares() {
        let mut u = CpuUsage::new(0);
        u.switch(0, 0, 10, true);
        u.switch(0, 250, 20, false);
        u.switch(0, 500, 0, false);
        u.switch(1, 0, 0, false);
        let l = u.take(1000);
        assert_eq!((l[0].unwrap().busy, l[0].unwrap().game), (0.5, 0.25));
        assert_eq!(l[1].unwrap().busy, 0.0);
        assert_eq!(l[2], None);
        // The running thread carries over to the next period.
        u.switch(1, 1000, 7, false);
        assert_eq!(u.take(2000)[1].unwrap().busy, 1.0);
    }

    #[test]
    fn the_duty_cycle_never_exceeds_0_01_percent() {
        let hz = 1_000_000;
        for ticks in [20, 50, 80, 500] {
            let mut d = Duty::new(hz);
            let (mut now, mut spent, mut n) = (0, 0, 0u64);
            while now < 100 * hz {
                if d.ready(3, now) {
                    d.ran(3, now, ticks);
                    spent += ticks;
                    n += 1;
                }
                now += 1000;
            }
            assert!(spent <= (now + ticks * REST) / REST, "{ticks}: {spent}");
            assert!(n <= 201, "{ticks}: {n} samples in 100 s");
        }
    }
}
