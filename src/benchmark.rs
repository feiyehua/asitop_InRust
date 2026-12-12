//! Manual release benchmark. No root access or live hardware sampling required.
use crate::{power::PowerStats, powermetrics::decode};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

/// Replay a fixed plist and check that time-weighted totals stay stable over a long stream.
#[test]
#[ignore = "run with cargo test --locked --release benchmark -- --ignored --nocapture"]
fn replay_benchmark() {
    const INPUT: &[u8] = include_bytes!("../tests/fixtures/sample.plist");
    const RECORDS: u32 = 20_000;
    let mut stats = PowerStats::new(Duration::from_secs(30), Duration::from_secs(2));
    let start = Instant::now();
    for index in 0..RECORDS {
        let mut reading = decode(black_box(INPUT)).unwrap();
        reading.timestamp += Duration::from_millis(u64::from(index) * 2500);
        stats.record(&reading);
        black_box(&stats.rails);
    }
    let elapsed = start.elapsed();
    assert_eq!(stats.history.len(), 120);
    assert_eq!(stats.rails[3].average, 3.5);
    println!(
        "{RECORDS} synthetic records of {} bytes, {:?} per decode + update, {:.0} records/s",
        INPUT.len(),
        elapsed / RECORDS,
        f64::from(RECORDS) / elapsed.as_secs_f64()
    );
}
