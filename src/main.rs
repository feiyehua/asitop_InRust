mod app;
#[cfg(test)]
mod benchmark;
mod config;
mod io_stats;
mod memory;
mod power;
mod powermetrics;
mod sampler;
mod soc;
mod thermal;
mod ui;

use anyhow::{Context, Result};
use app::AppState;
use clap::Parser;
use config::Cli;
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use ratatui::prelude::*;
use sampler::PowerSampler;
use soc::SocInfo;
use std::time::Duration;

/// Start sampling before taking over the terminal so startup errors remain readable.
fn main() -> Result<()> {
    let cli = Cli::parse();
    let soc = SocInfo::detect(cli.power_reference);
    println!(
        "{} | Waiting for powermetrics ({}s interval)...",
        soc.name, cli.interval
    );
    let mut sampler = PowerSampler::start(Duration::from_secs(cli.interval), cli.max_count)?;
    let first = sampler
        .first()
        .context("Cannot read powermetrics. Live sampling requires sudo")?;
    let mut state = AppState::new(cli, soc, first);
    ratatui::run(|terminal| run_ui(terminal, &mut state, &mut sampler))
}

/// Drive the terminal with independent input and sampler events. Redraw on changes only.
fn run_ui(
    terminal: &mut ratatui::DefaultTerminal,
    state: &mut AppState,
    sampler: &mut PowerSampler,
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
            state.update(reading);
            redraw = true;
        }
        redraw |= previous != sampler.warning;
    }
}
