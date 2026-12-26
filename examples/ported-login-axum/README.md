# Auth Backend API — Express + FastAPI + Go net/http to Axum 0.8

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`Express + FastAPI + Go net/http`) ported to **axum** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `Express + FastAPI + Go net/http` login/auth application (4 files).
- `ported/` — generated `axum` scaffold produced by:

```bash
rustport port --source examples/ported-login-axum/source \
  --output examples/ported-login-axum/ported \
  --framework axum --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-axum/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
