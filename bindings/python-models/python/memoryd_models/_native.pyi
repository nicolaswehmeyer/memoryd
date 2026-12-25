from array import array
from collections.abc import Sequence
from os import PathLike
from typing import final

from ._types import ModelInfo, ModelName, Recipe


def models() -> list[ModelInfo]:
    """The known models in a fixed order."""


def download(model: ModelName = "compact", folder: str | PathLike[str] | None = None) -> None:
    """Downloads what is missing of a model from huggingface.co and compares the checksums.

    Without ``model`` it is ``compact``, 164 MB, which knows a hundred languages.

    Nothing else in this package uses the network. Without ``folder`` the files go to ``memoryd/models`` in the cache
    folder of the user, which the command line tool of memoryd uses as well. Raises :class:`ModelFileError` when a file
    cannot be fetched, is not the expected one, or cannot be written. What was complete before stays.

    Other threads go on meanwhile. Ctrl-C has an effect only after the download.
    """


def has(model: ModelName, folder: str | PathLike[str] | None = None) -> bool:
    """Whether every file of a model is there in its full size."""


@final
class LocalEmbedder:
    """A model that turns text into vectors, usable as the embedder of a memoryd store.

    ``model`` is the name of a known model, whose files have to be in ``folder`` already, see :func:`download`; without
    ``folder`` in the cache folder of the user. By default it is ``compact``, which knows a hundred languages. Raises
    :class:`ModelNotFoundError` when the files are not there, and :class:`WrongKindError` for a reranker.
    :meth:`from_files` takes a model of your own.

    ``threads`` is the most threads at a time, from 1 to 16; a batch is divided among them, one text for each. By default
    half of the processors and at most 4, so that an application stays responsive. ``idle`` says how long the model stays in
    memory after its last use, in seconds: five minutes by default, and ``None`` for as long as this object exists.

    Loads on first use, so making one costs nothing and the first call takes longer. Can be shared between threads; calls
    run side by side, and other Python threads run meanwhile.
    """

    def __init__(
        self,
        model: ModelName = "compact",
        folder: str | PathLike[str] | None = None,
        *,
        threads: int | None = None,
        idle: float | None = ...,
    ) -> None: ...

    @staticmethod
    def from_files(
        folder: str | PathLike[str],
        recipe: Recipe,
        *,
        threads: int | None = None,
        idle: float | None = ...,
    ) -> LocalEmbedder:
        """A model of your own: a folder with ``model.onnx``, which takes ``input_ids``, ``attention_mask`` and optionally
        ``token_type_ids``, and the ``tokenizer.json`` that belongs to it.

        The files are read on first use. ``recipe`` says how the model is used.
        """

    @property
    def model(self) -> str:
        """What a store records with its vectors. Changes with everything that changes the vectors."""

    @property
    def min_similarity(self) -> float | None:
        """The cosine similarity that questions about something else stay below in 95 of 100 cases, if somebody has measured
        it.
        """

    def embed_passages(self, texts: Sequence[str], /) -> list[array[float]]:
        """A vector for each passage, in the same order. Raises :class:`ModelFileError` when a file of the model cannot
        be read or is not the one that was downloaded, and :class:`ModelRuntimeError` when the model cannot be
        loaded or run.
        """

    def embed_query(self, text: str, /) -> array[float]:
        """The vector of a question. Raises :class:`ModelFileError` when a file of the model cannot be read or is not
        the one that was downloaded, and :class:`ModelRuntimeError` when the model cannot be loaded or run.
        """

    def is_loaded(self) -> bool:
        """Whether the model is in memory. False while it is still being loaded."""

    def unload(self) -> None:
        """Lets go of the model now instead of after ``idle``. The next call loads it again."""


@final
class LocalReranker:
    """A model that reads a question and a passage together and says how well the passage answers it, usable as the reranker
    of a memoryd store.

    The arguments are those of :class:`LocalEmbedder`. Raises :class:`WrongKindError` for a model that makes vectors.
    """

    def __init__(
        self,
        model: ModelName,
        folder: str | PathLike[str] | None = None,
        *,
        threads: int | None = None,
        idle: float | None = ...,
    ) -> None: ...

    def __call__(self, question: str, passages: Sequence[str], /) -> list[float]:
        """A score for each passage, in the same order; higher is better. Raises :class:`ModelFileError` when a file of
        the model cannot be read or is not the one that was downloaded, and :class:`ModelRuntimeError` when the
        model cannot be loaded or run.
        """

    def is_loaded(self) -> bool:
        """Whether the model is in memory. False while it is still being loaded."""

    def unload(self) -> None:
        """Lets go of the model now instead of after ``idle``. The next call loads it again."""
