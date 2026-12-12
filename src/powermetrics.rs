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
    pub groups: Vec<CoreGroup>,
}

#[derive(Debug, Clone, Default)]
pub struct CoreGroup {
    pub name: String,
    pub active_pct: u64,
    pub freq_mhz: u64,
    pub cores: Vec<CoreMetrics>,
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
    let mut groups = std::collections::BTreeMap::<String, Group>::new();
    for cluster in raw.processor.clusters {
        // Combine P0/P1 (and similar) while preserving new or vendor-specific names.
        let stem = cluster
            .name
            .split('-')
            .next()
            .unwrap_or_default()
            .trim_end_matches(|c: char| c.is_ascii_digit());
        let label = match stem.to_ascii_lowercase().as_str() {
            "e" | "efficiency" => "E",
            "p" | "performance" => "P",
            "s" | "super" => "S",
            _ => &cluster.name,
        };
        groups.entry(label.to_owned()).or_default().add(cluster);
    }
    let groups = groups
        .into_iter()
        .map(|(name, group)| CoreGroup {
            name,
            active_pct: group.activity(),
            freq_mhz: group.freq,
            cores: group.cores,
        })
        .collect();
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
        cpu: CpuMetrics { groups },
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

    /// Keep new cluster kinds distinct and merge multiple P clusters.
    #[test]
    fn heterogeneous_clusters() {
        let source = include_str!("../tests/fixtures/sample.plist");
        let start = source.find("<dict>\n        <key>name").unwrap();
        let end = source.find("</dict>\n    </array>").unwrap() + 7;
        let cluster = &source[start..end];
        let groups = ["P0", "P1", "S", "X"]
            .map(|name| cluster.replace("E-Cluster", &format!("{name}-Cluster")))
            .concat();
        let sample = decode(source.replace(cluster, &groups).as_bytes()).unwrap();
        let names: Vec<_> = sample
            .cpu
            .groups
            .iter()
            .map(|g| (g.name.as_str(), g.cores.len()))
            .collect();
        assert_eq!(names, [("P", 2), ("S", 1), ("X-Cluster", 1)]);
    }

    /// Some macOS versions emit integer energy counters and omit elapsed_ns.
    #[test]
    fn integer_energy_and_missing_duration() {
        let xml = include_str!("../tests/fixtures/sample.plist")
            .replace("<real>5000</real>", "<integer>5000</integer>")
            .replace("<key>elapsed_ns</key><integer>2500000000</integer>", "");
        let sample = decode(xml.as_bytes()).unwrap();
        assert_eq!(sample.joules[0], 5.0);
        assert_eq!(sample.elapsed, None);
    }

    /// Confirm that near-zero activity never falls back to a busy cluster.
    #[test]
    fn idle_core_and_units() {
        let sample = decode(include_bytes!("../tests/fixtures/sample.plist")).unwrap();
        assert_eq!(sample.cpu.groups[0].active_pct, 0);
        assert_eq!(sample.cpu.groups[0].freq_mhz, 2000);
        assert_eq!(sample.gpu.active_pct, 25);
        assert_eq!(sample.joules, [5.0, 2.5, 1.25]);
        assert_eq!(sample.elapsed, Some(Duration::from_millis(2500)));
    }
}
