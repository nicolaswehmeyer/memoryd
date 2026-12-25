"""The plain data the API takes and returns."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Literal, TypeAlias

ModelName: TypeAlias = Literal["english", "multilingual", "compact", "static", "reranker"]
"""The models that can be downloaded.

- ``"english"``: vectors for English.
- ``"multilingual"``: vectors for around a hundred languages, English among them; larger.
- ``"compact"``: vectors for around a hundred languages from a newer and smaller network. Finds about as much as
  ``"multilingual"`` with two thirds of the memory.
- ``"static"``: vectors for 40 languages from a table of words, without a network. Hundreds of times faster than the
  others and by far the smallest in memory next to ``"english"``, and finds less.
- ``"reranker"``: scores for a question and a passage in English.
"""

Pooling: TypeAlias = Literal["first", "mean"]
"""How the output of an embedding model becomes one vector: ``"first"``, the first token stands for the text, or
``"mean"``, the mean of all tokens, also for a model that returns a single vector."""


@dataclass(frozen=True, slots=True)
class Recipe:
    """How an embedding model is used."""

    id: str
    """What a store records with its vectors. Has to change with everything that changes the vectors."""
    pooling: Pooling
    """How its output becomes one vector."""
    before_question: str = ""
    """What the model was trained to see in front of a question."""
    before_passage: str = ""
    """What the model was trained to see in front of a passage."""
    min_similarity: float | None = None
    """The cosine similarity that questions about something else stay below in 95 of 100 cases, if somebody has measured
    it. ``docs/design.md`` in the repository says how."""


@dataclass(frozen=True, slots=True)
class ModelInfo:
    """A model that can be downloaded."""

    name: ModelName
    """A short name, which is also that of its folder."""
    origin: str
    """Where it comes from, and its licence."""
    bytes: int
    """The size of its files."""
    recipe: Recipe | None
    """How it makes vectors; ``None`` for a reranker."""
