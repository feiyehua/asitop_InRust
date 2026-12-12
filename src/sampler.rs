//! Own the sampling process and its bounded, NUL-delimited output stream.
use crate::powermetrics::{self, PowermetricsReading};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{self, BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAX_RECORD: u64 = 1024 * 1024;
const MAX_RETRIES: u8 = 3;

/// Read complete records from input, retaining at most one partial plist.
/// A missing delimiter must never make the buffer grow without bound.
fn read_stream(input: impl Read, tx: &mpsc::SyncSender<Result<PowermetricsReading>>) -> Result<()> {
    let mut reader = BufReader::new(input);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let len = reader
            .by_ref()
            .take(MAX_RECORD + 1)
            .read_until(0, &mut buf)?;
        if len == 0 {
            return Ok(());
        }
        ensure!(
            buf.pop() == Some(0),
            "truncated or oversized powermetrics record"
        );
        if !buf.is_empty() && tx.send(Ok(powermetrics::decode(&buf)?)).is_err() {
            return Ok(());
        }
    }
}

struct Process {
    child: Child,
    rx: Option<Receiver<Result<PowermetricsReading>>>,
    reader: Option<JoinHandle<()>>,
    errors: Option<JoinHandle<Vec<u8>>>,
}

impl Process {
    /// Start the given command and drain both pipes independently of UI redraws.
    fn spawn(command: &mut Command) -> Result<Self> {
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not start powermetrics")?;
        let (tx, rx) = mpsc::sync_channel(2);
        let mut process = Self {
            child,
            rx: Some(rx),
            reader: None,
            errors: None,
        };
        let stdout = process.child.stdout.take().context("missing stdout")?;
        let mut stderr = process.child.stderr.take().context("missing stderr")?;
        process.errors = Some(thread::Builder::new().name("sampler-errors".into()).spawn(
            move || {
                let mut bytes = Vec::new();
                let _ = stderr.by_ref().take(4096).read_to_end(&mut bytes);
                // Continue draining after the diagnostic limit so the producer cannot block.
                let _ = io::copy(&mut stderr, &mut io::sink());
                bytes
            },
        )?);
        process.reader = Some(thread::Builder::new().name("sampler-plist".into()).spawn(
            move || {
                if let Err(err) = read_stream(stdout, &tx) {
                    let _ = tx.send(Err(err));
                }
            },
        )?);
        Ok(process)
    }

    /// Close the channel before joining a reader that may be blocked on a full queue.
    fn stop(&mut self) -> Vec<u8> {
        self.rx.take();
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(thread) = self.reader.take() {
            let _ = thread.join();
        }
        self.errors
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default()
    }

    /// Wait at most wait for one record, reporting EOF and stderr after queued data.
    fn receive(&mut self, wait: Duration) -> Result<Option<PowermetricsReading>> {
        match self
            .rx
            .as_ref()
            .context("sampler stopped")?
            .recv_timeout(wait)
        {
            Ok(result) => result.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                let errors = self.stop();
                let reason = String::from_utf8_lossy(&errors);
                let status = self.child.wait()?;
                bail!(
                    "powermetrics closed its output ({status}) {}",
                    reason.trim()
                );
            }
        }
    }
}

impl Drop for Process {
    /// Reap the child on early returns and unwinding.
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct PowerSampler {
    command: Command,
    process: Option<Process>,
    timeout: Duration,
    last_sample: Instant,
    limit: u64,
    count: u64,
    failures: u8,
    pub warning: Option<String>,
}

impl PowerSampler {
    /// Start one instance for the requested interval and optional rotation count.
    pub fn start(interval: Duration, limit: u64) -> Result<Self> {
        let mut command = Command::new("/usr/bin/nice");
        command
            .args([
                "-n",
                "10",
                "/usr/bin/powermetrics",
                "--samplers",
                "cpu_power,gpu_power,thermal",
                "-f",
                "plist",
                "-b",
                "0",
                "-i",
            ])
            .arg(interval.as_millis().to_string());
        Self::launch(command, interval, limit)
    }

    /// Keep the command for subsequent rotations and recovery attempts.
    fn launch(mut command: Command, interval: Duration, limit: u64) -> Result<Self> {
        let process = Process::spawn(&mut command)?;
        Ok(Self {
            command,
            process: Some(process),
            timeout: interval.saturating_mul(2).max(Duration::from_secs(5)),
            last_sample: Instant::now(),
            limit,
            count: 0,
            failures: 0,
            warning: None,
        })
    }

    /// Wait for the first record, failing immediately on startup or permission errors.
    pub fn first(&mut self) -> Result<PowermetricsReading> {
        let reading = self
            .process
            .as_mut()
            .context("missing sampler")?
            .receive(self.timeout)?
            .context("timed out waiting for first powermetrics sample")?;
        self.count = 1;
        self.last_sample = Instant::now();
        Ok(reading)
    }

    /// Poll without blocking keyboard input. Retry only after a successful startup.
    pub fn poll(&mut self) -> Result<Option<PowermetricsReading>> {
        if self.limit > 0 && self.count >= self.limit {
            self.process.take();
        }
        if self.process.is_none() {
            self.process = Some(Process::spawn(&mut self.command)?);
            self.last_sample = Instant::now();
            self.count = 0;
        }
        let next = self
            .process
            .as_mut()
            .context("missing sampler")?
            .receive(Duration::ZERO);
        let failure = match next {
            Ok(Some(sample)) => {
                self.last_sample = Instant::now();
                self.count += 1;
                self.failures = 0;
                self.warning = None;
                return Ok(Some(sample));
            }
            Ok(None) if self.last_sample.elapsed() < self.timeout => return Ok(None),
            Ok(None) => anyhow::anyhow!("powermetrics sample timed out"),
            Err(err) => err,
        };
        self.process.take();
        if self.failures >= MAX_RETRIES {
            return Err(failure.context("powermetrics retries exhausted"));
        }
        self.failures += 1;
        self.warning = Some(format!(
            "Stale data | retry {}/{MAX_RETRIES} | {failure:#}",
            self.failures
        ));
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
