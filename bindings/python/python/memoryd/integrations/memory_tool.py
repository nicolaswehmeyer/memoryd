"""The file commands of Anthropic's memory tool on top of a memoryd store.

:class:`MemoryFiles` needs no SDK. :mod:`memoryd.integrations.anthropic` has the classes for the tool runner of the
Python SDK.
"""

from __future__ import annotations

import re
import threading
from collections.abc import Mapping, Sequence
from dataclasses import replace
from typing import Any, Final
from urllib.parse import unquote

from .._errors import MemorydError, NotFoundError
from .._native import Store
from .._partitions import UNLIMITED, escape
from .._types import Document, Filter

__all__ = ["MemoryFiles", "MemoryToolError"]

ROOT: Final = "/memories"
_MAX_LINES: Final = 999_999
_COMMANDS: Final[dict[str, dict[str, type]]] = {
    "view": {"path": str, "view_range": list},
    "create": {"path": str, "file_text": str},
    "str_replace": {"path": str, "old_str": str, "new_str": str},
    "insert": {"path": str, "insert_line": int, "insert_text": str},
    "delete": {"path": str},
    "rename": {"old_path": str, "new_path": str},
}
_OPTIONAL: Final = ("view_range", "new_str")


class MemoryToolError(MemorydError):
    """A command could not be carried out. The message is for the model: return it with ``is_error`` set."""


class MemoryFiles:
    """The directory ``/memories`` as documents of a store, which the caller closes.

    Every file is a document in ``collection``, with its path as the title, so a search of the store finds it. Use one
    collection for each user: a model sees only the files of its own. There are no empty directories; a directory exists
    as long as there is a file in it.

    The commands and the texts they return are those Anthropic documents for ``memory_20250818``. Can be shared between
    threads.
    """

    def __init__(self, store: Store, collection: str = "memories") -> None:
        self._store = store
        self._collection = collection
        # The commands read a file and write it back.
        self._lock = threading.Lock()

    def execute(self, command: Mapping[str, Any]) -> str:
        """Carries out the ``input`` of a ``tool_use`` block and returns the content of the ``tool_result``.

        Raises :class:`MemoryToolError` for everything the model has to correct.
        """
        name = command.get("command")
        if name not in _COMMANDS:
            raise MemoryToolError(f"Error: Unknown command: {name}")
        arguments = {}
        for field, expected in _COMMANDS[name].items():
            value = command.get(field)
            if value is None and field in _OPTIONAL:
                continue
            if not isinstance(value, expected):
                raise MemoryToolError(f"Error: The command {name} needs `{field}` of the type {expected.__name__}")
            arguments[field] = value
        result: str = getattr(self, name)(**arguments)
        return result

    def view(self, path: str, view_range: Sequence[int] | None = None) -> str:
        """Shows a file with line numbers, or what is in a directory, two levels deep."""
        path = _checked(path)
        document = self._file(path)
        if document is not None:
            return _numbered_file(path, document.text, view_range)
        files = self._below(path)
        if not files and path != ROOT:
            raise MemoryToolError(f"The path {path} does not exist. Please provide a valid path.")
        sizes = {path: 0}
        for file in files:
            size = len(file.text.encode())
            sizes[path] += size
            parts = self._path(file)[len(path) + 1 :].split("/")
            if any(part.startswith(".") or part == "node_modules" for part in parts):
                continue
            for depth in range(1, min(len(parts), 2) + 1):
                entry = "/".join([path, *parts[:depth]]) + ("/" if depth < len(parts) else "")
                sizes[entry] = sizes.get(entry, 0) + size
        listing = "\n".join(f"{_readable(size)}\t{entry}" for entry, size in sorted(sizes.items()))
        return (
            f"Here're the files and directories up to 2 levels deep in {path}, "
            f"excluding hidden items and node_modules:\n{listing}"
        )

    def create(self, path: str, file_text: str) -> str:
        """Creates a file. Refuses to overwrite one."""
        path = _checked(path)
        with self._lock:
            if path == ROOT or self._file(path) is not None or self._below(path):
                raise MemoryToolError(f"Error: File {path} already exists")
            self._check_parents(path)
            self._store.put_document(self._document(path, file_text))
        return f"File created successfully at: {path}"

    def str_replace(self, path: str, old_str: str, new_str: str = "") -> str:
        """Replaces a text that occurs exactly once."""
        path = _checked(path)
        with self._lock:
            document = self._file(path)
            if document is None:
                raise MemoryToolError(f"Error: The path {path} does not exist. Please provide a valid path.")
            text = document.text
            starts = [match.start() for match in re.finditer(f"(?={re.escape(old_str)})", text)] if old_str else []
            if not starts:
                raise MemoryToolError(
                    f"No replacement was performed, old_str `{old_str}` did not appear verbatim in {path}."
                )
            lines = [text.count("\n", 0, start) for start in starts]
            if len(starts) > 1:
                numbers = ", ".join(str(line + 1) for line in lines)
                raise MemoryToolError(
                    f"No replacement was performed. Multiple occurrences of old_str `{old_str}` in lines: {numbers}. "
                    "Please ensure it is unique"
                )
            text = text.replace(old_str, new_str)
            self._store.put_document(self._document(path, text))
        first = max(0, lines[0] - 2)
        last = lines[0] + new_str.count("\n") + 3
        snippet = _numbered(text.split("\n")[first:last], first + 1)
        return (
            f"The memory file has been edited. Here is the snippet showing the change (with line numbers):\n{snippet}"
        )

    def insert(self, path: str, insert_line: int, insert_text: str) -> str:
        """Inserts text after a line, or at the beginning with ``insert_line`` 0."""
        path = _checked(path)
        with self._lock:
            document = self._file(path)
            if document is None:
                raise MemoryToolError(f"Error: The path {path} does not exist")
            lines = document.text.removesuffix("\n").split("\n") if document.text else []
            if not 0 <= insert_line <= len(lines):
                raise MemoryToolError(
                    f"Error: Invalid `insert_line` parameter: {insert_line}. "
                    f"It should be within the range of lines of the file: [0, {len(lines)}]"
                )
            lines.insert(insert_line, insert_text.removesuffix("\n"))
            self._store.put_document(self._document(path, "\n".join(lines) + "\n"))
        return f"The file {path} has been edited."

    def delete(self, path: str) -> str:
        """Deletes a file, or a directory with everything in it. The text is removed from the store."""
        path = _checked(path)
        if path == ROOT:
            raise MemoryToolError(f"Error: The directory {ROOT} itself cannot be deleted")
        with self._lock:
            for file in self._at_or_below(path):
                self._store.delete_source(file.id)
        return f"Successfully deleted {path}"

    def rename(self, old_path: str, new_path: str) -> str:
        """Moves a file or a directory. Refuses to overwrite anything."""
        old_path, new_path = _checked(old_path), _checked(new_path)
        if old_path == ROOT:
            raise MemoryToolError(f"Error: The directory {ROOT} itself cannot be renamed")
        with self._lock:
            files = self._at_or_below(old_path)
            if new_path == ROOT or self._file(new_path) is not None or self._below(new_path):
                raise MemoryToolError(f"Error: The destination {new_path} already exists")
            if new_path.startswith(f"{old_path}/"):
                raise MemoryToolError(f"Error: The destination {new_path} is inside {old_path}")
            self._check_parents(new_path)
            moved = [
                replace(self._document(new_path + self._path(file)[len(old_path) :], file.text), time=file.time)
                for file in files
            ]
            self._store.put_documents(moved)
            for file in files:
                self._store.delete_source(file.id)
        return f"Successfully renamed {old_path} to {new_path}"

    def clear(self) -> None:
        """Deletes all files."""
        with self._lock:
            for file in self._below(ROOT):
                self._store.delete_source(file.id)

    def _document(self, path: str, text: str) -> Document:
        return Document(self._id(path), text, title=path.removeprefix(f"{ROOT}/"), collection=self._collection)

    def _id(self, path: str) -> str:
        # An escaped collection has no colon, so the first one ends it.
        return f"{escape(self._collection)}:{path}"

    def _path(self, file: Document) -> str:
        return file.id[len(self._id("")) :]

    def _file(self, path: str) -> Document | None:
        try:
            return self._store.document(self._id(path))
        except NotFoundError:
            return None

    def _below(self, path: str) -> list[Document]:
        sources = self._store.sources(Filter(collections=[self._collection]), UNLIMITED)
        prefix = self._id(f"{path}/")
        return [self._store.document(source.id) for source in sources if source.id.startswith(prefix)]

    def _at_or_below(self, path: str) -> list[Document]:
        file = self._file(path)
        files = self._below(path) if file is None else [file]
        if not files:
            raise MemoryToolError(f"Error: The path {path} does not exist")
        return files

    def _check_parents(self, path: str) -> None:
        parent = path.rpartition("/")[0]
        while parent != ROOT:
            if self._file(parent) is not None:
                raise MemoryToolError(f"Error: {parent} is a file, not a directory")
            parent = parent.rpartition("/")[0]


