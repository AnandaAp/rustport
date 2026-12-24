# Ported React App Example


![Before and After Preview](preview.png)

A small hand-written React source and the Dioxus scaffold `rustport`
generated from it, committed so the output shape can be inspected
without running anything.

- `source/` -> hand-written React input (`src/App.tsx`, `index.html`,
  `src/style.css`, `public/logo.svg`).
- `ported/` -> generated scaffold, produced by:

```bash
rustport port --source examples/ported-react-app/source \
  --output examples/ported-react-app/ported \
  --framework dioxus --copy-assets --no-config --json
```

`ported/` is a generated scaffold, not a finished app: converted
modules keep visible TODO placeholders for handler bodies and
expressions that need manual porting, and `PORTING_PLAN.md` lists the
next steps. The asset reference `/logo.svg` was rewritten to
`assets/public/logo.svg` in `ported/src/converted/app.rs`, and
`ported/PORTING_STATE.json` records the asset mapping with
`referenced_by`. Absolute source paths in the generated manifest and
plan were normalized to repo-relative paths for this commit.

This directory is excluded from the crates.io package
(`exclude = ["examples/**", ...]` in the root `Cargo.toml`) to keep
the published crate small; it lives in the git repository only.
