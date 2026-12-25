"""The exceptions, one per kind of failure."""


class MemorydModelsError(Exception):
    """Every failure of the models."""


class ModelNotFoundError(MemorydModelsError, LookupError):
    """The files of the model are not on this machine, or not completely. :func:`download` fetches them."""

    model: str
    """The name of the model."""
    folder: str
    """Where its files belong."""


class NoFolderError(MemorydModelsError):
    """There is no folder for models: none was named, and the user has no cache folder."""


class WrongKindError(MemorydModelsError, ValueError):
    """The model was asked for something it does not do, such as a reranker for a vector."""

    model: str
    """The name of the model."""
    wanted: str
    """What it was asked for."""


class ModelFileError(MemorydModelsError):
    """A file could not be read, written or downloaded, or its checksum is wrong."""

    place: str
    """The path or the address."""
    reason: str
    """What is wrong."""


class ModelRuntimeError(MemorydModelsError):
    """The model could not be read or run."""
