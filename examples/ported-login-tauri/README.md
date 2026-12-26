# Desktop Auth Bridge — Electron IPC + Login UI to Tauri v2

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`Electron IPC + HTML/CSS Login UI`) ported to **tauri** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `Electron IPC + HTML/CSS Login UI` login/auth application (5 files).
- `ported/` — generated `tauri` scaffold produced by:

```bash
rustport port --source examples/ported-login-tauri/source \
  --output examples/ported-login-tauri/ported \
  --framework tauri --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-tauri/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
