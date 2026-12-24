"""Interfaces of other memory libraries on top of a memoryd store.

Each module has the names, parameters and return values of the library it is named after, which does not have to be
installed.
"""

from ._errors import UnsupportedError

__all__ = ["UnsupportedError"]
