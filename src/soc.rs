use plist::Value;
use std::{io::Cursor, process::Command};

#[derive(Debug, Clone)]
pub struct SocInfo {
    pub name: String,
    pub cpu_count: Option<u32>,
    pub gpu_core_count: Option<u32>,
    /// Display references in watts, never measured hardware limits.
    pub reference: [f64; 3],
}

impl SocInfo {
    /// Read local hardware once, using explicit reference watts when provided.
    pub fn detect(reference: Option<[f64; 3]>) -> Self {
        let name =
            read_sysctl("machdep.cpu.brand_string").unwrap_or_else(|| "Apple Silicon".into());
        let cpu_count = read_sysctl("hw.logicalcpu").and_then(|s| s.parse().ok());
        let gpu_core_count = Command::new("/usr/sbin/system_profiler")
            .args(["-xml", "-detailLevel", "basic", "SPDisplaysDataType"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| gpu_count(&out.stdout));
        let estimated = if name.ends_with("Ultra") {
            [150.0, 150.0, 16.0]
        } else if name.ends_with("Max") {
            [100.0, 100.0, 16.0]
        } else if name.ends_with("Pro") {
            [45.0, 45.0, 8.0]
        } else {
            [25.0, 25.0, 8.0]
        };
        Self {
            name,
            cpu_count,
            gpu_core_count,
            reference: reference.unwrap_or(estimated),
        }
    }
}

/// Extract the GPU count from profiler records without relying on translated labels.
fn gpu_count(xml: &[u8]) -> Option<u32> {
    let report = Value::from_reader(Cursor::new(xml)).ok()?;
    report
        .as_array()?
        .iter()
        .filter_map(|section| section.as_dictionary()?.get("_items")?.as_array())
        .flatten()
        .find_map(|card| {
            let value = card.as_dictionary()?.get("sppci_cores")?;
            value
                .as_string()
                .and_then(|s| s.parse().ok())
                .or_else(|| u32::try_from(value.as_unsigned_integer()?).ok())
        })
}

/// Read one named sysctl, ignoring unavailable keys and empty responses.
fn read_sysctl(key: &str) -> Option<String> {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() { None } else { Some(value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Profiler field type may differ between OS releases.
    #[test]
    fn gpu_inventory() {
        for value in ["<string>16</string>", "<integer>16</integer>"] {
            let report = format!(
                r#"<plist version="1.0"><array><dict><key>_items</key><array><dict><key>sppci_cores</key>{value}</dict></array></dict></array></plist>"#
            );
            assert_eq!(gpu_count(report.as_bytes()), Some(16));
        }
    }
}
