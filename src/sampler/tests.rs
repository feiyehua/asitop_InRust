use super::*;

const SAMPLE: &str = include_str!("../../tests/fixtures/sample.plist");

/// Reject incomplete frames even when a valid sample precedes the break.
#[test]
fn bounded_framing() {
    let (tx, rx) = mpsc::sync_channel(2);
    let data = format!("{SAMPLE}\0{SAMPLE}\0<plist>");
    assert!(read_stream(data.as_bytes(), &tx).is_err());
    assert!(rx.try_recv().unwrap().is_ok());
    assert!(rx.try_recv().unwrap().is_ok());
    assert!(rx.try_recv().is_err());
    assert!(read_stream(io::repeat(b'x'), &tx).is_err());
    assert!(read_stream(&b"<plist/>\0"[..], &tx).is_err());
}

/// Verify that a failed child surfaces its own diagnostic instead of a timeout.
#[test]
fn startup_failure() {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", "echo sample-denied >&2; exit 2"]);
    let mut sampler = PowerSampler::launch(cmd, Duration::from_secs(1), 0).unwrap();
    assert!(
        sampler
            .first()
            .unwrap_err()
            .to_string()
            .contains("sample-denied")
    );
}

/// Rotate a full queue and ensure the new child can deliver another frame.
#[test]
fn scheduled_restart() {
    let mut cmd = Command::new("/usr/bin/printf");
    cmd.arg("%s\\0").args([SAMPLE; 8]);
    let mut sampler = PowerSampler::launch(cmd, Duration::from_secs(1), 1).unwrap();
    sampler.first().unwrap();
    let old = sampler.process.as_ref().unwrap().child.id();
    let start = Instant::now();
    while sampler.poll().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(10));
    }
    assert_ne!(old, sampler.process.as_ref().unwrap().child.id());
}

/// After the initial success, permanent failures must stop at the retry limit.
#[test]
fn bounded_retries() {
    let mut cmd = Command::new("/usr/bin/printf");
    cmd.arg("%s\\0").arg(SAMPLE);
    let mut sampler = PowerSampler::launch(cmd, Duration::from_secs(1), 0).unwrap();
    sampler.first().unwrap();
    sampler.command = Command::new("/usr/bin/false");
    let start = Instant::now();
    while sampler.poll().is_ok() {
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(sampler.failures, MAX_RETRIES);
    assert!(sampler.warning.unwrap().contains("Stale"));
}

/// A stalled process must be reaped and its warning cleared on a successful retry.
#[test]
fn timeout_and_recovery() {
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        r#"printf '%s\0' "$1"; exec /bin/sleep 20"#,
        "fixture",
        SAMPLE,
    ]);
    let mut sampler = PowerSampler::launch(cmd, Duration::from_secs(60), 0).unwrap();
    sampler.first().unwrap();
    sampler.last_sample = Instant::now() - sampler.timeout;
    assert!(sampler.poll().unwrap().is_none());
    assert!(sampler.warning.as_deref().unwrap().contains("timed out"));
    let start = Instant::now();
    while sampler.poll().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(sampler.warning.is_none());
    assert_eq!(sampler.failures, 0);
}
