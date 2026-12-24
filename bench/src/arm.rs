//! The systems under comparison.

use memoryd::Channels;
use serde::{Deserialize, Serialize};

use crate::embed::Model;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arm {
    /// Plain FTS5 over raw turns, without the library.
    Baseline,
    Lexical,
    /// Lexical and recency.
    Recency,
    /// And the days a question names and the turns beside a hit: the library as it is without a graph and vectors.
    Words,
    /// The same with the graph channel.
    Graph,
    /// Words and vectors: the library as it is with vectors. The nearest ones are hits of their own.
    Static,
    /// The nearest vectors alone, however far they are.
    StaticOnly,
    /// The same two with the transformer.
    Transformer,
    TransformerOnly,
    Bge,
    BgeOnly,
    /// Vectors only change the order of what words found.
    BgeOrder,
    /// Reciprocal rank fusion instead of the weighted sum.
    BgeRrf,
    /// The first hits in the order of a cross-encoder.
    BgeReranked,
}

impl Arm {
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => "FTS5 baseline",
            Self::Lexical => "lexical",
            Self::Recency => "lexical + recency",
            Self::Words => "words (default without vectors)",
            Self::Graph => "words + graph",
            Self::Static => "words + static",
            Self::StaticOnly => "static only",
            Self::Transformer => "words + arctic-embed-xs",
            Self::TransformerOnly => "arctic-embed-xs only",
            Self::Bge => "words + bge-small",
            Self::BgeOnly => "bge-small only",
            Self::BgeOrder => "words + bge-small, order only",
            Self::BgeRrf => "words + bge-small, RRF",
            Self::BgeReranked => "words + bge-small + reranker",
        }
    }

    pub fn of_model(model: Model) -> &'static [Self] {
        match model {
            Model::Static => &[Self::Static, Self::StaticOnly],
            Model::Transformer => &[Self::Transformer, Self::TransformerOnly],
            Model::Bge => &[
                Self::Bge,
                Self::BgeOnly,
                Self::BgeOrder,
                Self::BgeRrf,
                Self::BgeReranked,
            ],
        }
    }

    pub fn model(self) -> Option<Model> {
        Model::ALL
            .into_iter()
            .find(|model| Self::of_model(*model).contains(&self))
    }

    /// The channels of the library; `None` for the baseline.
    pub fn channels(self) -> Option<Channels> {
        let lexical = Channels {
            lexical: true,
            ..Channels::NONE
        };
        let recency = Channels {
            recency: true,
            ..lexical
        };
        let words = Channels {
            dates: true,
            neighbours: true,
            ..recency
        };
        Some(match self {
            Self::Baseline => return None,
            Self::Lexical => lexical,
            Self::Recency => recency,
            Self::Words => words,
            Self::Graph => Channels {
                graph: true,
                ..words
            },
            Self::StaticOnly | Self::TransformerOnly | Self::BgeOnly => Channels {
                dense: true,
                ..Channels::NONE
            },
            _ => Channels {
                dense: true,
                ..words
            },
        })
    }
}
