//! Time-weighted power readings. The window excludes gaps between valid samples.
use crate::powermetrics::PowermetricsReading;
use std::{
    collections::VecDeque,
    time::{Duration, SystemTime},
};

#[derive(Debug, Clone, Copy, Default)]
pub struct PowerSnapshot {
    pub current: f64,
    pub average: f64,
    pub peak: f64,
}

/// One interval with a constant estimated wattage for each power rail and their sum.
struct Interval {
    end: SystemTime,
    duration: Duration,
    watts: [f64; 4],
}

pub struct PowerStats {
    window: Duration,
    fallback: Duration,
    samples: VecDeque<Interval>,
    energy: [f64; 4],
    covered: Duration,
    pub rails: [PowerSnapshot; 4],
    pub history: VecDeque<f64>,
}

impl PowerStats {
    /// Set averaging duration and nominal interval for old plists without elapsed_ns.
    pub fn new(window: Duration, fallback: Duration) -> Self {
        Self {
            window,
            fallback,
            samples: VecDeque::new(),
            energy: [0.0; 4],
            covered: Duration::ZERO,
            rails: [PowerSnapshot::default(); 4],
            history: VecDeque::new(),
        }
    }

    /// Update CPU, GPU, ANE and combined statistics using this sample's time span.
    pub fn record(&mut self, sample: &PowermetricsReading) {
        let now = sample.timestamp;
        let mut delta = None;
        if let Some(last) = self.samples.back() {
            match now.duration_since(last.end) {
                Ok(d) if !d.is_zero() => delta = Some(d),
                // The system clock can change. Never average across that discontinuity.
                _ => {
                    self.samples.clear();
                    self.energy = [0.0; 4];
                    self.covered = Duration::ZERO;
                }
            }
        }
        let elapsed = sample.elapsed.or(delta).unwrap_or(self.fallback);
        let [cpu, gpu, ane] = sample.joules.map(|j| j / elapsed.as_secs_f64());
        let watts = [cpu, gpu, ane, cpu + gpu + ane];

        // Trim just the portion outside the window, including partial oldest samples.
        let mut removed = Duration::ZERO;
        while let Some(first) = self.samples.front_mut() {
            let age = now.duration_since(first.end).unwrap_or_default();
            let keep = self.window.saturating_sub(age).min(first.duration);
            let expired = first.duration - keep;
            removed += expired;
            for (sum, power) in self.energy.iter_mut().zip(first.watts) {
                *sum -= power * expired.as_secs_f64();
            }
            if !keep.is_zero() {
                first.duration = keep;
                break;
            }
            self.samples.pop_front();
        }
        self.covered -= removed;
        if self.covered.is_zero() {
            self.energy = [0.0; 4];
        }
        // Never count an overlap twice or charge an unobserved gap as zero watts.
        let duration = elapsed.min(delta.unwrap_or(elapsed)).min(self.window);
        self.covered += duration;
        for ((rail, sum), power) in self.rails.iter_mut().zip(&mut self.energy).zip(watts) {
            *sum += power * duration.as_secs_f64();
            rail.current = power;
            rail.peak = rail.peak.max(power);
            rail.average = *sum / self.covered.as_secs_f64();
        }
        self.samples.push_back(Interval {
            end: now,
            duration,
            watts,
        });
        if self.history.len() == 120 {
            self.history.pop_front();
        }
        self.history.push_back(watts[3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::powermetrics::decode;

    /// Clip one second of an old sample, skip gaps and retain the peak across them.
    #[test]
    fn partial_window_and_gap() {
        let mut stats = PowerStats::new(Duration::from_secs(3), Duration::from_secs(2));
        let mut sample = decode(include_bytes!("../tests/fixtures/sample.plist")).unwrap();
        stats.record(&sample);
        assert_eq!(stats.rails[3].current, 3.5);
        sample.timestamp += Duration::from_secs(2);
        sample.elapsed = None;
        sample.joules = [10.0, 0.0, 0.0];
        stats.record(&sample);
        assert_eq!(stats.rails[0].average, 4.0);
        sample.timestamp += Duration::from_secs(10);
        sample.elapsed = Some(Duration::from_secs(1));
        sample.joules = [1.0, 0.0, 0.0];
        stats.record(&sample);
        assert_eq!(stats.rails[0].average, 1.0);
        assert_eq!(stats.rails[0].peak, 5.0);
    }
}
