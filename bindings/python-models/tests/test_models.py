"""Everything that needs no model. ``test_real.py`` runs one."""

from __future__ import annotations

import ast
import pickle
import socket
import typing
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

import memoryd_models
from memoryd_models import (
    LocalEmbedder,
    LocalReranker,
    MemorydModelsError,
    ModelFileError,
    ModelName,
    ModelNotFoundError,
    ModelRuntimeError,
    Recipe,
    WrongKindError,
    download,
    has,
    models,
)


def test_the_known_models_have_an_origin_and_a_recipe() -> None:
    known = {model.name: model for model in models()}
    assert tuple(known) == typing.get_args(ModelName)
    assert known["english"].origin == "BAAI/bge-small-en-v1.5, converted by Xenova, MIT"
    recipe = known["english"].recipe
    assert recipe and recipe.pooling == "first" and recipe.before_question and recipe.min_similarity
    assert known["reranker"].recipe is None
    assert all(model.bytes > 1_000_000 for model in known.values())
    ids = {model.recipe.id for model in known.values() if model.recipe}
    assert len(ids) == len(known) - 1


@pytest.mark.parametrize("make", [LocalEmbedder, LocalReranker])
def test_a_model_that_is_not_there_is_an_error_and_not_a_download(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, make: Callable[[ModelName, Path], object]
) -> None:
    def refuse(*_: object) -> None:
        raise AssertionError("nothing downloads by itself")

    monkeypatch.setattr(socket, "socket", refuse)
    name: ModelName = "reranker" if make is LocalReranker else "static"
    with pytest.raises(ModelNotFoundError) as raised:
        make(name, tmp_path)
    error = raised.value
    assert (error.model, error.folder) == (name, str(tmp_path / name))
    assert isinstance(error, LookupError) and isinstance(error, MemorydModelsError)
    assert pickle.loads(pickle.dumps(error)).folder == error.folder
    assert not has(name, tmp_path) and not has(name, str(tmp_path))
    with pytest.raises(ModelNotFoundError) as raised:
        LocalEmbedder(folder=tmp_path)
    assert raised.value.model == "compact"
    assert list(tmp_path.iterdir()) == []


def test_a_model_of_the_wrong_kind_is_refused(tmp_path: Path) -> None:
    with pytest.raises(WrongKindError) as raised:
        LocalEmbedder("reranker", tmp_path)
    assert (raised.value.model, raised.value.wanted) == ("reranker", "vectors")
    with pytest.raises(WrongKindError) as raised:
        LocalReranker("static", tmp_path)
    assert (raised.value.model, raised.value.wanted) == ("static", "scores")


def test_a_folder_without_a_model_is_an_error_of_the_first_call(tmp_path: Path) -> None:
    embedder = LocalEmbedder.from_files(tmp_path, Recipe("own@1", "mean", min_similarity=0.5), threads=1, idle=None)
    assert (embedder.model, embedder.min_similarity) == ("own@1", 0.5)
    assert LocalEmbedder.from_files(tmp_path, Recipe("own@2", "first")).min_similarity is None
    calls: list[Callable[[], object]] = [
        lambda: embedder.embed_query("heron"),
        lambda: embedder.embed_passages(["heron"]),
    ]
    for call in calls:
        with pytest.raises(ModelFileError):
            call()
    for name in ("model.onnx", "tokenizer.json"):
        (tmp_path / name).write_text("no model")
    for call in calls:
        with pytest.raises(ModelRuntimeError):
            call()
    assert not embedder.is_loaded()
    embedder.unload()


def test_arguments_are_checked(tmp_path: Path) -> None:
    unknown: Any = "gigantic"
    for call in (has, download, LocalEmbedder, LocalReranker):
        with pytest.raises(ValueError, match='there is no model "gigantic", only english, '):
            call(unknown, tmp_path)
    recipe = Recipe("own", "mean")
    for idle in (-1, float("nan")):
        with pytest.raises(ValueError, match="idle"):
            LocalEmbedder.from_files(tmp_path, recipe, idle=idle)
    wrong: Any = "median"
    with pytest.raises(ValueError, match="median"):
        LocalEmbedder.from_files(tmp_path, Recipe("own", wrong))
    with pytest.raises(TypeError, match="expected Recipe, got str"):
        LocalEmbedder.from_files(tmp_path, wrong)
    with pytest.raises(TypeError):
        LocalEmbedder.from_files(tmp_path, recipe).embed_passages(wrong)


def test_the_stub_describes_the_extension() -> None:
    stub = Path(memoryd_models.__file__).with_name("_native.pyi")
    described = [
        node
        for node in ast.parse(stub.read_text(encoding="utf-8")).body
        if isinstance(node, (ast.ClassDef, ast.FunctionDef))
    ]
    native = memoryd_models._native
    assert {node.name for node in described} == {name for name in vars(native) if not name.startswith("_")}
    for node in described:
        extension = getattr(native, node.name)
        assert ast.get_docstring(node) == extension.__doc__, node.name
        if isinstance(node, ast.ClassDef):
            methods = {method.name: method for method in node.body if isinstance(method, ast.FunctionDef)}
            public = {name for name in vars(extension) if not name.startswith("_")}
            assert public == {name for name in methods if not name.startswith("_")}
            for name in public:
                assert ast.get_docstring(methods[name]) == getattr(extension, name).__doc__, name
