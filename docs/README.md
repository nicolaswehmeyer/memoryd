# Documentation

Start with the [README](../README.md) for what memoryd is, a quickstart and its limits.

## Use

- [cli.md](cli.md): the command line, every command with its output, and the JSON shapes
- [mcp.md](mcp.md): the MCP server, its tools, and the configuration of clients
- [node.md](node.md): the Node.js API; [bindings/node](../bindings/node/README.md) has the build
- [python.md](python.md): the Python API; [bindings/python](../bindings/python/README.md) has the build
- The Rust API is documented in the source: `cargo doc -p memoryd --no-deps --open`

## Understand

- [design.md](design.md): the data model, storage, search, the evidence gate, security and privacy
- [decisions.md](decisions.md): the alternatives to each choice and the reasons
- [benchmarks.md](benchmarks.md): what is measured, how to repeat it, every result, and where memoryd is weak

## Work on it

- [Contributing](../.github/CONTRIBUTING.md): build, test, and the rules for numbers and code
- [releasing.md](releasing.md): for maintainers
- [Changelog](../CHANGELOG.md)
