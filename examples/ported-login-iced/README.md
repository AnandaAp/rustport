# Vault Login — React TSX + Tailwind v4 to iced 0.13

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`React TSX + Tailwind v4`) ported to **iced** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `React TSX + Tailwind v4` login/auth application (4 files).
- `ported/` — generated `iced` scaffold produced by:

```bash
rustport port --source examples/ported-login-iced/source \
  --output examples/ported-login-iced/ported \
  --framework iced --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-iced/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
