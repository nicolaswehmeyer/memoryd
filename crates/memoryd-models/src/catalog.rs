//! The models this crate knows, with pinned revisions.

use std::borrow::Cow;

/// A file of a model.
pub(crate) struct Download {
    /// Name on disk.
    pub(crate) name: &'static str,
    #[cfg_attr(
        not(feature = "download"),
        expect(dead_code, reason = "only a download needs it")
    )]
    pub(crate) url: &'static str,
    pub(crate) sha256: &'static str,
    pub(crate) bytes: u64,
}

/// How the output of an embedding model becomes one vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Pooling {
    /// The first token stands for the text.
    First,
    /// The mean of all tokens. Also for a model that returns a single vector.
    Mean,
}

/// How an embedding model is used.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Recipe {
    /// What a store records with its vectors. Has to change with everything that changes the vectors.
    pub id: Cow<'static, str>,
    /// How its output becomes one vector.
    pub pooling: Pooling,
    /// What the model was trained to see in front of a question.
    pub before_question: Cow<'static, str>,
    /// What the model was trained to see in front of a passage.
    pub before_passage: Cow<'static, str>,
    /// The cosine similarity that questions about something else stay below in 95 of 100 cases, if somebody has measured it.
    /// `docs/design.md` of the repository says how.
    pub min_similarity: Option<f64>,
}

impl Recipe {
    /// A model that wants nothing in front of a text.
    pub fn new(id: impl Into<Cow<'static, str>>, pooling: Pooling) -> Self {
        Self {
            id: id.into(),
            pooling,
            before_question: Cow::Borrowed(""),
            before_passage: Cow::Borrowed(""),
            min_similarity: None,
        }
    }

    /// Sets [`before_question`](Self::before_question) and [`before_passage`](Self::before_passage).
    pub fn prefixes(
        mut self,
        question: impl Into<Cow<'static, str>>,
        passage: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.before_question = question.into();
        self.before_passage = passage.into();
        self
    }

    /// Sets [`min_similarity`](Self::min_similarity).
    pub fn min_similarity(mut self, similarity: f64) -> Self {
        self.min_similarity = Some(similarity);
        self
    }
}

/// A model that can be downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Model {
    /// Vectors for English.
    English,
    /// Vectors for around a hundred languages, English among them; larger.
    Multilingual,
    /// Vectors for around a hundred languages from a newer and smaller network. Finds nearly as much as
    /// [`Multilingual`](Self::Multilingual). Needs less memory on macOS and with musl; with glibc that depends on the
    /// allocator.
    Compact,
    /// Vectors for 40 languages from a table of words, without a network. Many times faster than the others, needs about as
    /// little memory as [`English`](Self::English), and finds less.
    Static,
    /// Scores for a question and a passage in English.
    Reranker,
}

impl Model {
    /// The one for whoever does not want to choose. For a hundred languages, because hardly anybody writes in one alone.
    pub const DEFAULT: Self = Self::Compact;

    /// Every model.
    pub const ALL: [Self; 5] = [
        Self::English,
        Self::Multilingual,
        Self::Compact,
        Self::Static,
        Self::Reranker,
    ];

    /// The model that made the vectors a store has recorded under this name.
    pub fn with_vectors_of(id: &str) -> Option<Self> {
        let made_them = |model: &Self| model.recipe().is_some_and(|known| known.id == id);
        Self::ALL.into_iter().find(made_them)
    }

