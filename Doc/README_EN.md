# asitop in Rust

[中文](../README.md)

A terminal monitor for Apple Silicon Macs inspired by [asitop](https://github.com/tlkh/asitop). It shows CPU groups and individual cores, GPU load, ANE power, memory, swap, disk and network activity.

## Run

Install stable Rust on macOS and run these commands from the repository root. Only live hardware sampling needs administrator privileges.

```bash
cargo build --locked --release
sudo ./target/release/asitop_in_rust --show-cores
```

To install the binary, use `cargo install --locked --path .`. Press `q`, `Esc` or `Ctrl+C` to quit.

| Option | Default | Meaning |
| --- | --- | --- |
| `--interval` | 2 | Sampling interval in seconds, 1 to 2147483 |
| `--avg` | 30 | Power averaging window in seconds, 1 to 86400 |
| `--show-cores` | Off | Show individual cores, adding frequencies and bars when space permits |
| `--max-count` | 0 | Restart the sampler after this many records. Zero disables scheduled restarts |
| `--power-reference` | Estimated by chip family | Positive CPU, GPU and ANE reference values in watts, e.g. `40,35,8` |
| `--color` | 2 | 0 through 8 select black, red, green, yellow, blue, magenta, cyan, white and light magenta |

## Reading the dashboard

- CPU groups come from the sample. Activity is averaged across cores of each type, using cluster values only when per-core data is absent. Available fields vary by machine and OS.
- Power uses the sample's `elapsed_ns` when available, then the timestamp difference or the configured interval for the first reading. The average weights the measured portion of each interval. Peaks cover this session and the chart retains the last 120 points.
- Percentages marked `ref.` compare power with estimated reference values. CPU/GPU/ANE defaults in watts are 25/25/8 for base models, 45/45/8 for Pro, 100/100/16 for Max and 150/150/16 for Ultra. The ANE percentage measures relative power only. Total power includes only these three components.
- Start with an 80×24 terminal. Resize events reflow the grid immediately. The title shows how many cores are hidden. Below 54×18 the display switches to a summary.
- The sampler streams NUL-delimited plists through a pipe with a 1 MiB record limit and a two-record queue. Startup errors are reported immediately. After startup, invalid records, an exited child or no data for two intervals (minimum five seconds) trigger a stale-data notice and up to three consecutive retries.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --release benchmark -- --ignored --nocapture
```

The release benchmark decodes the [synthetic sample](../tests/fixtures/sample.plist) and updates power statistics 20,000 times. It excludes hardware sampling, terminal output and long-term memory measurements.

## Earlier versions

These screenshots document earlier layouts and memory use.

![Default view](../IMG/IMG1.png)
![Per-core view](../IMG/IMG2.png)
![Earlier Rust version](../IMG/MEMRUST.png)
![Original Python version](../IMG/MEMPYTHON.png)
