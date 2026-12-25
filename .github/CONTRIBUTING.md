# Contributing

Open an issue before a larger change. [docs/design.md](../docs/design.md) says what memoryd is and is not, and
[docs/decisions.md](../docs/decisions.md) why it works the way it does.

## Build and test

The library and the command line tool need Rust 1.89 or later and a C compiler, which builds the bundled SQLite.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p memoryd-models -p memoryd-cli --features memoryd-cli/models --all-targets -- -D warnings
cargo test -p memoryd-models -p memoryd-cli --features memoryd-cli/models
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
scripts/check-tree.sh
```

The bindings are packages of their own. Their READMEs have the commands: [bindings/node](../bindings/node/README.md),
[bindings/python](../bindings/python/README.md), and next to them the optional packages with the local models,
`node-models` and `python-models`. `npm run build` also writes `binding.js` and `index.d.ts`; commit both.
`npm run typecheck` and `uv run --no-sync mypy` check the types.

A change of dependencies is checked with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny), and a change of a
workflow with [actionlint](https://github.com/rhysd/actionlint):

```sh
cargo deny --all-features check
actionlint
```

`THIRD-PARTY-NOTICES` has the licences of everything that is compiled into the program, `crates/memoryd-cli/models` has such a file
for the program with the feature `models`, and each binding has one of its own. When a `Cargo.lock` changes, write them again with `scripts/notices.sh`, which needs
[cargo-about](https://github.com/EmbarkStudios/cargo-about), and commit them. CI fails if one is not current, also for
the pull requests of Dependabot.

CI runs the tests of the library and the command line tool on Linux, macOS and Windows, also with the feature `models`,
and those of the bindings too.
Everything else runs on Linux only: formatting, clippy, rustdoc, the checks of the tree, the versions and the notices,
the minimum Rust version, the benchmark harness and cargo-deny. actionlint does not run in CI.

## Private data

`scripts/check-tree.sh` looks for email addresses, paths of home directories, keys, tokens and leftover files. It cannot
know your names. Put them into a file outside the repository, one extended regular expression per line, and name it:

```sh
CHECK_TREE_PATTERNS=~/private-patterns.txt scripts/check-tree.sh
```

Fixtures are invented. Never use text from a real store, not even a changed one.

## Benchmarks

[docs/benchmarks.md](../docs/benchmarks.md) says what is measured and how to run it. The datasets are downloaded and
never committed.

- Every number about search quality or speed against the baseline in the README, on the project page and in
  `docs/benchmarks.md` comes from a results file in `bench/results/`, which also has the commit, the settings and the
  machine. The tables in `docs/benchmarks.md` are generated; the others are taken from them. None is copied from
  elsewhere.
- A change to search comes with the numbers before and after it, also when they get worse.
- `crates/memoryd/tests/quality.rs` has floors for the fixtures. Do not lower one without saying why.

## Code

- Bad input gives an error and never a panic. A write stores everything or nothing, and says which.
- There is no `unsafe` code in the workspace and no network code in the library.
- A new dependency needs a reason, written above it in the manifest.
- The bindings and the command line tool add nothing to the library. A new feature starts there.
- Public items are documented. Comments say why, not what.
- A fixed bug has a test that failed before.
- A choice with alternatives gets an entry in `docs/decisions.md`.

## Licence

Contributions are licensed under MIT and Apache-2.0, like the project, without further terms.
