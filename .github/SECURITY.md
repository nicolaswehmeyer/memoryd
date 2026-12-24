# Security

## Report a vulnerability

Use [Report a vulnerability](https://github.com/nicolaswehmeyer/memoryd/security/advisories/new) in the Security tab of
the repository. The report is private until a fix is published. Please do not open an issue or a pull request for it.

Say which version you used, what an attacker needs and can do with it, and how to repeat it. Use invented data and not a
real store.

## Versions

Fixes are made for the latest release.

## What counts

The section "Security and privacy" of [docs/design.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/design.md#security-and-privacy) says what memoryd promises.
A way to break one of these promises is a vulnerability, for example:

- a store file or an input that runs code, or reads or writes other files,
- text that can still be found in the file after `delete_source` reported it as purged,
- a secret in a format listed for `Redaction::Default` that is stored anyway,
- an MCP client that can write although the server runs with `--read-only`.

Stored text that tries to give instructions to a model is expected. memoryd returns it marked as data; what an agent does
with it is up to the agent.
