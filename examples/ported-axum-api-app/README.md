# Ported Express API -> Axum 0.8 Example

![Express API to Axum 0.8 Diagram](preview.svg)

An Express HTTP API project ported to an **Axum 0.8** backend scaffold via `rustport`:

```bash
rustport port --source examples/ported-axum-api-app/source \
  --output examples/ported-axum-api-app/ported \
  --framework axum --copy-assets --no-config --json
```

Extracts Express routes (`/health`, `/api/orders/:id`, `/api/orders`, `/api/legacy/*`) into Axum 0.8 `ported/src/routes.rs` (`{id}` / `{*path}` syntax, `any(...)` head ordering, zero unused imports) and `ported/PORTING_PLAN.md`.
