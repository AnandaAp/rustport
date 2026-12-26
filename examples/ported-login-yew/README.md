# Login Portal — Vue 3 SFC + Astro + Tailwind v3 to Yew 0.21

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`Vue 3 SFC + Astro + Tailwind v3`) ported to **yew** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `Vue 3 SFC + Astro + Tailwind v3` login/auth application (6 files).
- `ported/` — generated `yew` scaffold produced by:

```bash
rustport port --source examples/ported-login-yew/source \
  --output examples/ported-login-yew/ported \
  --framework yew --copy-assets --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-yew/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
