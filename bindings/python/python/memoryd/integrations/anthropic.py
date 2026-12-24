"""The memory tool of the Anthropic Python SDK on top of a memoryd store.

Needs ``pip install memoryd[anthropic]``. Pass a tool to ``client.beta.messages.tool_runner(tools=[...])``.
"""

from __future__ import annotations

import asyncio

from anthropic.lib.tools import ToolError
from anthropic.tools import BetaAbstractMemoryTool, BetaAsyncAbstractMemoryTool
from anthropic.types.beta import (
    BetaCacheControlEphemeralParam,
    BetaMemoryTool20250818CreateCommand,
    BetaMemoryTool20250818DeleteCommand,
    BetaMemoryTool20250818InsertCommand,
    BetaMemoryTool20250818RenameCommand,
    BetaMemoryTool20250818StrReplaceCommand,
    BetaMemoryTool20250818ViewCommand,
)
from pydantic import BaseModel

from .._native import Store
from .memory_tool import MemoryFiles, MemoryToolError

__all__ = ["AsyncMemorydMemoryTool", "MemorydMemoryTool"]


class MemorydMemoryTool(BetaAbstractMemoryTool):
    """The memory tool for ``Anthropic``, with its files in ``collection`` of a store that the caller closes.

    See :class:`memoryd.integrations.memory_tool.MemoryFiles`.
    """

    def __init__(
        self,
        store: Store,
        collection: str = "memories",
        *,
        cache_control: BetaCacheControlEphemeralParam | None = None,
    ) -> None:
        super().__init__(cache_control=cache_control)
        self._files = MemoryFiles(store, collection)

    def view(self, command: BetaMemoryTool20250818ViewCommand) -> str:
        return _run(self._files, command)

    def create(self, command: BetaMemoryTool20250818CreateCommand) -> str:
        return _run(self._files, command)

    def str_replace(self, command: BetaMemoryTool20250818StrReplaceCommand) -> str:
        return _run(self._files, command)

    def insert(self, command: BetaMemoryTool20250818InsertCommand) -> str:
        return _run(self._files, command)

    def delete(self, command: BetaMemoryTool20250818DeleteCommand) -> str:
        return _run(self._files, command)

    def rename(self, command: BetaMemoryTool20250818RenameCommand) -> str:
        return _run(self._files, command)

    def clear_all_memory(self) -> str:
        self._files.clear()
        return "All memory cleared"


class AsyncMemorydMemoryTool(BetaAsyncAbstractMemoryTool):
    """The memory tool for ``AsyncAnthropic``. Every command runs in a thread, see :class:`MemorydMemoryTool`."""

    def __init__(
        self,
        store: Store,
        collection: str = "memories",
        *,
        cache_control: BetaCacheControlEphemeralParam | None = None,
    ) -> None:
        super().__init__(cache_control=cache_control)
        self._files = MemoryFiles(store, collection)

    async def view(self, command: BetaMemoryTool20250818ViewCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def create(self, command: BetaMemoryTool20250818CreateCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def str_replace(self, command: BetaMemoryTool20250818StrReplaceCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def insert(self, command: BetaMemoryTool20250818InsertCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def delete(self, command: BetaMemoryTool20250818DeleteCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def rename(self, command: BetaMemoryTool20250818RenameCommand) -> str:
        return await asyncio.to_thread(_run, self._files, command)

    async def clear_all_memory(self) -> str:
        await asyncio.to_thread(self._files.clear)
        return "All memory cleared"


def _run(files: MemoryFiles, command: BaseModel) -> str:
    try:
        return files.execute(command.model_dump())
    except MemoryToolError as error:
        # The tool runner marks this one as an error for the model, and logs any other as a failure of the tool.
        raise ToolError(str(error)) from error
