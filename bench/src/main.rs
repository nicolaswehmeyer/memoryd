//! `memoryd-bench`: retrieval and speed benchmarks. `docs/benchmarks.md` describes what is measured and how to repeat it.

mod arm;
mod baseline;
mod data;
mod embed;
mod fetch;
mod fixture;
mod locomo;
mod longmemeval;
mod memory;
mod metrics;
mod provenance;
mod report;
mod run;
mod speed;
mod tune;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};

use data::Dataset;
use embed::{Embedder, Model};
use memory::Settings;

const FIXTURES: &str = "tests/fixtures";

/// Retrieval and speed benchmarks for memoryd. Run from the root of the repository.
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Where downloads are kept.
    #[arg(long, global = true, default_value = "bench/.cache")]
    cache: PathBuf,
    /// Where results are written, in a folder named after date and commit.
    #[arg(long, global = true, default_value = "bench/results")]
    output: PathBuf,
}

#[derive(Subcommand)]
enum Command {
    /// Download datasets and embedding models and compare their checksums.
    Fetch {
        #[arg(required = true)]
        what: Vec<Source>,
    },
    /// Measure every arm on the benchmarks.
    Run {
        #[command(flatten)]
        selection: Selection,
        /// Also run with the settings in this file, to compare them with the defaults.
        #[arg(long)]
        untuned: Option<PathBuf>,
        /// Run with the settings in this file instead of the defaults of the library.
        #[arg(long)]
        settings: Option<PathBuf>,
    },
    /// Search the constants on the development half of both benchmarks.
    Tune {
        /// Settings to start from instead of the defaults of the library.
        #[arg(long)]
        start: Option<PathBuf>,
        /// Include the arms with vectors.
        #[arg(long)]
        dense: bool,
        /// Threads.
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Compare other settings with the defaults on the fixtures of the repository, also with vectors.
    Fixtures {
        #[arg(long)]
        untuned: PathBuf,
        /// Settings to look at instead of the defaults of the library.
        #[arg(long)]
        settings: Option<PathBuf>,
    },
    /// Measure ingest, search and file size on generated text.
    Speed {
        /// Numbers of passages.
        #[arg(long, value_delimiter = ',', default_value = "10000,100000,1000000")]
        passages: Vec<u64>,
    },
    /// Print the tables of a results folder, or write them into a document between its markers.
    Report {
        folder: PathBuf,
        #[arg(long)]
        into: Option<PathBuf>,
    },
    /// Print the default settings of the library as JSON.
    Settings,
}

#[derive(Args)]
struct Selection {
    /// Only this benchmark.
    #[arg(long)]
    only: Option<Benchmark>,
    /// Include the arms with vectors.
    #[arg(long)]
    dense: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Source {
    /// MIT, 265 MiB.
    Longmemeval,
    /// CC BY-NC 4.0: not for commercial use.
    Locomo,
    /// The embedding models, MIT and Apache-2.0, 212 MiB.
    Models,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Benchmark {
    Longmemeval,
    Locomo,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Fetch { what } => fetch(&cli.cache, &what),
        Command::Run {
            selection,
            untuned,
            settings,
        } => {
            let mut datasets = Vec::new();
            if selection.only != Some(Benchmark::Locomo) {
                datasets.push(load_longmemeval(&cli.cache)?);
            }
            if selection.only != Some(Benchmark::Longmemeval) {
                datasets.push(load_locomo(&cli.cache)?);
            }
            let embedders = load_embedders(&cli.cache, selection.dense)?;
            let mut all = BTreeMap::from([(run::CURRENT.to_owned(), read_settings(settings)?)]);
            if untuned.is_some() {
                all.insert(run::UNTUNED.to_owned(), read_settings(untuned)?);
            }
            let folder = run::Run {
                datasets: &datasets,
                settings: all,
                embedders: &embedders,
                output: &cli.output,
            }
            .execute()?;
            print!("{}", report::all(&folder)?);
            Ok(())
        }
        Command::Tune { start, dense, jobs } => {
            let embedders = load_embedders(&cli.cache, dense)?;
            let tuned = tune::Tuner {
                longmemeval: &load_longmemeval(&cli.cache)?,
                locomo: &load_locomo(&cli.cache)?,
                fixtures: Path::new(FIXTURES),
                embedders: &embedders,
                jobs: jobs
                    .map_or_else(|| std::thread::available_parallelism().map(usize::from), Ok)?,
            }
            .tune(read_settings(start)?)?;
            let folder = cli.output.join(provenance::Provenance::collect()?.folder());
            fs::create_dir_all(&folder)?;
            run::write_json(&folder.join("tuning.json"), &tuned)?;
            run::write_json(&folder.join("tuned-settings.json"), &tuned.result)?;
            println!("{}", serde_json::to_string_pretty(&tuned.result)?);
            Ok(())
        }
        Command::Fixtures { untuned, settings } => {
            let embedders = load_embedders(&cli.cache, true)?;
            let comparison = fixture::compare(
                Path::new(FIXTURES),
                &read_settings(Some(untuned))?,
                &read_settings(settings)?,
                &embedders,
            )?;
            let folder = cli.output.join(comparison.provenance.folder());
            fs::create_dir_all(&folder)?;
            run::write_json(&folder.join("fixtures.json"), &comparison)?;
            println!("results in {}", folder.display());
            Ok(())
        }
        Command::Speed { passages } => {
            let folder = speed::run(&passages, &cli.output)?;
            println!("results in {}", folder.display());
            Ok(())
        }
        Command::Report { folder, into } => match into {
            Some(document) => report::write_into(&folder, &document),
            None => {
                print!("{}", report::all(&folder)?);
                Ok(())
            }
        },
        Command::Settings => {
            println!("{}", serde_json::to_string_pretty(&Settings::default())?);
            Ok(())
        }
    }
}

fn fetch(cache: &Path, what: &[Source]) -> Result<()> {
    for source in what {
        match source {
            Source::Longmemeval => fetch::fetch(cache, &fetch::LONGMEMEVAL)?,
            Source::Locomo => {
                println!("LoCoMo is licensed under CC BY-NC 4.0, which excludes commercial use.");
                fetch::fetch(cache, &fetch::LOCOMO)?;
            }
            Source::Models => {
                for file in Model::ALL.into_iter().flat_map(Model::files) {
                    fetch::fetch(cache, file)?;
                }
            }
        }
    }
    Ok(())
}

fn load_longmemeval(cache: &Path) -> Result<Dataset> {
    longmemeval::load(&fetch::verified(cache, &fetch::LONGMEMEVAL)?)
}

fn load_locomo(cache: &Path) -> Result<Dataset> {
    locomo::load(&fetch::verified(cache, &fetch::LOCOMO)?)
}

fn load_embedders(cache: &Path, wanted: bool) -> Result<Vec<Embedder>> {
    let models = if wanted { &Model::ALL[..] } else { &[] };
    models
        .iter()
        .map(|model| Embedder::load(cache, *model))
        .collect()
}

/// The settings in a file, or the defaults of the library.
fn read_settings(path: Option<PathBuf>) -> Result<Settings> {
    let Some(path) = path else {
        return Ok(Settings::default());
    };
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("settings in {}", path.display()))
}
