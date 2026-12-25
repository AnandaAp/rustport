# Contributing

Read [AGENTS.md](AGENTS.md) first: it is the operating contract for humans and
coding agents alike. [CONTEXT.md](CONTEXT.md) maps the modules and CLI flow.

Ground rules:

- Pure Rust, zero external dependencies (std only), zero `unsafe`.
- Keep `std::process::Command` strictly isolated to `src/update.rs` (zero shell-outs; enforced by `_tools/sync_check.py`).
- Never mutate `--source`; never overwrite without explicit `--force`.
- Every scanned file stays accounted for: converted, copied, or skipped with
  a reason. No silent drops.
- Work on a feature branch and open a pull request; do not push to `main`.

Before opening a pull request, run:

```bash
cargo clippy --all-targets --locked -- -D warnings && cargo test --locked && cargo build --release --locked && python3 _tools/sync_check.py
```

Converter or scanner changes need a regression test that reproduces the case.
