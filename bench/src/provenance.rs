//! Which code and which machine a result comes from.

use std::collections::BTreeMap;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::fetch::hex;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provenance {
    /// UTC.
    pub date: String,
    pub commit: String,
    /// SHA-256 over names and contents of the library, this crate and the lock file. Identifies the code even when it was
    /// not committed yet.
    pub sources: String,
    /// Whether any of those files differ from the commit.
    pub modified: bool,
    /// Which ones. Results from before version 0.2 do not have it.
    #[serde(default)]
    pub changed: Vec<String>,
    pub rustc: String,
    pub machine: Machine,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Machine {
    pub cpu: String,
    pub cores: usize,
    /// `None` where the harness does not know how to ask.
    pub memory_gib: Option<u64>,
    pub os: String,
}

/// What the numbers depend on, relative to the root of the repository.
const SOURCES: [&str; 5] = [
    "Cargo.lock",
    "bench/Cargo.toml",
    "bench/src",
    "crates/memoryd/Cargo.toml",
    "crates/memoryd/src",
];

impl Provenance {
    pub fn collect() -> Result<Self> {
        let root = output("git", &["rev-parse", "--show-toplevel"])?;
        let git = |arguments: &[&str]| {
            let mut all = vec!["-C", &root];
            all.extend(arguments);
            all.extend(SOURCES);
            output("git", &all)
        };
        let listed = git(&["ls-files", "-co", "--exclude-standard", "--"])?;
        let mut files: Vec<&str> = listed.lines().collect();
        files.sort_unstable();
        files.dedup();
        let mut hasher = Sha256::new();
        for file in files {
            // A file deleted from the working tree is still listed.
            if let Ok(content) = std::fs::read(format!("{root}/{file}")) {
                hasher.update(file.as_bytes());
                hasher.update((content.len() as u64).to_le_bytes());
                hasher.update(content);
            }
        }
        let status = git(&["status", "--porcelain", "--"])?;
        let changed: Vec<String> = status
            .lines()
            // Two letters say how it differs.
            .filter_map(|line| line.trim_start().split_once(' '))
            .map(|(_, path)| path.trim_start().to_owned())
            .collect();
        Ok(Self {
            date: jiff::Timestamp::now().strftime("%Y-%m-%d").to_string(),
            commit: output("git", &["rev-parse", "--short=10", "HEAD"])?,
            sources: hex(&hasher.finalize()),
            modified: !changed.is_empty(),
            changed,
            rustc: output("rustc", &["--version"])?,
            machine: Machine::read()?,
        })
    }

    /// Name of the folder with the results.
    pub fn folder(&self) -> String {
        format!("{}-{}", self.date, self.commit)
    }
}

impl Machine {
    fn read() -> Result<Self> {
        let cores = std::thread::available_parallelism()?.get();
        if cfg!(target_os = "macos") {
            let bytes: u64 = output("sysctl", &["-n", "hw.memsize"])?.parse()?;
            return Ok(Self {
                cpu: output("sysctl", &["-n", "machdep.cpu.brand_string"])?,
                cores,
                memory_gib: Some(bytes >> 30),
                os: format!("macOS {}", output("sw_vers", &["-productVersion"])?),
            });
        }
        if !cfg!(target_os = "linux") {
            return Ok(Self {
                cpu: std::env::var("PROCESSOR_IDENTIFIER")
                    .unwrap_or_else(|_| std::env::consts::ARCH.to_owned()),
                cores,
                memory_gib: None,
                os: std::env::consts::OS.to_owned(),
            });
        }
        let cpu = fields("/proc/cpuinfo", ':')?;
        let memory = fields("/proc/meminfo", ':')?;
        let release = fields("/etc/os-release", '=')?;
        let field = |fields: &BTreeMap<String, String>, name: &str| {
            fields.get(name).cloned().unwrap_or_default()
        };
        let kib: u64 = field(&memory, "MemTotal")
            .trim_end_matches(" kB")
            .parse()
            .context("MemTotal")?;
        Ok(Self {
            // Missing on ARM.
            cpu: Some(field(&cpu, "model name"))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| std::env::consts::ARCH.to_owned()),
            cores,
            memory_gib: Some(kib >> 20),
            os: field(&release, "PRETTY_NAME"),
        })
    }
}

fn fields(path: &str, separator: char) -> Result<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    Ok(text
        .lines()
        .filter_map(|line| line.split_once(separator))
        .map(|(name, value)| {
            (
                name.trim().to_owned(),
                value.trim().trim_matches('"').to_owned(),
            )
        })
        .collect())
}

fn output(program: &str, arguments: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .with_context(|| format!("running {program}"))?;
    ensure!(
        output.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
