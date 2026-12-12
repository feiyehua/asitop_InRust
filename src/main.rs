mod config;
mod io_stats;
mod memory;
mod powermetrics;
mod sampler;
mod soc;
mod thermal;
mod ui;

use anyhow::{Context, Result};
use clap::Parser;
use config::Cli;
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use io_stats::{IoSampler, IoStats};
use memory::{MemoryReader, MemoryStats};
use powermetrics::{CpuMetrics, GpuMetrics, History, PowermetricsReading, RollingAverage};
use ratatui::prelude::*;
use sampler::PowerSampler;
use soc::SocInfo;
use std::time::Duration;
use thermal::{ThermalLevel, read_warning_level};
use ui::{PowerSnapshot, UiSnapshot};

/// Start sampling before taking over the terminal so startup errors remain readable.
fn main() -> Result<()> {
    let cli = Cli::parse();
    let soc = SocInfo::detect();
    println!(
        "{} | Waiting for powermetrics ({}s interval)...",
        soc.name, cli.interval
    );
    let mut sampler = PowerSampler::start(Duration::from_secs(cli.interval), cli.max_count)?;
    let first = sampler
        .first()
        .context("Cannot sample hardware. Run asitop_in_rust with sudo")?;
    let mut memory = MemoryReader::new();
    let mut io = IoSampler::new();
    let mut state = AppState::new(cli, soc, &mut memory);
    state.apply_reading(first, &mut io);
    ratatui::run(|terminal| run_ui(terminal, &mut state, &mut sampler, &mut memory, &mut io))
}

/// Drive the terminal with independent input and sampler events. Redraw on changes only.
fn run_ui(
    terminal: &mut ratatui::DefaultTerminal,
    state: &mut AppState,
    sampler: &mut PowerSampler,
    memory: &mut MemoryReader,
    io: &mut IoSampler,
) -> Result<()> {
    let mut redraw = true;
    loop {
        if redraw {
            terminal.draw(|frame| {
                ui::draw(frame, &state.snapshot());
                if let Some(message) = &sampler.warning {
                    let row = Rect {
                        height: frame.area().height.min(1),
                        ..frame.area()
                    };
                    frame.render_widget(ratatui::widgets::Clear, row);
                    frame.render_widget(Line::from(message.as_str()).yellow(), row);
                }
            })?;
            redraw = false;
        }
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(key)
                    if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
                        || (key.code == KeyCode::Char('c')
                            && key.modifiers.contains(KeyModifiers::CONTROL)) =>
                {
                    return Ok(());
                }
                Event::Resize(..) => redraw = true,
                _ => {}
            }
        }
        let previous = sampler.warning.clone();
        if let Some(reading) = sampler.poll()? {
            redraw |= state.update_if_new(reading, memory, io);
        }
        redraw |= previous != sampler.warning;
    }
}

fn color_from_arg(arg: u8) -> Color {
    match arg {
        0 => Color::Reset,
        1 => Color::Red,
        2 => Color::Green,
        3 => Color::Yellow,
        4 => Color::Blue,
        5 => Color::Magenta,
        6 => Color::Cyan,
        7 => Color::White,
        8 => Color::LightMagenta,
        _ => Color::Green,
    }
}

struct AppState {
    config: Cli,
    soc: SocInfo,
    color: Color,
    memory_stats: MemoryStats,
    cpu_metrics: CpuMetrics,
    gpu_metrics: GpuMetrics,
    io_stats: IoStats,
    thermal_pressure: String,
    thermal_level: Option<ThermalLevel>,
    last_timestamp: Option<std::time::SystemTime>,
    power_history: History,
    cpu_avg: RollingAverage,
    gpu_avg: RollingAverage,
    package_avg: RollingAverage,
    cpu_peak: f32,
    gpu_peak: f32,
    package_peak: f32,
    cpu_power: f32,
    gpu_power: f32,
    package_power: f32,
    ane_percent: u64,
    ane_power: f32,
}

impl AppState {
    fn new(cli: Cli, soc: SocInfo, memory_reader: &mut MemoryReader) -> Self {
        let interval_seconds = std::cmp::max(cli.interval, 1);
        let avg_window = std::cmp::max(1, (cli.avg / interval_seconds) as usize);
        let mut memory_stats = memory_reader.read();
        if (memory_stats.total_gb - memory_stats.used_gb).abs() < f32::EPSILON {
            memory_stats.used_gb = memory_stats.total_gb;
        }
        Self {
            color: color_from_arg(cli.color),
            config: cli,
            soc,
            memory_stats,
            cpu_metrics: CpuMetrics::default(),
            gpu_metrics: GpuMetrics::default(),
            io_stats: IoStats::default(),
            thermal_pressure: String::new(),
            thermal_level: None,
            last_timestamp: None,
            power_history: History::new(120),
            cpu_avg: RollingAverage::new(avg_window),
            gpu_avg: RollingAverage::new(avg_window),
            package_avg: RollingAverage::new(avg_window),
            cpu_peak: 0.0,
            gpu_peak: 0.0,
            package_peak: 0.0,
            cpu_power: 0.0,
            gpu_power: 0.0,
            package_power: 0.0,
            ane_percent: 0,
            ane_power: 0.0,
        }
    }