    /// The model with this [`name`](Self::name).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| model.name() == name)
    }

    /// A short name, which is also that of its folder.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "english",
            Self::Multilingual => "multilingual",
            Self::Compact => "compact",
            Self::Static => "static",
            Self::Reranker => "reranker",
        }
    }

    /// Who trained it, who converted the file if that was somebody else, and its licence.
    pub fn origin(self) -> &'static str {
        match self {
            Self::English => "BAAI/bge-small-en-v1.5, converted by Xenova, MIT",
            Self::Multilingual => "intfloat/multilingual-e5-small, converted by Xenova, MIT",
            Self::Compact => "hotchpotch/bekko-embedding-v1-a8m, MIT",
            Self::Static => "hotchpotch/bekko-static-embedding-v1, MIT",
            Self::Reranker => {
                "cross-encoder/ms-marco-MiniLM-L6-v2, converted by Xenova, Apache-2.0"
            }
        }
    }

    /// The size of its files.
    pub fn bytes(self) -> u64 {
        self.files().iter().map(|file| file.bytes).sum()
    }

    /// How it makes vectors; `None` for a reranker.
    pub fn recipe(self) -> Option<Recipe> {
        match self {
            Self::English => Some(
                Recipe::new("bge-small-en-v1.5@int8-ea104dac", Pooling::First)
                    .prefixes(
                        "Represent this sentence for searching relevant passages: ",
                        "",
                    )
                    .min_similarity(0.72),
            ),
            Self::Multilingual => Some(
                Recipe::new("multilingual-e5-small@int8-761b726d", Pooling::Mean)
                    .prefixes("query: ", "passage: ")
                    .min_similarity(0.875),
            ),
            Self::Compact => Some(
                Recipe::new("bekko-embedding-v1-a8m@int8-table-c721113d", Pooling::Mean)
                    .min_similarity(0.52),
            ),
            Self::Static => Some(
                Recipe::new("bekko-static-embedding-v1@int8-256-c18167b8", Pooling::Mean)
                    .min_similarity(0.53),
            ),
            Self::Reranker => None,
        }
    }

    /// The weights and the tokenizer. The weights are eight-bit numbers, except that `Compact` has only its table of words,
    /// three quarters of the file, in that form.
    pub(crate) fn files(self) -> [Download; 2] {
        match self {
            Self::English => [
                Download {
                    name: "model.onnx",
                    url: "https://huggingface.co/Xenova/bge-small-en-v1.5/resolve/ea104dacec62c0de699686887e3f920caeb4f3e3/onnx/model_quantized.onnx",
                    sha256: "6c9c6101a956d62dfb5e7190c538226c0c5bb9cb27b651234b6df063ee7dbfe4",
                    bytes: 34_014_426,
                },
                Download {
                    name: "tokenizer.json",
                    url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/tokenizer.json",
                    sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
                    bytes: 711_396,
                },
            ],
            Self::Multilingual => [
                Download {
                    name: "model.onnx",
                    url: "https://huggingface.co/Xenova/multilingual-e5-small/resolve/761b726dd34fb83930e26aab4e9ac3899aa1fa78/onnx/model_quantized.onnx",
                    sha256: "f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193",
                    bytes: 118_308_185,
                },
                Download {
                    name: "tokenizer.json",
                    url: "https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/tokenizer.json",
                    sha256: "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
                    bytes: 17_082_730,
                },
            ],
            Self::Compact => [
                Download {
                    name: "model.onnx",
                    url: "https://huggingface.co/hotchpotch/bekko-embedding-v1-a8m/resolve/c721113d59a1d91b447450324f51c4b3332c924a/onnx/model.onnx",
                    sha256: "96d8cc6199e96357b21b2fb12f6d7ffd2d4abc7b182fe94b5468fbd6dc819af7",
                    bytes: 130_099_079,
                },
                Download {
                    name: "tokenizer.json",
                    url: "https://huggingface.co/hotchpotch/bekko-embedding-v1-a8m/resolve/c721113d59a1d91b447450324f51c4b3332c924a/tokenizer.json",
                    sha256: "8bd47075711f75a143d1b78e01a41cc65c1c591b00d3cfeffc23db07adce1392",
                    bytes: 34_363_442,
                },
            ],
            Self::Static => [
                Download {
                    name: "model.onnx",
                    url: "https://huggingface.co/hotchpotch/bekko-static-embedding-v1/resolve/c18167b8f244c1bc6de21ce9b710bac8a29c4615/onnx/model_int8_dim256.onnx",
                    sha256: "b79091ffcc23d499ea0dcc52d6d08e4aecccd1ca8b866d5c02e1f5c082d23158",
                    bytes: 52_000_965,
                },
                Download {
                    name: "tokenizer.json",
                    url: "https://huggingface.co/hotchpotch/bekko-static-embedding-v1/resolve/c18167b8f244c1bc6de21ce9b710bac8a29c4615/tokenizer.json",
                    sha256: "308823060352e35bf9fff6b42ef343f31cc68fa800e284568cc44e9cc0f70a73",
                    bytes: 5_104_874,
                },
            ],
            Self::Reranker => [
                Download {
                    name: "model.onnx",
                    url: "https://huggingface.co/Xenova/ms-marco-MiniLM-L-6-v2/resolve/a09144355adeed5f58c8ed011d209bf8ee5a1fec/onnx/model_quantized.onnx",
                    sha256: "e9d8ebf845c413e981c175bfe49a3bfa9b3dcce2a3ba54875ee5df5a58639fbe",
                    bytes: 23_143_499,
                },
                Download {
                    name: "tokenizer.json",
                    url: "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/233902d25c440f23af6f7d6e94d2946bac0bee0a/tokenizer.json",
                    sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
                    bytes: 711_396,
                },
            ],
        }
    }
}
