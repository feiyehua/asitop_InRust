//! Retain independent network and disk baselines across intermittent failures.
mod disk;
mod network;

use network::Counters;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default)]
pub struct IoStats {
    pub net_in_mbps: f32,
    pub net_out_mbps: f32,
    pub disk_read_mbps: f32,
    pub disk_write_mbps: f32,
}

#[derive(Default)]
pub struct IoSampler {
    network: Option<(Instant, Counters)>,
    disk: Option<(Instant, (u64, u64))>,
}

impl IoSampler {
    /// Sample each instrument with its own last successful timestamp.
    pub fn sample(&mut self) -> IoStats {
        let now = Instant::now();
        let mut stats = IoStats::default();
        if let Some(next) = network::counters() {
            if let Some((last, old)) = &self.network {
                (stats.net_in_mbps, stats.net_out_mbps) =
                    network_rates(old, &next, now.duration_since(*last));
            }
            self.network = Some((now, next));
        }
        if let Some(next) = disk::read_disk_counters() {
            if let Some((last, old)) = self.disk.replace((now, next)) {
                let elapsed = now.duration_since(last);
                stats.disk_read_mbps = rate(next.0, old.0, elapsed);
                stats.disk_write_mbps = rate(next.1, old.1, elapsed);
            }
        }
        stats
    }
}

/// Only compare the same interface in both snapshots. A new device needs a baseline.
fn network_rates(old: &Counters, next: &Counters, elapsed: Duration) -> (f32, f32) {
    let mut rates = (0.0, 0.0);
    for (key, &(rx, tx)) in next {
        if let Some(&(old_rx, old_tx)) = old.get(key) {
            rates.0 += rate(rx, old_rx, elapsed);
            rates.1 += rate(tx, old_tx, elapsed);
        }
    }
    rates
}

/// Return MiB/s for two byte counters. A reset contributes zero for that direction.
fn rate(current: u64, previous: u64, elapsed: Duration) -> f32 {
    if elapsed.is_zero() {
        return 0.0;
    }
    (current.saturating_sub(previous) as f64 / elapsed.as_secs_f64() / 1_048_576.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4 GiB crossing must survive a second interface disappearing and a third joining.
    #[test]
    fn network_changes() {
        let boundary = 1u64 << 32;
        let mib = 1u64 << 20;
        let old = Counters::from([(1, (boundary - mib, 10)), (2, (boundary, 100))]);
        let new = Counters::from([(1, (boundary + mib, 0)), (3, (boundary, 200))]);
        assert_eq!(
            network_rates(&old, &new, Duration::from_secs(2)),
            (1.0, 0.0)
        );
    }
}
