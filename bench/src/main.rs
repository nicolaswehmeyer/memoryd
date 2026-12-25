//! `memoryd-bench`: retrieval and speed benchmarks. `docs/benchmarks.md` describes what is measured and how to repeat it.

mod arm;
mod baseline;
mod compare;
mod data;
mod embed;
mod federation;
mod fetch;
mod fixture;
mod german;
mod locomo;
mod longmemeval;
mod memory;
mod metrics;
mod mixed;
#[cfg(feature = "models")]
mod models;
mod multilingual;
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

use memoryd::Language;

use data::{Dataset, Split};
use embed::{Embedder, Model, Reranker};
use memory::Settings;

const FIXTURES: &str = "tests/fixtures";

/// Retrieval and speed benchmarks for memoryd. Run from the top folder of the repository.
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
        /// Only the questions of one half. A change to search is compared on the development half.
        #[arg(long)]
        half: Option<Split>,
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
    /// Compare two stores that are searched as one with a single store that has everything.
    Federation {
        #[command(flatten)]
        selection: Selection,
        /// Only the questions of one half.
        #[arg(long)]
        half: Option<Split>,
    },
    /// Measure a local model on the notes in several languages and on the development halves.
    #[cfg(feature = "models")]
    Models {
        /// `english`, `multilingual` or another name, or a folder with `model.onnx` and `tokenizer.json`.
        model: String,
        /// Where the known models are, if not in the cache folder of the user.
        #[arg(long)]
        folder: Option<PathBuf>,
        /// The similarity from which a vector alone is enough, instead of that of the model.
        #[arg(long)]
        min_similarity: Option<f64>,
        /// Leave out the benchmarks.
        #[arg(long)]
        fixtures_only: bool,
    },
    /// Measure the notes in German, Spanish and French: by words and with hints.
    Languages {
        /// Settings instead of the defaults of the library.
        #[arg(long)]
        settings: Option<PathBuf>,
        /// Which of the questions; settings are chosen on the first half.
        #[arg(long, default_value = "all")]
        part: multilingual::Part,
        /// Print every question with what came first, in this mode.
        #[arg(long, value_parser = ["ask", "inject"])]
        show: Option<String>,
    },
    /// Measure notes in three languages in one store: by words, with vectors, and with a question in several phrasings.
    Mixed {
        /// Also with the vectors of these models.
        #[cfg(feature = "models")]
        #[arg(long)]
        model: Vec<String>,
        /// Where the known models are, if not in the cache folder of the user.
        #[cfg(feature = "models")]
        #[arg(long)]
        folder: Option<PathBuf>,
        /// Print every question with what came first.
        #[arg(long)]
        show: bool,
    },
    /// Measure ingest, search and file size on generated text.
    Speed {
        /// Numbers of passages.
        #[arg(long, value_delimiter = ',', default_value = "10000,100000,1000000")]
        passages: Vec<u64>,
        /// Also search with a reranker.
        #[arg(long)]
        rerank: bool,
    },
    /// Measure ingest, search and file size on generated German text, with many compounds and with an ordinary number, and on
    /// text in English and in three languages.
    German {
        /// Numbers of passages.
        #[arg(long, value_delimiter = ',', default_value = "5000,100000,1000000")]
        passages: Vec<u64>,
    },
    /// Print the tables of a results folder, or write them into a document between its markers.
    Report {
        folder: PathBuf,
        #[arg(long)]
        into: Option<PathBuf>,
    },
    /// Write the datasets for the adapters in `bench/compare`, and what the baseline returns.
    Export {
        #[arg(long, default_value = "bench/.cache/compare")]
        folder: PathBuf,
    },
    /// Write what memoryd returns, like an adapter, to `<folder>/<benchmark>.<label>.jsonl`.
    Own {
        benchmark: Benchmark,
        #[arg(long)]
        label: String,
        /// Only the questions of one half.
        #[arg(long)]
        half: Option<Split>,
        /// Search with the vectors of this model as well.
        #[arg(long)]
        model: Option<Model>,
        /// Put the first hits into the order of a cross-encoder.
        #[arg(long)]
        rerank: bool,
        /// Similarity from which a vector alone is enough; -1 for always.
        #[arg(long, allow_negative_numbers = true)]
        min_similarity: Option<f64>,
        /// Settings instead of the defaults of the library.
        #[arg(long)]
        settings: Option<PathBuf>,
        #[arg(long, default_value = "bench/.cache/compare")]
        folder: PathBuf,
    },
    /// Score what systems returned. The first file is what the others are compared with.
    Score {
        benchmark: Benchmark,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only the questions of one half.
        #[arg(long)]
        half: Option<Split>,
        /// Also write the numbers as JSON.
        #[arg(long)]
        json: Option<PathBuf>,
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
    /// Include the arm with a reranker, which takes much longer than all others.
    #[arg(long, requires = "dense")]
    rerank: bool,
}

