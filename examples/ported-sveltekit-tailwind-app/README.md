# Ported SvelteKit + Tailwind v4 App Example


![Before and After Preview](preview.png)

A hand-written SvelteKit (Svelte 5 runes + Tailwind CSS v4 + multi-page
file-based routing) operations dashboard and the **Leptos** scaffold
`rustport` generated from it, committed so the full `v0.2.1` output
shape can be inspected without running anything.

- `source/` -> hand-written SvelteKit input (`src/routes/+page.svelte`,
  `src/routes/(dashboard)/orders/[id=integer]/+page.svelte`,
  `src/routes/settings/+page.svelte`, `src/app.css` with
  `@import "tailwindcss";`, `src/routes/card.module.css`, and
  `public/badge.svg`).
- `ported/` -> generated scaffold, produced by:

```bash
rustport port --source examples/ported-sveltekit-tailwind-app/source \
  --output examples/ported-sveltekit-tailwind-app/ported \
  --framework leptos --copy-assets --no-config --json
```

Highlights of what `rustport` generated:
- **SFC semantic lowering**: Svelte 5 `$state`, `{#if}`/`{:else}`,
  `{#each}`, `on:click`, and `class:active` lowered into Leptos `view!`
  signals and control-flow components in `ported/src/converted/`, with
  explicit `// TODO` markers for `$derived` memos, complex initializers,
  and `.get()` signal reads that require manual completion.
- **CSS & Tailwind v4 wiring**: `src/app.css` is wired into
  `ported/index.html` (`<link data-trunk rel="css" href="assets/src/app.css" />`)
  and flagged `[Tailwind entry]` in `PORTING_PLAN.md`, while
  `card.module.css` is copied without being wired globally.
- **File-based routing**: `src/routes/**/+page.svelte` routes (`/`,
  `/orders/:id`, `/settings`) are mapped into `ported/src/routes.rs`
  (`leptos_router` `AppRouter` stubs), wired via `pub mod routes;` in
  `ported/src/main.rs`, and summarized under `## Routes` in
  `ported/PORTING_PLAN.md`.
- **Asset rewriting**: `/badge.svg` is rewritten to
  `assets/public/badge.svg` and recorded with `referenced_by` in
  `ported/PORTING_STATE.json`.

Absolute source paths in the generated manifest, state, and plan were
normalized to repo-relative paths for this commit. This directory is
excluded from the crates.io package (`exclude = ["examples/**", ...]`).
