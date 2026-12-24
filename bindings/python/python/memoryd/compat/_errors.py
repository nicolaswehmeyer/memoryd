from .._errors import MemorydError


class UnsupportedError(MemorydError, ValueError):
    """The library this interface comes from can do this, and memoryd cannot.

    Raised before anything is written, instead of ignoring the argument.
    """
