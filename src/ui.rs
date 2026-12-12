mod processor;
#[cfg(test)]
mod tests;
use crate::{
    io_stats::IoStats,
    memory::MemoryStats,
    power::PowerSnapshot,
    powermetrics::{CpuMetrics, GpuMetrics},
    soc::SocInfo,
};
use processor::ProcessorLayout;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Margin, Rect},
    prelude::*,
    text::{Line, Span},
    widgets::{Block, Borders, Gauge, Paragraph, RenderDirection, Sparkline},
};
use std::collections::VecDeque;

pub struct UiSnapshot<'a> {
    pub soc: &'a SocInfo,
    pub cpu: &'a CpuMetrics,
    pub gpu: &'a GpuMetrics,
    pub memory: &'a MemoryStats,
    pub io: IoStats,
    pub thermal_throttle: bool,
    pub color: Color,
    pub show_cores: bool,
    pub ane_percent: u64,
    pub ane_power_w: f64,
    pub cpu_power: PowerSnapshot,
    pub gpu_power: PowerSnapshot,
    pub package_power: PowerSnapshot,
    pub power_history: &'a VecDeque<f64>,
}

/// Draw a complete frame for the current terminal dimensions and borrowed statistics.
pub fn draw(frame: &mut Frame<'_>, data: &UiSnapshot<'_>) {
    let area = frame.area();
    if area.width < 54 || area.height < 18 {
        let message = format!(
            "{}\nCPU+GPU+ANE {:.2} W | RAM {}%\nResize to 54 x 18",
            data.soc.name, data.package_power.current, data.memory.used_percent
        );
        frame.render_widget(Paragraph::new(message).fg(data.color), area);
        return;
    }
    let plan = ProcessorLayout::new(area, data);
    let chunks = Layout::vertical([
        Constraint::Length(plan.height),
        Constraint::Length(3),
        Constraint::Length(5),
        Constraint::Min(4),
    ])
    .split(area);
    plan.draw(frame, chunks[0], data);
    draw_memory(frame, chunks[1], data);
    draw_io(frame, chunks[2], data);
    draw_power(frame, chunks[3], data);
}

/// Put the capacity in the border, leaving the inner row for the percentage.
fn draw_memory(frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
    let ram_title = if data.memory.swap_total_gb >= 0.1 {
        format!(
            "RAM Usage: {:.1}/{:.1} GiB - swap {:.1}/{:.1} GiB",
            data.memory.used_gb,
            data.memory.total_gb,
            data.memory.swap_used_gb,
            data.memory.swap_total_gb
        )
    } else {
        format!(
            "RAM Usage: {:.1}/{:.1} GiB - swap inactive",
            data.memory.used_gb, data.memory.total_gb
        )
    };
    let block = Block::default()
        .title(ram_title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(data.color));
    frame.render_widget(block, area);
    let inner = area.inner(Margin {
        horizontal: 1,
        vertical: 1,
    });
    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(data.color))
        .percent(data.memory.used_percent as u16);
    frame.render_widget(gauge, inner);
}

/// Draw paired network and disk counters in the given area.
fn draw_io(frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
    let block = Block::default()
        .title("I/O")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(data.color));
    frame.render_widget(block, area);
    let inner = area.inner(Margin {
        horizontal: 1,
        vertical: 1,
    });
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(inner);
    for (column, title, metrics) in [
        (
            columns[0],
            "Network I/O",
            [("In", data.io.net_in_mbps), ("Out", data.io.net_out_mbps)],
        ),
        (
            columns[1],
            "Disk I/O",
            [
                ("Read", data.io.disk_read_mbps),
                ("Write", data.io.disk_write_mbps),
            ],
        ),
    ] {
        let lines: Vec<_> = metrics
            .into_iter()
            .map(|(label, value)| {
                Line::from(vec![
                    Span::styled(format!("{label:<6}"), Color::Gray),
                    Span::styled(format_rate(value), data.color),
                ])
            })
            .collect();
        frame.render_widget(
            Paragraph::new(lines).block(Block::default().title(title)),
            column,
        );
    }
}

/// Partition the available power area between readings and the history plot.
fn draw_power(frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
    let block = Block::default()
        .title(format!(
            "CPU+GPU+ANE Power: {:.2}W (avg {:.2}W peak {:.2}W) throttle: {}",
            data.package_power.current,
            data.package_power.average,
            data.package_power.peak,
            if data.thermal_throttle { "yes" } else { "no" }
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(data.color));
    frame.render_widget(block, area);
    let inner = area.inner(Margin {
        horizontal: 1,
        vertical: 1,
    });
    let segments = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(0)])
        .split(inner);

    render_power_summary(frame, segments[0], data);
    render_power_history(frame, segments[1], data);
}
/// Use a stacked summary when two full readings do not fit side by side.
fn render_power_summary(frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
    let cpu_line = format!(
        "CPU: {:.2}W ({:.0}% ref.) avg {:.2}W peak {:.2}W",
        data.cpu_power.current,
        data.cpu_power.current / data.soc.reference[0] * 100.0,
        data.cpu_power.average,
        data.cpu_power.peak
    );
    let gpu_line = format!(
        "GPU: {:.2}W ({:.0}% ref.) avg {:.2}W peak {:.2}W",
        data.gpu_power.current,
        data.gpu_power.current / data.soc.reference[1] * 100.0,
        data.gpu_power.average,
        data.gpu_power.peak
    );
    if area.width < 108 {
        frame.render_widget(
            Paragraph::new(vec![Line::from(cpu_line), Line::from(gpu_line)]),
            area,
        );
    } else {
        let columns = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).split(area);
        frame.render_widget(Line::from(cpu_line), columns[0]);
        frame.render_widget(Line::from(gpu_line), columns[1]);
    }
}

/// Right-align the newest points and scale all columns to the session peak.
fn render_power_history(frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
    let limit = data.package_power.peak.max(0.1);
    let width = usize::from(area.width);
    if width == 0 || area.height == 0 {
        return;
    }
    let mut values = vec![0; width];
    for (target, watts) in values.iter_mut().rev().zip(data.power_history.iter().rev()) {
        *target = (watts / limit * 100.0).round() as u64;
    }
    let spark = Sparkline::default()
        .style(Style::default().fg(data.color))
        .direction(RenderDirection::LeftToRight)
        .max(100)
        .data(&values);
    frame.render_widget(spark, area);
}

/// Format a rate measured in MiB per second with matching binary unit labels.
fn format_rate(mbps: f32) -> String {
    let value = mbps.max(0.0);
    if value >= 1024.0 {
        format!("{:.2} GiB/s", value / 1024.0)
    } else if value >= 1.0 {
        format!("{:.2} MiB/s", value)
    } else if value >= 0.01 {
        format!("{:.1} KiB/s", value * 1024.0)
    } else {
        format!("{:.0} B/s", (value * 1024.0 * 1024.0).round())
    }
}
