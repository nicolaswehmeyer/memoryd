# Documentation

Start with the [README](../README.md) for what memoryd is, a quickstart and its limits.

## Use

- [use-cases.md](use-cases.md): eight things it can be used for, each with an example that runs
- [cli.md](cli.md): the command line, every command with its output, search by meaning, and the JSON shapes
- [mcp.md](mcp.md): the MCP server, its tools, and the configuration of clients
- [python.md](python.md): the Python API; [bindings/python](../bindings/python/README.md) has the build
- [node.md](node.md): the Node.js API; [bindings/node](../bindings/node/README.md) has the build
- [migrating.md](migrating.md): coming from mem0, LangGraph, LangChain, LlamaIndex and others
- [memoryd-models](../crates/memoryd-models/README.md): the local models as a Rust crate, with packages for
  [Python](../bindings/python-models/README.md) and [Node.js](../bindings/node-models/README.md)
- The Rust API is documented in the source: `cargo doc -p memoryd --no-deps --open`

## Understand

- [comparison.md](comparison.md): other memory systems measured in the same harness, and where memoryd loses
- [benchmarks.md](benchmarks.md): what is measured, how to repeat it, the tuning, and the speed
- [design.md](design.md): the data model, storage, search, evidence and confidence, security and privacy
- [decisions.md](decisions.md): the alternatives to each choice, the reasons, and what was tried and left out
- [api-conventions.md](api-conventions.md): the interfaces of other libraries, and what follows from them

## Work on it

- [Contributing](../.github/CONTRIBUTING.md): build, test, and the rules for numbers and code
- [releasing.md](releasing.md): for maintainers
- [Changelog](../CHANGELOG.md)
