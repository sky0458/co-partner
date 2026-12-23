# Co-Partner

AI Native SDLC control plane: durable executable requirements, task dispatch and evidence-based development / validation / independent review loops, independent of a particular AI harness.

> Early development. This is not yet an operational MCP server. No live Codex invocation, business data persistence, task leasing, or automated delivery is available.

## Version 0.1.1 — 2026-12-23
- 加入 SQLx 原生 SQLite 版本迁移、WAL/FULL/外键/完整性启动检查和隔离文件重启测试；尚未接通业务 MCP。
- 完整中文数据字典与 DDL 注释，生成及覆盖校验纳入 CI。

## Version 0.1.0 — 2026-12-23
- Establish the complete v1 MCP contract, lifecycle, and SQLite schema design (design only, not an application migration).
- Use SQLite + SQLx first, with PostgreSQL deferred behind the same repository contracts. Validate the draft DDL against native SQLite.
- Establish root engineering constraints and strict four-layer dependency design.
- Implement the initial requirement creation and idempotent activation domain slice with test-only storage.
- Establish the architecture and CI gates before infrastructure integration. No production storage or MCP transport yet.

## Architecture

```text
controller / schedule / listener -> service -> domain -> repository / manager
```

Rust workspace, shared data-only contracts, independent layer crates. All application calls must follow the adjacent-layer direction; no sibling business calls or skipped layers. See [AGENTS.md](AGENTS.md) and the [implementation instruction](docs/feat/sdlc-loop-foundation/20261223/implementation-instructions.md).

## Detailed design

- [Complete MCP API v1](docs/feat/sdlc-loop-foundation/20261223/mcp-api-design.md)
- [SQLite data model v1](docs/feat/sdlc-loop-foundation/20261223/data-model-design.md)
- [Workflow and TDD acceptance](docs/feat/sdlc-loop-foundation/20261223/workflow-design.md)
- [中文数据字典](docs/feat/sdlc-loop-foundation/20261223/data-dictionary.zh-CN.md)
- [Design-only SQLite DDL](docs/feat/sdlc-loop-foundation/20261223/schema-design.sql)

To check the schema design against native SQLite without modifying a real database: `python3 docs/feat/sdlc-loop-foundation/20261223/verify-schema-design.py`.

## Developer commands

From the repository root, with Rust stable and Python 3.11+:

```sh
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/architecture_gate.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/data_dictionary.py --check
```

A server start command will be added only once the actual MCP server and persistent database adapter exist.
