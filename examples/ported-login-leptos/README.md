# Login Portal — SvelteKit + Svelte 5 Runes + Tailwind v4 to Leptos 0.7

![Before and After Preview](preview.png)

A realistic low-to-medium complexity **Login Screen / Auth Portal** example (`SvelteKit + Svelte 5 Runes + Tailwind v4`) ported to **leptos** by `rustport`, committed with both `source/` and `ported/` so you can inspect the exact generated Rust scaffold without running anything.

- `source/` — hand-written `SvelteKit + Svelte 5 Runes + Tailwind v4` login/auth application (5 files).
- `ported/` — generated `leptos` scaffold produced by:

```bash
rustport port --source examples/ported-login-leptos/source \
  --output examples/ported-login-leptos/ported \
  --framework leptos --copy-assets --no-config --json
```

- Verification: `rustport verify --output examples/ported-login-leptos/ported --json` → **`passed: true`** (`0` missing/orphaned/drift/symlink violations).
- Absolute local paths in `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` were normalized to repo-relative paths for this commit.

> Excluded from the crates.io package (`exclude = ["examples/**", ...]` in `Cargo.toml`) to keep the published crate compact.
