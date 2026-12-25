//! Where the models are on disk, and how they get there.

use std::fs;
#[cfg(feature = "download")]
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::catalog::Download;
use crate::{Error, Model, Result};

/// Time to connect and to get an answer. The transfer itself takes as long as it takes.
#[cfg(feature = "download")]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// A folder with the files of models, one folder for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFolder(PathBuf);

impl ModelFolder {
    /// A folder of your choice. It is created by the first download.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// `memoryd/models` in the cache folder of the user, which the command line tool uses as well.
    ///
    /// # Errors
    ///
    /// [`Error::NoFolder`] when the user has none.
    pub fn of_user() -> Result<Self> {
        cache_folder().map(Self).ok_or(Error::NoFolder)
    }

    /// The folder of a model, whether it is there or not.
    pub fn path_of(&self, model: Model) -> PathBuf {
        self.0.join(model.name())
    }

    /// Whether every file of a model is there in its full size. Whether they are the right ones is checked when the model is
    /// loaded, which reads them anyway.
    pub fn has(&self, model: Model) -> bool {
        let folder = self.path_of(model);
        let mut files = model.files().into_iter();
        files.all(|file| is_complete(&folder.join(file.name), file.bytes))
    }

    pub(crate) fn files_of(&self, model: Model) -> Result<Files> {
        let folder = self.path_of(model);
        if self.has(model) {
            let known = Some(model);
            Ok(Files { folder, known })
        } else {
            Err(Error::Missing { model, folder })
        }
    }

    /// Downloads what is missing or damaged of a model from huggingface.co and compares the checksums. The only code of this
    /// crate that uses the network.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a file cannot be fetched, is not the expected one, or cannot be written. What was complete
    /// before stays.
    #[cfg(feature = "download")]
    pub fn download(&self, model: Model) -> Result<()> {
        let folder = self.path_of(model);
        fs::create_dir_all(&folder).map_err(|error| Error::File {
            place: folder.display().to_string(),
            reason: error.to_string(),
        })?;
        for file in model.files() {
            let path = folder.join(file.name);
            if read(&path, Some(&file)).is_err() {
                fetch(&file, &path)?;
            }
        }
        Ok(())
    }
}

/// The files of one model.
pub(crate) struct Files {
    folder: PathBuf,
    /// `None` for one that this crate has no checksums of.
    known: Option<Model>,
}

impl Files {
    pub(crate) fn unknown(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            known: None,
        }
    }

    /// A file, if it is the one that was published. What is compared is what is returned, so it cannot be exchanged in
    /// between.
    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>> {
        let files = self.known.map(Model::files);
        let expected = files.iter().flatten().find(|file| file.name == name);
        read(&self.folder.join(name), expected)
    }
}

fn read(path: &Path, expected: Option<&Download>) -> Result<Vec<u8>> {
    let failed = |reason: String| Error::File {
        place: path.display().to_string(),
        reason,
    };
    let bytes = fs::read(path).map_err(|error| failed(error.to_string()))?;
    match expected {
        Some(file) if hex(&Sha256::digest(&bytes)) != file.sha256 => Err(failed(
            "the checksum does not match, download the model again".to_owned(),
        )),
        _ => Ok(bytes),
    }
}

fn hex(sum: &[u8]) -> String {
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_complete(path: &Path, bytes: u64) -> bool {
    fs::metadata(path).is_ok_and(|found| found.len() == bytes)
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
#[cfg(feature = "download")]
fn fetch(file: &Download, path: &Path) -> Result<()> {
    let failed = |reason: &dyn std::fmt::Display| Error::File {
        place: file.url.to_owned(),
        reason: reason.to_string(),
    };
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
#[cfg(feature = "download")]
fn copy(mut from: impl Read, to: &Path) -> io::Result<String> {
    let mut file = fs::File::create(to)?;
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
    Ok(hex(&hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "download")]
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
        let models = ModelFolder::new(folder.path());
        for model in Model::ALL {
            assert_eq!(Model::from_name(model.name()), Some(model));
            let place = models.path_of(model);
            fs::create_dir_all(&place).unwrap();
            for file in model.files() {
                assert!(!models.has(model));
                assert!(matches!(models.files_of(model), Err(Error::Missing { .. })));
                let handle = fs::File::create(place.join(file.name)).unwrap();
                handle.set_len(file.bytes).unwrap();
            }
            assert!(models.has(model));
        }
    }

    #[test]
    fn a_file_of_the_right_size_with_something_else_is_not_loaded() {
        let folder = tempfile::tempdir().unwrap();
        let models = ModelFolder::new(folder.path());
        let place = models.path_of(Model::Reranker);
        fs::create_dir_all(&place).unwrap();
        for file in Model::Reranker.files() {
            let handle = fs::File::create(place.join(file.name)).unwrap();
            handle.set_len(file.bytes).unwrap();
        }
        let files = models.files_of(Model::Reranker).unwrap();
        let error = files.read("tokenizer.json").unwrap_err();
        assert!(error.to_string().contains("checksum"), "{error}");
        // A model of the caller has no checksum to compare with.
        assert!(Files::unknown(&place).read("tokenizer.json").is_ok());
        assert!(Files::unknown(&place).read("config.json").is_err());
    }

    #[test]
    fn a_file_is_read_when_its_checksum_is_right() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("abc");
        fs::write(&path, "abc").unwrap();
        let expected = Download {
            name: "abc",
            url: "",
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            bytes: 3,
        };
        assert_eq!(read(&path, Some(&expected)).unwrap(), b"abc");
    }
}
