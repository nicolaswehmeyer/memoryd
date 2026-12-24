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
    /// Lexical and recency: the library as it is without a graph and vectors.
    Recency,
    /// The same with the graph channel.
    Graph,
    /// Vectors of the static model change the order of what lexical and recency find, the default of the library.
    Static,
    /// The nearest vectors alone, however far they are.
    StaticOnly,
    /// The same two with the transformer.
    Transformer,
    TransformerOnly,
    Bge,
    BgeOnly,
}

impl Arm {
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => "FTS5 baseline",
            Self::Lexical => "lexical",
            Self::Recency => "lexical + recency",
            Self::Graph => "lexical + recency + graph",
            Self::Static => "lexical + recency + static",
            Self::StaticOnly => "static only",
            Self::Transformer => "lexical + recency + transformer",
            Self::TransformerOnly => "transformer only",
            Self::Bge => "lexical + recency + bge-small",
            Self::BgeOnly => "bge-small only",
        }
    }

    pub fn of_model(model: Model) -> [Self; 2] {
        match model {
            Model::Static => [Self::Static, Self::StaticOnly],
            Model::Transformer => [Self::Transformer, Self::TransformerOnly],
            Model::Bge => [Self::Bge, Self::BgeOnly],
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
        match self {
            Self::Baseline => None,
            Self::Lexical => Some(lexical),
            Self::Recency => Some(recency),
            Self::Graph => Some(Channels {
                graph: true,
                ..recency
            }),
            Self::Static | Self::Transformer | Self::Bge => Some(Channels {
                dense: true,
                ..recency
            }),
            Self::StaticOnly | Self::TransformerOnly | Self::BgeOnly => Some(Channels {
                dense: true,
                ..Channels::NONE
            }),
        }
    }
}
