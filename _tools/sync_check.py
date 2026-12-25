#!/usr/bin/env python3
"""Zero-dependency drift check for rustport's ICM docs and multi-agent plugin manifests.

Verifies:
1. All plugin JSON manifests parse cleanly and any `version` field matches Cargo.toml.
2. Every `src/*.rs` module is documented in CONTEXT.md.
3. Every framework `id` declared in src/frameworks.rs appears in README.md and AGENTS.md.
4. No stale references to removed AGENT.md remain.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

MANIFESTS = [
    "plugin.json",
    "gemini-extension.json",
    "opencode.json",
    ".claude-plugin/plugin.json",
    ".claude-plugin/marketplace.json",
    ".muse-plugin/plugin.json",
    ".codex-plugin/plugin.json",
    ".agents/plugins/marketplace.json",
    ".agents/environment.json",
    ".grok-plugin/marketplace.json",
    ".kimi-plugin/plugin.json",
]


def read_cargo_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    if not m:
        raise SystemExit("ERROR: could not find version in Cargo.toml")
    return m.group(1)


def read_framework_ids() -> list[str]:
    text = (ROOT / "src" / "frameworks.rs").read_text(encoding="utf-8")
    block = text.split("pub const FRAMEWORKS:", 1)[1]
    return re.findall(r'^\s*id:\s*"([^"]+)",', block, re.MULTILINE)


def main() -> int:
    errors: list[str] = []
    cargo_ver = read_cargo_version()

    # 1. Manifest JSON validity + version parity
    for rel in MANIFESTS:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"missing manifest: {rel}")
            continue
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            errors.append(f"invalid JSON in {rel}: {exc}")
            continue
        if isinstance(data, dict) and "version" in data and data["version"] != cargo_ver:
            errors.append(
                f"version drift in {rel}: {data['version']} != Cargo.toml {cargo_ver}"
            )

    # 2. Every src/**/*.rs module is mapped in CONTEXT.md
    context_md = (ROOT / "CONTEXT.md").read_text(encoding="utf-8")
    rs_files = sorted((ROOT / "src").rglob("*.rs"))
    for rs in rs_files:
        rel = rs.relative_to(ROOT).as_posix()
        if rel not in context_md:
            errors.append(f"unmapped module in CONTEXT.md: {rel}")

    # 3. Every framework id appears in README.md and AGENTS.md
    readme_md = (ROOT / "README.md").read_text(encoding="utf-8")
    agents_md = (ROOT / "AGENTS.md").read_text(encoding="utf-8")
    for fw_id in read_framework_ids():
        if fw_id not in readme_md:
            errors.append(f"framework '{fw_id}' missing from README.md")
        if fw_id not in agents_md:
            errors.append(f"framework '{fw_id}' missing from AGENTS.md")

    # 4. No stale AGENT.md references in top-level docs/workflows
    for rel in ("README.md", "AGENTS.md", "CONTEXT.md", "skills/rustport/SKILL.md", ".github/workflows/release.yml"):
        p = ROOT / rel
        if p.is_file() and re.search(r'(?<![A-Z])AGENT\.md', p.read_text(encoding="utf-8")):
            errors.append(f"stale AGENT.md reference in {rel} (use AGENTS.md)")

    # 5. Enforce std::process::Command isolation strictly to src/update.rs (allowlist + zero shells)
    def strip_rust_comments(code: str) -> str:
        code = re.sub(r'/\*.*?\*/', ' ', code, flags=re.DOTALL)
        code = re.sub(r'//[^\n]*', ' ', code)
        return code

    shell_call_re = re.compile(
        r'Command\s*::\s*new(?:\s*::\s*<[^>]+>)?\s*\(\s*r?#*"[^"]*(?:^|[\\/])(?:sh|bash|zsh|dash|fish|csh|tcsh|ksh|ash|cmd|cmd\.exe|powershell|powershell\.exe|pwsh|pwsh\.exe|wscript|cscript|mshta)"#*',
        re.IGNORECASE,
    )
    command_call_re = re.compile(r'Command\s*::\s*new(?:\s*::\s*<[^>]+>)?\s*\(([^)]*)\)', re.DOTALL)
    allowed_update_commands = {'"curl"', '"cargo"', 'new_exe'}
    disallowed_process_re = re.compile(
        r'\bstd\s*::\s*process\s*::\s*(?:Command|Child|Stdio|Output)\b|\buse\s+std\s*::\s*process\s*(?:as\b|;|\{|::\s*\*)|\bCommand\s*::\s*new\b|\bprocess\s*::\s*Command\b'
    )
    for rs in rs_files:
        rel = rs.relative_to(ROOT).as_posix()
        cleaned = strip_rust_comments(rs.read_text(encoding="utf-8"))
        if rel != "src/update.rs":
            if disallowed_process_re.search(cleaned):
                errors.append(
                    f"subprocess violation in {rel}: std::process::Command is strictly isolated to src/update.rs"
                )
        else:
            if shell_call_re.search(cleaned):
                errors.append(
                    "shell invocation violation in src/update.rs: never invoke shells via Command::new"
                )
            for m in command_call_re.finditer(cleaned):
                arg = m.group(1).strip()
                if arg not in allowed_update_commands:
                    errors.append(
                        f"unapproved Command::new({arg}) in src/update.rs (allowed: {sorted(allowed_update_commands)})"
                    )

    if errors:
        print("SYNC CHECK FAILED:")
        for e in errors:
            print(f"  - {e}")
        return 1

    print(
        f"sync_check OK: version={cargo_ver}, {len(MANIFESTS)} manifests, "
        f"{len(rs_files)} modules, "
        f"{len(read_framework_ids())} frameworks"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
