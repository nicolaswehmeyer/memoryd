use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use clap::Args;
use memoryd::{Document, Error, Store, Timestamp};
use serde_json::Value;

use crate::failure::{Failure, warn};
use crate::input;
use crate::languages::NewStore;
use crate::output::Output;
use crate::render;
use crate::store::Location;

const EXTENSIONS: [&str; 3] = ["md", "markdown", "txt"];

/// What is read and stored at a time: enough to be fast, and little enough that memory and other writers do not suffer.
const BATCH_FILES: usize = 500;
const BATCH_BYTES: usize = 32 * 1024 * 1024;

/// Store Markdown and text files, replacing earlier versions
///
/// Directories are read recursively: files ending in .md, .markdown or .txt, without hidden files and symbolic links.
/// The id of a file is its path relative to the directory given, or its name if the file itself was given. The title is
/// the first heading, the time is when the file was last changed.
#[derive(Args)]
pub struct Add {
    /// Files or directories
    #[arg(required = true, value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Make ids relative to this directory instead
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Collection to file them under, for example a project
    #[arg(long, value_name = "NAME")]
    collection: Option<String>,
    /// Keep this with them, to filter by and to get back with hits; can be repeated
    #[arg(long = "metadata", value_name = "KEY=VALUE", value_parser = input::metadata)]
    metadata: Vec<(String, Value)>,
    #[command(flatten)]
    new: NewStore,
}

impl Add {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let files = self.files()?;
        let metadata = if self.metadata.is_empty() {
            Value::Null
        } else {
            Value::Object(self.metadata.iter().cloned().collect())
        };
        let failed = location.create_with(&self.new, |store| {
            let mut failed = 0;
            let mut batch = Vec::new();
            let mut bytes = 0;
            for (id, path) in &files {
                match read(id, path) {
                    Ok(mut document) => {
                        document.collection.clone_from(&self.collection);
                        document.metadata.clone_from(&metadata);
                        bytes += document.text.len();
                        batch.push(document);
                    }
                    Err(error) => {
                        warn(&format!("{}: {error}", path.display()));
                        failed += 1;
                    }
                }
                if batch.len() == BATCH_FILES || bytes >= BATCH_BYTES {
                    failed += put(store, &batch, output)?;
                    batch.clear();
                    bytes = 0;
                }
            }
            Ok(failed + put(store, &batch, output)?)
        })?;
        if failed > 0 {
            return Err(Failure::Failed(format!(
                "{failed} of {} files were not stored",
                files.len()
            )));
        }
        Ok(())
    }

    /// Ids and paths of all files, in the order given. Two files with the same id would replace each other.
    fn files(&self) -> Result<Vec<(String, PathBuf)>, Failure> {
        let root = self.root.as_deref().map(canonical).transpose()?;
        let mut files = Vec::new();
        let mut seen: HashMap<String, PathBuf> = HashMap::new();
        for given in &self.paths {
            let path = canonical(given)?;
            let mut found = Vec::new();
            let base = if path.is_dir() {
                collect(&path, &mut found)?;
                if found.is_empty() {
                    return Err(Failure::Failed(format!(
                        "{} has no .md, .markdown or .txt files",
                        given.display()
                    )));
                }
                path.as_path()
            } else {
                found.push(path.clone());
                path.parent().unwrap_or(&path)
            };
            for file in found {
                let id = id(root.as_deref().unwrap_or(base), &file)?;
                match seen.get(&id) {
                    Some(other) if *other == file => {}
                    Some(other) => {
                        return Err(Failure::Failed(format!(
                            "{} and {} would both get the id {id}; set --root to a directory above both",
                            other.display(),
                            file.display()
                        )));
                    }
                    None => {
                        seen.insert(id.clone(), file.clone());
                        files.push((id, file));
                    }
                }
            }
        }
        Ok(files)
    }
}

