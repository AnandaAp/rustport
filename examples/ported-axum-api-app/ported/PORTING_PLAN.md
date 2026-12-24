# Porting Plan: source -> Axum

- **Source (read-only):** `examples\ported-axum-api-app\source`
- **Detected stack:** Node.js Backend
- **Target framework:** **Axum** (`axum`) -> Web Backend / API (serve static UI)
- **Targets:** server, api, ssr

## Plus
- Fast, memory-efficient, and production-hardened
- Great fit for incremental migration (strangler pattern)
- Mature Tower middleware ecosystem

## Minus
- Server/API layer only; does not provide a client GUI
- Async Tokio and lifetime concepts have an initial learning curve

## Converted HTML/JSX/SFC Modules
- _(none -> convert/design UI manually for this framework)_

## Backend Routes
Detected backend HTTP endpoints (starter Axum router stub generated at `src/routes.rs`):

| Method | Axum Path | Handler | Source File | Source Framework |
| --- | --- | --- | --- | --- |
| `ANY` | `/api/legacy/{*path}` | `any_api_legacy_path` | `src/server.js` | Express |
| `POST` | `/api/orders` | `post_api_orders` | `src/server.js` | Express |
| `GET` | `/api/orders/{id}` | `get_api_orders_id` | `src/server.js` | Express |
| `GET` | `/health` | `get_health` | `src/server.js` | Express |

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/server.js`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
