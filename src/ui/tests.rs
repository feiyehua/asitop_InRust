use super::*;
use crate::powermetrics::{CoreGroup, CoreMetrics};
use ratatui::{Terminal, backend::TestBackend};

/// Render an asymmetric simulated topology without needing privileged counters.
fn render(width: u16, height: u16, counts: [u32; 2]) -> String {
    let mut next = 0;
    let groups = ["E", "P"]
        .into_iter()
        .zip(counts)
        .map(|(name, count)| {
            let cores = (next..next + count)
                .map(|id| CoreMetrics {
                    id,
                    active_pct: 37,
                    freq_mhz: 2000,
                })
                .collect();
            next += count;
            CoreGroup {
                name: name.into(),
                active_pct: 37,
                freq_mhz: 2000,
                cores,
            }
        })
        .collect();
    let data = UiSnapshot {
        soc: &SocInfo {
            name: "Fixture".into(),
            cpu_count: Some(next),
            gpu_core_count: Some(16),
            reference: [45.0, 45.0, 8.0],
        },
        cpu: &CpuMetrics { groups },
        gpu: &GpuMetrics::default(),
        memory: &MemoryStats {
            total_gb: 16.0,
            used_gb: 8.0,
            used_percent: 50,
            ..Default::default()
        },
        io: IoStats::default(),
        thermal_throttle: false,
        color: Color::Green,
        show_cores: true,
        ane_percent: 0,
        ane_power_w: 0.0,
        cpu_power: PowerSnapshot::default(),
        gpu_power: PowerSnapshot::default(),
        package_power: PowerSnapshot::default(),
        power_history: &VecDeque::new(),
    };
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, &data)).unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(width))
        .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Check every visible core, including the tail of heavily asymmetric P groups.
#[test]
fn full_grid_and_ram() {
    for (width, height, counts) in [
        (80, 24, [4, 8]),
        (80, 24, [8, 24]),
        (120, 30, [8, 24]),
        (160, 48, [4, 12]),
    ] {
        let screen = render(width, height, counts);
        for id in 1..=counts[0] + counts[1] {
            let kind = if id <= counts[0] { 'E' } else { 'P' };
            assert!(screen.contains(&format!("{kind}{id:02} ")), "{screen}");
        }
        for text in [
            "50%",
            "8.0/16.0 GiB",
            "Write ",
            "GPU:",
            "CPU:",
            "Network I/O",
        ] {
            assert!(screen.contains(text), "{screen}");
        }
    }
}

/// Keep small windows usable and make partial core coverage explicit.
#[test]
fn constrained_windows() {
    assert!(render(60, 19, [8, 24]).contains("hidden"));
    assert!(render(44, 10, [6, 4]).contains("Resize"));
    assert_eq!(render(1, 1, [6, 4]), "F");
}
