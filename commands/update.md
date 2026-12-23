---
description: Check whether a newer version of rustport is available and show safe upgrade instructions
---

Check if a newer release of `rustport` is available using the following read-only workflow:

1. Call the `rustport` MCP tool `update` with `{}` (or run `rustport update --json` in the shell) to inspect `current_version`, `releases_api_url`, and `crates_io_api_url`.
2. Fetch the JSON from `releases_api_url` (or fall back to `crates_io_api_url` if GitHub API is rate-limited).
3. Pass the fetched JSON payload back into the `rustport` MCP `update` tool (`{"release_json": "<payload>"}`) or pipe it into `rustport update --release-json - --json`.
4. Report clearly to the user:
   - Installed version (`current_version`) vs. latest release (`latest_version`)
   - Whether an update is available (`status`)
   - The verified `release_url` and the exact `upgrade_commands` (do **not** run `cargo install` or overwrite binaries unless the user explicitly asks you to).
