from __future__ import annotations

from typing import Any

from .._types import Hit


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
    }
    return {name: value for name, value in fields.items() if value is not None}