    fn apply_reading(&mut self, reading: PowermetricsReading, io_sampler: &mut IoSampler) {
        self.last_timestamp = Some(reading.timestamp);
        self.thermal_pressure = reading.thermal_pressure;
        self.cpu_metrics = reading.cpu;
        self.gpu_metrics = reading.gpu;
        self.refresh_thermal_level();
        self.update_power_stats();
        self.refresh_io(io_sampler);
    }

    fn update_if_new(
        &mut self,
        reading: PowermetricsReading,
        memory_reader: &mut MemoryReader,
        io_sampler: &mut IoSampler,
    ) -> bool {
        if let Some(last) = self.last_timestamp {
            if reading.timestamp <= last {
                return false;
            }
        }
        self.last_timestamp = Some(reading.timestamp);
        self.thermal_pressure = reading.thermal_pressure;
        self.cpu_metrics = reading.cpu;
        self.gpu_metrics = reading.gpu;
        self.memory_stats = memory_reader.read();
        self.refresh_thermal_level();
        self.update_power_stats();
        self.refresh_io(io_sampler);
        true
    }

    fn refresh_io(&mut self, sampler: &mut IoSampler) {
        self.io_stats = sampler.sample();
    }

    fn update_power_stats(&mut self) {
        let interval = std::cmp::max(self.config.interval, 1) as f32;
        self.cpu_power = self.cpu_metrics.cpu_w / interval;
        self.gpu_power = self.cpu_metrics.gpu_w / interval;
        self.package_power =
            (self.cpu_metrics.cpu_w + self.cpu_metrics.gpu_w + self.cpu_metrics.ane_w) / interval;
        self.ane_power = self.cpu_metrics.ane_w / interval;
        let ane_max = self.soc.ane_max_power.max(1.0);
        self.ane_percent = ((self.ane_power / ane_max) * 100.0)
            .clamp(0.0, 100.0)
            .round() as u64;

        self.cpu_peak = self.cpu_peak.max(self.cpu_power);
        self.gpu_peak = self.gpu_peak.max(self.gpu_power);
        self.package_peak = self.package_peak.max(self.package_power);
        self.cpu_avg.push(self.cpu_power);
        self.gpu_avg.push(self.gpu_power);
        self.package_avg.push(self.package_power);
        self.power_history
            .push(self.cpu_power + self.gpu_power + self.ane_power);
    }

    fn snapshot(&self) -> UiSnapshot<'_> {
        let thermal_throttle = self
            .thermal_level
            .map(|level| level.is_throttled())
            .unwrap_or_else(|| self.thermal_pressure.trim() != "Nominal");
        UiSnapshot {
            soc: &self.soc,
            cpu: &self.cpu_metrics,
            gpu: &self.gpu_metrics,
            memory: &self.memory_stats,
            io: self.io_stats,
            thermal_throttle,
            color: self.color,
            show_cores: self.config.show_cores,
            ane_percent: self.ane_percent,
            ane_power_w: self.ane_power,
            ram_has_swap: self.memory_stats.swap_total_gb >= 0.1,
            swap_used_gb: self.memory_stats.swap_used_gb,
            swap_total_gb: self.memory_stats.swap_total_gb,
            cpu_power: PowerSnapshot {
                current: self.cpu_power,
                average: self.cpu_avg.average(),
                peak: self.cpu_peak,
                percent_of_tdp: if self.soc.cpu_max_power > 0.0 {
                    (self.cpu_power / self.soc.cpu_max_power * 100.0).clamp(0.0, 999.0)
                } else {
                    0.0
                },
            },
            gpu_power: PowerSnapshot {
                current: self.gpu_power,
                average: self.gpu_avg.average(),
                peak: self.gpu_peak,
                percent_of_tdp: if self.soc.gpu_max_power > 0.0 {
                    (self.gpu_power / self.soc.gpu_max_power * 100.0).clamp(0.0, 999.0)
                } else {
                    0.0
                },
            },
            package_power: PowerSnapshot {
                current: self.package_power,
                average: self.package_avg.average(),
                peak: self.package_peak,
                percent_of_tdp: 0.0,
            },
            power_history: self.power_history.values(),
        }
    }

    fn refresh_thermal_level(&mut self) {
        self.thermal_level = read_warning_level();
    }
}
