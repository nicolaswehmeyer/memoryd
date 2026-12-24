"""Comparisons of JSON values, for the filters of other libraries."""

from __future__ import annotations

import operator
from collections.abc import Callable
from typing import Any


def _ordered(compare: Callable[[Any, Any], bool]) -> Callable[[Any, Any], bool]:
    def apply(value: Any, operand: Any) -> bool:
        numbers = all(isinstance(side, (int, float)) and not isinstance(side, bool) for side in (value, operand))
        texts = isinstance(value, str) and isinstance(operand, str)
        return (numbers or texts) and compare(value, operand)

    return apply


def _contains(value: Any, operand: Any) -> bool:
    if isinstance(value, str):
        return isinstance(operand, str) and operand in value
    return isinstance(value, list) and operand in value


def _contains_ignoring_case(value: Any, operand: Any) -> bool:
    def fold(side: Any) -> Any:
        if isinstance(side, list):
            return [fold(item) for item in side]
        return side.casefold() if isinstance(side, str) else side

    return _contains(fold(value), fold(operand))


COMPARISONS: dict[str, Callable[[Any, Any], bool]] = {
    "eq": operator.eq,
    "ne": operator.ne,
    "gt": _ordered(operator.gt),
    "gte": _ordered(operator.ge),
    "lt": _ordered(operator.lt),
    "lte": _ordered(operator.le),
    "in": lambda value, operand: value in operand,
    "nin": lambda value, operand: value not in operand,
    "contains": _contains,
    "icontains": _contains_ignoring_case,
}
"""By name, called with the stored value and the one of the filter. Values of different types have no order."""
