# Authorship

NøteCraft is designed, directed and maintained by **Yanick Imhof**. This page says plainly who decides what, and how the software is built, so that anyone can tell the project's origin from its record.

## What the author does

- **Product.** Every feature exists because the author needed it. The idea of a notes app whose pages stay plain Markdown files in a folder the person chooses, with no account and no telemetry, is the author's, and so is the list of what the app deliberately does not do.
- **Architecture and security decisions.** The author chose local first storage, the single network gatekeeper with a purpose for every connection, the lockdown switch, the format of pages on disk and its versioning, the encryption model, and the rule that the MCP server has no network code.
- **Requirements and acceptance.** The author writes the requirements, reviews the result, tests it in daily use at home and at work, and decides when a change is accepted, reworked or dropped. Bugs found in real use drive the work.
- **Releases and licence.** The author chooses the licence ([PolyForm Noncommercial 1.0.0](LICENSE)), cuts every release and signs off the documentation.

## What an AI assistant does

The author works with an AI coding assistant (Claude, by Anthropic) to write and refactor code, tests and documentation under the author's direction. The assistant proposes, the author decides. It does not publish releases or push code on its own initiative: the author asks for each step.

This is stated openly because it is true, and because a project is better judged by its decisions, its tests and its record than by how each line was typed.

## The record

- The [git history](../../commits/main) is dated and complete from the first commit (24 November 2026). Each release is a tag with notes in the [changelog](CHANGELOG.md).
- Behaviour is pinned by tests that fail when a decision is broken: the network guard, the format on disk, hostile input, the MCP boundary.
- The [architecture](docs/architecture.md) and [security](SECURITY.md) notes explain the reasons behind the main choices.

## Using and copying the work

The software is licensed for noncommercial use only, under the terms in [LICENSE](LICENSE). Copying the code or its design for a commercial product, or presenting it as someone else's work, is not covered by that licence. The name and icon are not licensed for use as the name of another product.

Questions about the project's origin or about permission to use it can go to the author through the repository.
