//! What is compiled into the program, as Cargo resolves it.

use std::process::Command;

/// The names of the packages in the program on this platform.
fn packages(features: &[&str]) -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .args(["tree", "--package", "memoryd-cli", "--edges", "normal"])
        .args([
            "--prefix",
            "none",
            "--format",
            "{p}",
            "--locked",
            "--offline",
        ])
        .args(features)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    text.lines()
        .filter_map(|line| line.split(' ').next().map(str::to_owned))
        .collect()
}

#[test]
fn only_the_build_with_models_can_download_or_run_one() {
    let plain = packages(&[]);
    let with_models = packages(&["--features", "models"]);
    assert!(plain.contains(&"rusqlite".to_owned()));
    for package in ["ureq", "rustls", "rten", "tokenizers"] {
        assert!(!plain.contains(&package.to_owned()), "{package}");
        assert!(with_models.contains(&package.to_owned()), "{package}");
    }
    // Neither has an asynchronous network stack.
    for package in ["mio", "socket2", "hyper", "openssl"] {
        assert!(!with_models.contains(&package.to_owned()), "{package}");
    }
}