impl Selection {
    fn datasets(&self, cache: &Path, half: Option<Split>) -> Result<Vec<Dataset>> {
        [Benchmark::Longmemeval, Benchmark::Locomo]
            .into_iter()
            .filter(|benchmark| self.only.is_none_or(|only| only == *benchmark))
            .map(|benchmark| load(cache, benchmark, half))
            .collect()
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Source {
    /// MIT, 265 MiB.
    Longmemeval,
    /// CC BY-NC 4.0: not for commercial use.
    Locomo,
    /// The embedding models, MIT and Apache-2.0, 340 MiB.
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
            half,
        } => {
            let datasets = selection.datasets(&cli.cache, half)?;
            let embedders = load_embedders(&cli.cache, selection.dense)?;
            let reranker = selection
                .rerank
                .then(|| Reranker::load(&cli.cache))
                .transpose()?;
            let mut all = BTreeMap::from([(run::CURRENT.to_owned(), read_settings(settings)?)]);
            if untuned.is_some() {
                all.insert(run::UNTUNED.to_owned(), read_settings(untuned)?);
            }
            let folder = run::Run {
                datasets: &datasets,
                settings: all,
                embedders: &embedders,
                reranker: reranker.as_ref(),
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
        Command::Federation { selection, half } => {
            let datasets = selection.datasets(&cli.cache, half)?;
            let embedder = selection
                .dense
                .then(|| Embedder::load(&cli.cache, Model::Bge))
                .transpose()?;
            federation::run(&datasets, embedder.as_ref())
        }
        #[cfg(feature = "models")]
        Command::Models {
            model,
            folder,
            min_similarity,
            fixtures_only,
        } => {
            let mut datasets = Vec::new();
            if !fixtures_only {
                for benchmark in [Benchmark::Locomo, Benchmark::Longmemeval] {
                    datasets.push(load(&cli.cache, benchmark, Some(Split::Development))?);
                }
            }
            let embedder = models::load(&model, folder)?;
            models::run(embedder, Path::new(FIXTURES), &datasets, min_similarity)
        }
        Command::Languages {
            settings,
            part,
            show,
        } => languages(&read_settings(settings)?, part, show.as_deref()),
        Command::Mixed {
            #[cfg(feature = "models")]
            model,
            #[cfg(feature = "models")]
            folder,
            show,
        } => {
            println!("{}", mixed::header());
            for (name, language) in [
                ("words", Language::Automatic),
                ("words, all as English", Language::English),
            ] {
                mixed::Mixed::load(Path::new(FIXTURES), language)?.print(name, None, show)?;
            }
            #[cfg(feature = "models")]
            for name in model {
                let embedder = models::load(&name, folder.clone())?;
                let threshold = embedder.recipe().min_similarity;
                let mixed = mixed::Mixed::load(Path::new(FIXTURES), Language::Automatic)?;
                mixed.embed(&embedder, threshold)?;
                mixed.print(&format!("words and `{name}`"), Some(&embedder), show)?;
            }
            Ok(())
        }
        Command::Speed { passages, rerank } => {
            let reranker = rerank.then(|| Reranker::load(&cli.cache)).transpose()?;
            let folder = speed::run(&passages, reranker.as_ref(), &cli.output)?;
            println!("results in {}", folder.display());
            Ok(())
        }
        Command::German { passages } => {
            let folder = german::run(&passages, &cli.output)?;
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
        Command::Export { folder } => {
            for benchmark in [Benchmark::Longmemeval, Benchmark::Locomo] {
                let dataset = load(&cli.cache, benchmark, None)?;
                compare::export(&dataset, &folder)?;
                compare::run_baseline(&dataset, &folder)?;
            }
            Ok(())
        }
        Command::Own {
            benchmark,
            label,
            half,
            model,
            rerank,
            min_similarity,
            settings,
            folder,
        } => {
            let embedder = model
                .map(|model| Embedder::load(&cli.cache, model))
                .transpose()?;
            let reranker = rerank.then(|| Reranker::load(&cli.cache)).transpose()?;
            compare::Own {
                label: &label,
                settings: read_settings(settings)?,
                embedder: embedder.as_ref(),
                reranker: reranker.as_ref(),
                min_similarity,
            }
            .run(&load(&cli.cache, benchmark, half)?, &folder)
        }
        Command::Score {
            benchmark,
            files,
            half,
            json,
        } => compare::score(&load(&cli.cache, benchmark, half)?, &files, json.as_deref()),
        Command::Settings => {
            println!("{}", serde_json::to_string_pretty(&Settings::default())?);
            Ok(())
        }
    }
}

fn languages(settings: &Settings, part: multilingual::Part, show: Option<&str>) -> Result<()> {
    let show = show.map(|mode| match mode {
        "inject" => memoryd::Mode::Inject,
        _ => memoryd::Mode::Ask,
    });
    for language in multilingual::LANGUAGES {
        println!("\n{}\n\n{}", language.code(), multilingual::HEADER);
        let corpus = multilingual::Corpus::load(Path::new(FIXTURES), language, settings)?;
        let measured = corpus.measure(settings, part, show)?;
        println!("{}", multilingual::line("words", &measured));
        for (file, name) in multilingual::HINTS {
            if corpus.use_hints(file)? {
                let measured = corpus.measure(settings, part, show)?;
                println!("{}", multilingual::line(name, &measured));
            }
        }
    }
    Ok(())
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
                let models = Model::ALL.into_iter().flat_map(Model::files);
                for file in models.chain(&fetch::RERANKER) {
                    fetch::fetch(cache, file)?;
                }
            }
        }
    }
    Ok(())
}

fn load(cache: &Path, benchmark: Benchmark, half: Option<Split>) -> Result<Dataset> {
    let mut dataset = match benchmark {
        Benchmark::Longmemeval => load_longmemeval(cache)?,
        Benchmark::Locomo => load_locomo(cache)?,
    };
    if let Some(half) = half {
        dataset.keep(half);
    }
    Ok(dataset)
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
