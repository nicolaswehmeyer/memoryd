//! Where the models are on disk, and how they get there.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use sha2::{Digest, Sha256};

use super::catalog::{Download, Model};
use crate::failure::Failure;

/// Time to connect and to get an answer. The transfer itself takes as long as it takes.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Args, Clone)]
pub struct Folder {
    /// Folder of the downloaded models [default: the cache folder of the user]
    #[arg(
        long = "models",
        global = true,
        value_name = "DIR",
        env = "MEMORYD_MODELS",
        hide_env_values = true,
        display_order = 102
    )]
    models_folder: Option<PathBuf>,
}

impl Folder {
    fn root(&self) -> Result<PathBuf, Failure> {
        self.models_folder
            .clone()
            .or_else(cache_folder)
            .ok_or_else(|| {
                Failure::Failed(
                    "no cache folder; name one with --models or MEMORYD_MODELS".to_owned(),
                )
            })
    }

    pub fn of(&self, model: Model) -> Result<PathBuf, Failure> {
        Ok(self.root()?.join(model.name()))
    }

    /// Whether every file is there in its full size. The checksum was compared before a file got its name.
    pub fn has(&self, model: Model) -> bool {
        let Ok(folder) = self.of(model) else {
            return false;
        };
        model.files().iter().all(|file| {
            fs::metadata(folder.join(file.name)).is_ok_and(|found| found.len() == file.bytes)
        })
    }

    /// Downloads what is missing. The only code of this program that uses the network.
    pub fn download(&self, model: Model) -> Result<(), Failure> {
        let folder = self.of(model)?;
        fs::create_dir_all(&folder).map_err(|error| Failure::file(folder.display(), &error))?;
        for file in model.files() {
            let path = folder.join(file.name);
            if fs::metadata(&path).is_ok_and(|found| found.len() == file.bytes) {
                continue;
            }
            fetch(&file, &path)?;
        }
        Ok(())
    }
}

fn cache_folder() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let absolute = |path: PathBuf| Some(path).filter(|path| path.is_absolute());
    let base = if cfg!(windows) {
        variable("LOCALAPPDATA").and_then(absolute)
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library/Caches"))
    } else {
        let home = || std::env::home_dir().map(|home| home.join(".cache"));
        variable("XDG_CACHE_HOME").and_then(absolute).or_else(home)
    };
    Some(base?.join("memoryd").join("models"))
}

/// Writes to a temporary name and renames the file once its checksum is right.
fn fetch(file: &Download, path: &Path) -> Result<(), Failure> {
    let failed =
        |reason: &dyn std::fmt::Display| Failure::Failed(format!("{}: {reason}", file.url));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_recv_response(Some(PATIENCE))
        .https_only(true)
        .build()
        .into();
    let mut response = agent.get(file.url).call().map_err(|error| failed(&error))?;
    // One byte more than expected is enough to know that it is not the file.
    let body = response.body_mut().as_reader().take(file.bytes + 1);
    let partial = path.with_extension(format!("{}.part", std::process::id()));
    let written = copy(body, &partial).and_then(|sum| {
        if sum == file.sha256 {
            fs::rename(&partial, path)
        } else {
            Err(io::Error::other(
                "the checksum does not match, nothing was kept",
            ))
        }
    });
    written.map_err(|error| {
        // It may not exist, and the first error is the one that matters.
        let _ = fs::remove_file(&partial);
        failed(&error)
    })
}

/// Returns the SHA-256 of what was written.
fn copy(mut from: impl Read, to: &Path) -> io::Result<String> {
    let mut file = File::create(to)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = from.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read])?;
    }
    file.sync_all()?;
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_comes_with_its_checksum() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("abc");
        let sum = copy(&b"abc"[..], &path).unwrap();
        assert!(sum.starts_with("ba7816bf8f01cfea"));
        assert_eq!(fs::read(path).unwrap(), b"abc");
    }

    #[test]
    fn a_model_is_there_when_all_its_files_are() {
        let folder = tempfile::tempdir().unwrap();
        let models = Folder {
            models_folder: Some(folder.path().to_owned()),
        };
        assert!(!models.has(Model::English));
        let Ok(place) = models.of(Model::English) else {
            panic!("the folder is given")
        };
        fs::create_dir_all(&place).unwrap();
        for file in Model::English.files() {
            assert!(!models.has(Model::English));
            let handle = File::create(place.join(file.name)).unwrap();
            handle.set_len(file.bytes).unwrap();
        }
        assert!(models.has(Model::English));
        // Nothing is missing, so nothing is downloaded.
        assert!(models.download(Model::English).is_ok());
    }
}