def _checked(path: str) -> str:
    """The path without a slash at its end. Nothing outside ``/memories`` has a document, but the model has to know."""
    path = path if path == "/" else path.removesuffix("/")
    parts = re.split(r"[/\\]", unquote(path))
    if parts[:2] != ["", ROOT[1:]] or any(part in ("", ".", "..") for part in parts[2:]) or "\\" in path:
        raise MemoryToolError(f"Error: The path {path} is not a path inside {ROOT}")
    if not path.isprintable():
        raise MemoryToolError(f"Error: The path {path!r} has characters that cannot be shown")
    return path


def _numbered_file(path: str, text: str, view_range: Sequence[int] | None) -> str:
    lines = text.split("\n")
    if len(lines) > _MAX_LINES:
        raise MemoryToolError(f"File {path} exceeds maximum line limit of 999,999 lines.")
    first, last = 1, len(lines)
    if view_range is not None:
        if len(view_range) != 2 or view_range[0] < 1 or (view_range[1] != -1 and view_range[1] < view_range[0]):
            raise MemoryToolError(f"Error: Invalid `view_range` parameter: {list(view_range)}")
        first, last = view_range[0], len(lines) if view_range[1] == -1 else view_range[1]
    return f"Here's the content of {path} with line numbers:\n{_numbered(lines[first - 1 : last], first)}"


def _numbered(lines: Sequence[str], first: int) -> str:
    return "\n".join(f"{number:6}\t{line}" for number, line in enumerate(lines, first))


def _readable(size: int) -> str:
    exponent = min(max(size.bit_length() - 1, 0) // 10, 3)
    return f"{size / 1024**exponent:.1f}{'KMG'[exponent - 1]}" if exponent else f"{size}B"
