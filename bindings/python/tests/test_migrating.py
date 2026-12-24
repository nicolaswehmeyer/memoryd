from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

import pytest

GUIDE = Path(__file__).parents[3] / "docs" / "migrating.md"
EXAMPLES = re.findall(r"```python\n((?:(?!```).)*)```\n\n```text\n(.*?)```", GUIDE.read_text(encoding="utf-8"), re.DOTALL)
FRAMEWORKS = {
    "langgraph": "langgraph",
    "langchain": "langchain_core",
    "llama_index": "llama_index",
    "openai_agents": "agents",
}


def test_every_section_has_an_example() -> None:
    assert len(EXAMPLES) == 8


@pytest.mark.parametrize(("code", "expected"), EXAMPLES)
def test_the_examples_print_what_the_guide_says(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, code: str, expected: str
) -> None:
    monkeypatch.delenv("MEMORYD_STORE", raising=False)
    for module, framework in FRAMEWORKS.items():
        if f"memoryd.integrations.{module} " in code:
            pytest.importorskip(framework)
    result = subprocess.run([sys.executable, "-c", code], cwd=tmp_path, capture_output=True, text=True)
    assert result.stderr == ""
    assert result.stdout == expected