/// Stores the documents and returns how many the store refused.
fn put(store: &Store, documents: &[Document], output: Output) -> Result<usize, Failure> {
    let mut refused = 0;
    let stored = match store.put_documents(documents) {
        Ok(stored) => stored,
        // One document can refuse the whole batch, so each gets its own try.
        Err(Error::InvalidInput { .. } | Error::SourceKindMismatch { .. }) => {
            let mut stored = Vec::new();
            for document in documents {
                match store.put_document(document) {
                    Ok(one) => stored.push(one),
                    Err(
                        error @ (Error::InvalidInput { .. } | Error::SourceKindMismatch { .. }),
                    ) => {
                        warn(&format!("{}: {error}", document.id));
                        refused += 1;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            stored
        }
        Err(error) => return Err(error.into()),
    };
    for stored in &stored {
        output.step(stored, |stored| render::stored(stored, "passage"))?;
    }
    Ok(refused)
}

/// The absolute path without `.` and `..`. A link given as the last part keeps its own name.
fn canonical(path: &Path) -> Result<PathBuf, Failure> {
    let resolve = || match path.file_name() {
        Some(name) if !path.is_dir() => {
            let parent = path.parent().filter(|parent| *parent != Path::new(""));
            let file = parent.unwrap_or(Path::new(".")).canonicalize()?.join(name);
            fs::metadata(&file).map(|_| file)
        }
        _ => path.canonicalize(),
    };
    resolve().map_err(|error| Failure::file(path.display(), &error))
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), Failure> {
    let entries = fs::read_dir(directory)
        .and_then(Iterator::collect::<io::Result<Vec<_>>>)
        .map_err(|error| Failure::file(directory.display(), &error))?;
    let mut paths: Vec<PathBuf> = entries.iter().map(fs::DirEntry::path).collect();
    paths.sort();
    for path in paths {
        let hidden = path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
        if hidden || path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.is_file() && is_text(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn is_text(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The path below `root` with `/` between its parts on every platform.
fn id(root: &Path, file: &Path) -> Result<String, Failure> {
    let relative = file.strip_prefix(root).map_err(|_| {
        Failure::Failed(format!(
            "{} is not inside {}; choose a --root above it",
            file.display(),
            root.display()
        ))
    })?;
    let parts: Option<Vec<&str>> = relative
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    parts.map(|parts| parts.join("/")).ok_or_else(|| {
        Failure::Failed(format!(
            "{} is not valid UTF-8 and cannot be an id; rename the file",
            file.display()
        ))
    })
}

fn read(id: &str, path: &Path) -> io::Result<Document> {
    let text = fs::read_to_string(path)?;
    // Some file systems do not record when a file was changed.
    let changed = fs::metadata(path)?.modified().ok();
    Ok(Document {
        title: first_heading(&text).map(str::to_owned),
        time: changed.and_then(timestamp),
        ..Document::new(id, text)
    })
}

fn timestamp(time: std::time::SystemTime) -> Option<Timestamp> {
    let since_epoch = time.duration_since(std::time::UNIX_EPOCH).ok()?;
    Timestamp::from_millis(since_epoch.as_millis().try_into().ok()?).ok()
}

/// The text of the first `#` heading outside front matter and code blocks.
fn first_heading(text: &str) -> Option<&str> {
    let mut fence: Option<&str> = None;
    without_front_matter(text).lines().find_map(|line| {
        let content = line.trim();
        if let Some(open) = fence {
            if content.starts_with(open) {
                fence = None;
            }
            return None;
        }
        fence = ["```", "~~~"]
            .into_iter()
            .find(|mark| content.starts_with(mark));
        let title = content.trim_start_matches('#');
        let level = content.len() - title.len();
        let title = title.strip_prefix(char::is_whitespace)?.trim();
        ((1..=6).contains(&level) && !title.is_empty()).then_some(title)
    })
}

fn without_front_matter(text: &str) -> &str {
    let is_mark = |line: &str| line.trim_end_matches(['\r', '\n']) == "---";
    let mut end = 0;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        end += line.len();
        match (index, is_mark(line)) {
            (0, false) => return text,
            (1.., true) => return &text[end..],
            _ => {}
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_the_first_real_heading() {
        for (text, title) in [
            ("# Bread\n\nFlour.", Some("Bread")),
            ("Intro\n\n## C#\n# Later", Some("C#")),
            ("---\n# comment\ntags: a\n---\n# Bread", Some("Bread")),
            ("---\r\n# comment\r\n---\r\n# Bread\r\n", Some("Bread")),
            ("---\n# comment\n---", None),
            ("---\n\n# Bread", Some("Bread")),
            ("```sh\n# comment\n```\n# Bread", Some("Bread")),
            ("#hashtag\n#\n####### seven", None),
            ("", None),
        ] {
            assert_eq!(first_heading(text), title, "{text:?}");
        }
    }
}
