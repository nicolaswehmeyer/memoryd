//! The memory of a process as the system charges it, without what it shares with others.

use std::process::Command;

/// In MiB. On macOS the footprint, which is what the activity monitor shows; on Linux the private pages, in memory or
/// swapped out; on Windows the committed private memory.
pub fn footprint() -> f64 {
    let process = std::process::id().to_string();
    if cfg!(target_os = "linux") {
        let pages = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
        let of = |name: &str| -> f64 {
            let line = pages.lines().find(|line| line.starts_with(name)).unwrap();
            let size = line.split_whitespace().nth(1).unwrap();
            size.parse().unwrap()
        };
        (of("Private_Dirty:") + of("Private_Clean:") + of("Swap:")) / 1024.0
    } else if cfg!(target_os = "macos") {
        let text = output("footprint", &["--format", "bytes", &process]);
        let (_, rest) = text.split_once("Footprint: ").unwrap();
        bytes(rest.split_whitespace().next().unwrap())
    } else {
        let script = format!("(Get-Process -Id {process}).PrivateMemorySize64");
        bytes(output("powershell", &["-NoProfile", "-Command", &script]).trim())
    }
}

fn bytes(text: &str) -> f64 {
    text.parse::<f64>().unwrap() / 1024.0 / 1024.0
}

fn output(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}
