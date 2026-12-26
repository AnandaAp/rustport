# Login Portal — React 19 + Next.js + Tailwind v4 to Dioxus 0.6

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`React 19 + Next.js App Router + Tailwind v4`) ported to **dioxus** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `React 19 + Next.js App Router + Tailwind v4` login/auth application (6 files).
- `ported/` — generated `dioxus` scaffold produced by:

```bash
rustport port --source examples/ported-login-dioxus/source \
  --output examples/ported-login-dioxus/ported \
  --framework dioxus --copy-assets --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-dioxus/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
