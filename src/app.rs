//! Own the current dashboard and refresh all instruments once per sample.
use crate::{
    config::Cli,
    io_stats::{IoSampler, IoStats},
    memory::{MemoryReader, MemoryStats},
    power::PowerStats,
    powermetrics::PowermetricsReading,
    soc::SocInfo,
    thermal::read_warning_level,
    ui::UiSnapshot,
};
use ratatui::style::Color;
use std::time::Duration;

pub struct AppState {
    soc: SocInfo,
    color: Color,
    show_cores: bool,
    memory: MemoryReader,
    io: IoSampler,
    memory_stats: MemoryStats,
    io_stats: IoStats,
    power: PowerStats,
    reading: PowermetricsReading,
    thermal_throttle: bool,
}

impl AppState {
    /// Build the dashboard for the given options, chip and first complete record.
    pub fn new(cli: Cli, soc: SocInfo, first: PowermetricsReading) -> Self {
        let mut state = Self {
            soc,
            color: color_from_arg(cli.color),
            show_cores: cli.show_cores,
            memory: MemoryReader::new(),
            io: IoSampler::default(),
            memory_stats: MemoryStats::default(),
            io_stats: IoStats::default(),
            power: PowerStats::new(
                Duration::from_secs(cli.avg.max(1)),
                Duration::from_secs(cli.interval.max(1)),
            ),
            reading: first,
            thermal_throttle: false,
        };
        state.refresh();
        state
    }

    /// Consume each pipe frame once. Repeated wall-clock timestamps can occur on restart.
    pub fn update(&mut self, reading: PowermetricsReading) {
        self.reading = reading;
        self.refresh();
    }

    /// Sample local counters and calculate the derived values for the current frame.
    fn refresh(&mut self) {
        self.power.record(&self.reading);
        self.memory_stats = self.memory.read();
        self.io_stats = self.io.sample();
        self.thermal_throttle = read_warning_level()
            .map(|level| level.is_throttled())
            .unwrap_or_else(|| self.reading.thermal_pressure.trim() != "Nominal");
    }

    /// Borrow the current data so resize events don't resample or copy history.
    pub fn snapshot(&self) -> UiSnapshot<'_> {
        let [cpu_power, gpu_power, ane, package_power] = self.power.rails;
        UiSnapshot {
            soc: &self.soc,
            cpu: &self.reading.cpu,
            gpu: &self.reading.gpu,
            memory: &self.memory_stats,
            io: self.io_stats,
            thermal_throttle: self.thermal_throttle,
            color: self.color,
            show_cores: self.show_cores,
            ane_percent: (ane.current / f64::from(self.soc.ane_max_power) * 100.0)
                .clamp(0.0, 100.0)
                .round() as u64,
            ane_power_w: ane.current,
            cpu_power,
            gpu_power,
            package_power,
            power_history: &self.power.history,
        }
    }
}

/// Map the CLI palette index to a terminal color.
fn color_from_arg(arg: u8) -> Color {
    match arg {
        0 => Color::Black,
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
