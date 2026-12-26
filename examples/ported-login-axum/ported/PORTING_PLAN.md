# Porting Plan: source -> Axum

- **Source (read-only):** `\\?\examples\ported-login-axum\source`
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
| `GET` | `/api/auth/health` | `get_api_auth_health` | `internal/oauth_go.go` | Go |
| `POST` | `/api/auth/login` | `post_api_auth_login` | `src/auth_express.ts` | Express |
| `POST` | `/api/auth/logout` | `post_api_auth_logout` | `src/auth_express.ts` | Express |
| `GET` | `/api/auth/me` | `get_api_auth_me` | `src/auth_express.ts` | Express |
| `POST` | `/api/auth/mfa/enroll` | `post_api_auth_mfa_enroll` | `api/mfa_fastapi.py` | FastAPI |
| `POST` | `/api/auth/mfa/verify` | `post_api_auth_mfa_verify` | `api/mfa_fastapi.py` | FastAPI |
| `GET` | `/api/auth/oauth/{provider}` | `get_api_auth_oauth_provider` | `internal/oauth_go.go` | Go |
| `POST` | `/api/auth/refresh` | `post_api_auth_refresh` | `src/auth_express.ts` | Express |
| `GET` | `/api/auth/sessions/{session_id}` | `get_api_auth_sessions_session_id` | `src/auth_express.ts` | Express |
| `DELETE` | `/api/auth/sessions/{session_id}` | `delete_api_auth_sessions_session_id` | `src/auth_express.ts` | Express |

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `api/mfa_fastapi.py`
- [ ] `internal/oauth_go.go`
- [ ] `src/auth_express.ts`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
