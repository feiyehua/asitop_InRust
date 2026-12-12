use anyhow::{Context, Result};
use plist::Date;
use serde::Deserialize;
use std::{
    io::Cursor,
    time::{Duration, SystemTime},
};

#[derive(Debug, Clone)]
pub struct PowermetricsReading {
    pub timestamp: SystemTime,
    pub elapsed: Option<Duration>,
    /// CPU, GPU and ANE energy in joules during this sample.
    pub joules: [f64; 3],
    pub thermal_pressure: String,
    pub cpu: CpuMetrics,
    pub gpu: GpuMetrics,
}

#[derive(Debug, Clone, Default)]
pub struct CpuMetrics {
    pub e_cluster_active: u64,
    pub e_cluster_freq_mhz: u64,
    pub p_cluster_active: u64,
    pub p_cluster_freq_mhz: u64,
    pub e_cores: Vec<CoreMetrics>,
    pub p_cores: Vec<CoreMetrics>,
}

#[derive(Debug, Clone, Default)]
pub struct CoreMetrics {
    pub id: u32,
    pub active_pct: u64,
    pub freq_mhz: u64,
}

#[derive(Debug, Clone, Default)]
pub struct GpuMetrics {
    pub active_pct: u64,
    pub freq_mhz: u64,
}

#[derive(Debug, Deserialize)]
struct RawSnapshot {
    timestamp: Date,
    #[serde(default)]
    elapsed_ns: u64,
    thermal_pressure: String,
    processor: RawProcessor,
    gpu: RawGpu,
}

#[derive(Debug, Deserialize)]
struct RawProcessor {
    clusters: Vec<RawCluster>,
    #[serde(default)]
    ane_energy: f64,
    #[serde(default)]
    cpu_energy: f64,
    #[serde(default)]
    gpu_energy: f64,
}

#[derive(Debug, Deserialize)]
struct RawCluster {
    name: String,
    freq_hz: f64,
    idle_ratio: f64,
    #[serde(default)]
    down_ratio: f64,
    #[serde(default)]
    cpus: Vec<RawCore>,
}

#[derive(Debug, Deserialize)]
struct RawCore {
    cpu: u32,
    freq_hz: f64,
    idle_ratio: f64,
    #[serde(default)]
    down_ratio: f64,
}

#[derive(Debug, Deserialize)]
struct RawGpu {
    freq_hz: f64,
    idle_ratio: f64,
}

/// Decode one complete, unframed plist from powermetrics.
pub fn decode(bytes: &[u8]) -> Result<PowermetricsReading> {
    let raw = plist::from_reader(Cursor::new(bytes)).context("invalid powermetrics plist")?;
    Ok(convert_snapshot(raw))
}

/// Convert a complete snapshot. Energy is reported in millijoules, not watts.
fn convert_snapshot(raw: RawSnapshot) -> PowermetricsReading {
    let mut efficiency = Group::default();
    let mut performance = Group::default();
    for cluster in raw.processor.clusters {
        match cluster.name.as_bytes().first().map(u8::to_ascii_uppercase) {
            Some(b'E') => efficiency.add(cluster),
            Some(b'P') => performance.add(cluster),
            _ => continue,
        }
    }
    PowermetricsReading {
        timestamp: raw.timestamp.into(),
        elapsed: (raw.elapsed_ns > 0).then(|| Duration::from_nanos(raw.elapsed_ns)),
        thermal_pressure: raw.thermal_pressure,
        joules: [
            raw.processor.cpu_energy,
            raw.processor.gpu_energy,
            raw.processor.ane_energy,
        ]
        .map(|mj| mj.max(0.0) / 1000.0),
        cpu: CpuMetrics {
            e_cluster_active: efficiency.activity(),
            p_cluster_active: performance.activity(),
            e_cluster_freq_mhz: efficiency.freq,
            p_cluster_freq_mhz: performance.freq,
            e_cores: efficiency.cores,
            p_cores: performance.cores,
        },
        gpu: GpuMetrics {
            active_pct: active_percent(raw.gpu.idle_ratio).round() as u64,
            freq_mhz: display_freq(raw.gpu.freq_hz),
        },
    }
}

/// Merge same-kind clusters without rounding each core before averaging.
#[derive(Default)]
struct Group {
    cores: Vec<CoreMetrics>,
    core_sum: f64,
    cluster_sum: f64,
    clusters: usize,
    freq: u64,
}

impl Group {
    /// Accumulate one physical cluster and its optional per-core counters.
    fn add(&mut self, cluster: RawCluster) {
        self.clusters += 1;
        self.cluster_sum += active_percent(cluster.idle_ratio + cluster.down_ratio);
        self.freq = self.freq.max(display_freq(cluster.freq_hz));
        for core in cluster.cpus {
            let active = active_percent(core.idle_ratio + core.down_ratio);
            self.core_sum += active;
            let freq_mhz = display_freq(core.freq_hz);
            if cluster.freq_hz <= 0.0 {
                self.freq = self.freq.max(freq_mhz);
            }
            self.cores.push(CoreMetrics {
                id: core.cpu,
                active_pct: active.round() as u64,
                freq_mhz,
            });
        }
    }

    /// An idle core is a valid observation. Fall back only when core data is absent.
    fn activity(&self) -> u64 {
        let mean = if self.cores.is_empty() {
            self.cluster_sum / self.clusters.max(1) as f64
        } else {
            self.core_sum / self.cores.len() as f64
        };
        mean.round() as u64
    }
}

/// Clamp the combined idle and powered-down fractions to their physical range.
fn active_percent(inactive: f64) -> f64 {
    if inactive.is_finite() {
        (1.0 - inactive.clamp(0.0, 1.0)) * 100.0
    } else {
        0.0
    }
}

/// Convert the sample's frequency to MHz, accepting older MHz inputs.
fn display_freq(freq_hz: f64) -> u64 {
    if !freq_hz.is_finite() || freq_hz <= 0.0 {
        0
    } else if freq_hz >= 100_000.0 {
        (freq_hz / 1_000_000.0).round() as u64
    } else {
        freq_hz.round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirm that near-zero activity never falls back to a busy cluster.
    #[test]
    fn idle_core_and_units() {
        let sample = decode(include_bytes!("../tests/fixtures/sample.plist")).unwrap();
        assert_eq!(sample.cpu.e_cluster_active, 0);
        assert_eq!(sample.cpu.e_cluster_freq_mhz, 2000);
        assert_eq!(sample.gpu.active_pct, 25);
        assert_eq!(sample.joules, [5.0, 2.5, 1.25]);
        assert_eq!(sample.elapsed, Some(Duration::from_millis(2500)));
    }
}
