//! Plan a single grid for all CPU groups so a large group can use the whole width.
use super::UiSnapshot;
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, Paragraph},
};

pub(super) struct ProcessorLayout {
    pub height: u16,
    summary_columns: usize,
    core_columns: usize,
    rows: usize,
    count: usize,
}

impl ProcessorLayout {
    /// Reserve enough space for memory, I/O and power before picking core detail.
    pub fn new(area: Rect, data: &UiSnapshot<'_>) -> Self {
        let width = usize::from(area.width.saturating_sub(2));
        let summary_columns = (width / 26).clamp(1, (data.cpu.groups.len() + 2).max(2));
        let summary_rows = (data.cpu.groups.len() + 2).div_ceil(summary_columns);
        let base = 2 + 2 * summary_rows;
        let count = if data.show_cores {
            data.cpu.groups.iter().map(|g| g.cores.len()).sum()
        } else {
            0
        };
        let available = usize::from(area.height).saturating_sub(base + 12);
        let mut core_columns = 1;
        // Prefer a bar and frequency, then a frequency, finally just label and load.
        for min_width in [25, 18, 10] {
            core_columns = (width / min_width).max(1).min(count.max(1));
            if count.div_ceil(core_columns) <= available {
                break;
            }
        }
        let rows = count.div_ceil(core_columns).min(available);
        Self {
            height: (base + rows).min(usize::from(area.height)) as u16,
            summary_columns,
            core_columns,
            rows,
            count,
        }
    }

    /// Render all reported clusters plus GPU and estimated ANE power, followed by core rows.
    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect, data: &UiSnapshot<'_>) {
        let mut title = data.soc.name.clone();
        if self.count > self.rows * self.core_columns {
            title.push_str(&format!(
                " | +{} hidden",
                self.count - self.rows * self.core_columns
            ));
        }
        if let Some(total) = data.soc.cpu_count {
            title.push_str(&format!(" | {total} CPU"));
        }
        if let Some(gpu) = data.soc.gpu_core_count {
            title.push_str(&format!(" | {gpu} GPU"));
        }
        if data.show_cores && self.count == 0 {
            title.push_str(" | No core data");
        }
        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(data.color);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.is_empty() {
            return;
        }
        let mut gauges: Vec<_> = data
            .cpu
            .groups
            .iter()
            .map(|group| {
                let name = &group.name;
                let label = if group.cores.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} x{}", group.cores.len())
                };
                (
                    format!("{label}  {}% @ {} MHz", group.active_pct, group.freq_mhz),
                    group.active_pct,
                )
            })
            .collect();
        gauges.push((
            format!("GPU  {}% @ {} MHz", data.gpu.active_pct, data.gpu.freq_mhz),
            data.gpu.active_pct,
        ));
        gauges.push((
            format!(
                "ANE  {:.1} W ({}% ref.)",
                data.ane_power_w, data.ane_percent
            ),
            data.ane_percent,
        ));
        let mut y = inner.y;
        for row in gauges.chunks(self.summary_columns) {
            let cell = inner.width / row.len() as u16;
            for (index, (label, pct)) in row.iter().enumerate() {
                let rect = Rect::new(inner.x + index as u16 * cell, y, cell.saturating_sub(1), 2)
                    .intersection(inner);
                let width = usize::from(rect.width);
                let filled = (width * (*pct as usize).min(100)).div_ceil(100);
                let line = Line::from(vec![
                    Span::styled("█".repeat(filled), data.color),
                    Span::styled("░".repeat(width - filled), Color::DarkGray),
                ]);
                frame.render_widget(Paragraph::new(vec![Line::from(label.as_str()), line]), rect);
            }
            y = y.saturating_add(2);
        }
        if self.rows == 0 || y >= inner.bottom() {
            return;
        }
        let width = inner.width / self.core_columns as u16;
        let cores = data
            .cpu
            .groups
            .iter()
            .flat_map(|g| g.cores.iter().map(move |c| (&g.name, c)));
        for (index, (name, core)) in cores.take(self.rows * self.core_columns).enumerate() {
            let col = index % self.core_columns;
            let row = index / self.core_columns;
            let cell = Rect::new(inner.x + col as u16 * width, y + row as u16, width, 1)
                .intersection(inner);
            let prefix = name.chars().next().unwrap_or('?');
            let label = format!("{prefix}{:02} ", u64::from(core.id) + 1);
            let color = core_usage_color(core.active_pct);
            let mut line = Line::from(Span::styled(label, Style::default().fg(data.color).bold()));
            if width >= 25 {
                let bar = usize::from(width) - 18;
                let used = (bar * core.active_pct.min(100) as usize).div_ceil(100);
                line.push_span(Span::styled("█".repeat(used), color));
                line.push_span(Span::styled("░".repeat(bar - used), Color::DarkGray));
                line.push_span(" ");
            }
            line.push_span(Span::styled(format!("{:>3}%", core.active_pct), color));
            if width >= 18 {
                line.push_span(Span::styled(
                    format!(" {:>4}MHz", core.freq_mhz),
                    Color::Yellow,
                ));
            }
            frame.render_widget(line, cell);
        }
    }
}

/// Use the same load thresholds for bars and numeric percentages.
fn core_usage_color(percent: u64) -> Color {
    match percent {
        90..=u64::MAX => Color::Red,
        70..=89 => Color::LightRed,
        50..=69 => Color::Yellow,
        30..=49 => Color::LightGreen,
        _ => Color::Cyan,
    }
}
