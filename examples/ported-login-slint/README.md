# Kiosk Login — Qt QML + HTML to Slint 1.9

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`Qt QML + HTML Kiosk UI`) ported to **slint** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `Qt QML + HTML Kiosk UI` login/auth application (3 files).
- `ported/` — generated `slint` scaffold produced by:

```bash
rustport port --source examples/ported-login-slint/source \
  --output examples/ported-login-slint/ported \
  --framework slint --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-slint/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
