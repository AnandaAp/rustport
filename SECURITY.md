# Security Policy

## Reporting a vulnerability

Please report suspected vulnerabilities privately through GitHub
Security Advisories for this repository
(`Security` tab -> `Report a vulnerability`), not as a public issue.
Include the rustport version, operating system, a minimal reproduction
(command line plus a small source tree if relevant), and the impact
you observed.

There is no bug bounty. Reports are acknowledged on a best-effort
basis; fixes for confirmed issues ship in the next release and are
credited in the changelog unless anonymity is requested.

## Supported versions

Only the latest release is supported. Prereleases (`-alpha`, `-beta`,
`-rc`) receive fixes only through the next prerelease or release.

## Scope

In scope: path traversal or symlink/reparse-point escapes in
scan/port/resume/verify/setup (`--refresh`), config or MCP input handling
that writes outside the requested output directory, overwrites without
`--force`, subprocess isolation bypasses outside `src/update.rs`, panics or
hangs on hostile input, and supply-chain issues in the release workflows.

Out of scope: the generated scaffold's own dependencies (for example
the Dioxus/Leptos versions written into a generated `Cargo.toml`),
and anything requiring an attacker who already controls the account
running rustport.

See [docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md) for the `v0.1.2`-`v0.3.1-rc.2`
audit scope, findings, fixes, and residual risks.
