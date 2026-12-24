//! The models this program can download and run, with pinned revisions.

use clap::ValueEnum;

/// A file of a model.
pub struct Download {
    /// Name on disk.
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// How the output of an embedding model becomes one vector.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pooling {
    /// The first token stands for the text.
    First,
    /// The mean of all tokens.
    Mean,
}

pub struct Embedding {
    /// What a store records with its vectors. Changes with everything that changes the vectors.
    pub id: &'static str,
    pub pooling: Pooling,
    /// What the model was trained to see in front of a question and of a passage.
    pub before_question: &'static str,
    pub before_passage: &'static str,
    /// The similarity that questions about something else stay below in 95 of 100 cases, see `docs/design.md`.
    pub min_similarity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Model {
    /// English
    English,
    /// Reads questions and passages together to improve the order; English
    Reranker,
}

impl Model {
    pub const ALL: [Self; 2] = [Self::English, Self::Reranker];

    /// As the command line spells it. Also the name of its folder.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "english",
            Self::Reranker => "reranker",
        }
    }

    /// Where it comes from, and its licence.
    pub fn origin(self) -> &'static str {
        match self {
            Self::English => "BAAI/bge-small-en-v1.5, MIT",
            Self::Reranker => "cross-encoder/ms-marco-MiniLM-L6-v2, Apache-2.0",
        }
    }

    /// `None` for the reranker.
    pub fn embedding(self) -> Option<Embedding> {
        match self {
            Self::English => Some(Embedding {
                id: "bge-small-en-v1.5@int8-ea104dac",
                pooling: Pooling::First,
                before_question: "Represent this sentence for searching relevant passages: ",
                before_passage: "",
                min_similarity: 0.7,
            }),
            Self::Reranker => None,
        }
    }

    /// The weights, as eight-bit numbers, and the tokenizer.
    pub fn files(self) -> [Download; 2] {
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
