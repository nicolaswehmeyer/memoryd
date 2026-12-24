from __future__ import annotations

from typing import Any

from .._types import Hit


def score(hit: Hit) -> float | None:
    """From 0 to 1 by the words of the query or by similarity, whichever is higher. ``None`` if neither applies."""
    known = [value for value in (hit.scores.evidence, hit.scores.similarity) if value is not None]
    return max(known, default=None)


def metadata(hit: Hit) -> dict[str, Any]:
    """What a hit says beside its text, without the fields that have no value. Times are ISO 8601 strings."""
    fields = {
        "source": hit.source,
        "kind": hit.kind,
        "title": hit.title,
        "heading": hit.heading,
        "collection": hit.collection,
        "time": hit.time and hit.time.isoformat(),
        "role": hit.role,
        "author": hit.author,
        "truncated": hit.truncated,
        "evidence": hit.scores.evidence,
        "similarity": hit.scores.similarity,
        "confidence": hit.scores.confidence,
    }
    return {name: value for name, value in fields.items() if value is not None}
