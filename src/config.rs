use clap::Parser;

/// Command line options controlling sampling and layout.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "asitop",
    version,
    about = "Apple Silicon performance monitor rewritten in Rust"
)]
pub struct Cli {
    /// Display interval in seconds. This is also passed to powermetrics.
    #[arg(long, default_value_t = 2, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..=2_147_483))]
    pub interval: u64,

    /// UI color (0-8) to match the classic asitop palette.
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u8).range(0..=8))]
    pub color: u8,

    /// Time-weighted power window, in seconds (1 to 86400).
    #[arg(long, default_value_t = 30, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..=86400))]
    pub avg: u64,

    /// When true, render per-core information instead of compact gauges.
    #[arg(long, default_value_t = false)]
    pub show_cores: bool,

    /// Override the estimated CPU, GPU and ANE reference powers in watts.
    #[arg(long, value_name = "CPU,GPU,ANE", value_parser = parse_reference)]
    pub power_reference: Option<[f64; 3]>,

    /// Restart powermetrics after this many samples (0 = never restart).
    #[arg(long, default_value_t = 0, value_name = "COUNT")]
    pub max_count: u64,
}

/// Accept exactly three positive, finite reference values in CPU/GPU/ANE order.
fn parse_reference(input: &str) -> Result<[f64; 3], String> {
    let mut values = input.split(',');
    let mut watts = [0.0; 3];
    for value in &mut watts {
        *value = values
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|w| w.is_finite() && *w > 0.0)
            .ok_or("expected three positive wattages (CPU,GPU,ANE)")?;
    }
    if values.next().is_some() {
        return Err("expected CPU,GPU,ANE".into());
    }
    Ok(watts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reject accidental no-sampling and invalid scaling before launching a child.
    #[test]
    fn validate_options() {
        for (flag, value) in [
            ("--interval", "0"),
            ("--interval", "2147484"),
            ("--color", "9"),
            ("--avg", "0"),
            ("--avg", "86401"),
            ("--power-reference", "1,2,NaN"),
            ("--power-reference", "1,0,2"),
        ] {
            assert!(Cli::try_parse_from(["asitop", flag, value]).is_err());
        }
        let config =
            Cli::try_parse_from(["asitop", "--interval", "60", "--power-reference", "40,35,8"])
                .unwrap();
        assert_eq!(config.power_reference, Some([40.0, 35.0, 8.0]));
    }
}
