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
    "server.json",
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
        if rel == "server.json" and isinstance(data, dict):
            pkgs = data.get("packages")
            if not isinstance(pkgs, list) or not pkgs:
                errors.append(f"missing or empty packages list in {rel}")
            else:
                for idx, pkg in enumerate(pkgs):
                    if not isinstance(pkg, dict) or pkg.get("version") != cargo_ver:
                        got = pkg.get("version") if isinstance(pkg, dict) else type(pkg).__name__
                        errors.append(
                            f"version drift in {rel} packages[{idx}].version: {got} != Cargo.toml {cargo_ver}"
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
        out = []
        i = 0
        n = len(code)
        block_depth = 0
        while i < n:
            ch = code[i]
            nxt = code[i + 1] if i + 1 < n else ''
            if block_depth > 0:
                if ch == '/' and nxt == '*':
                    block_depth += 1
                    i += 2
                elif ch == '*' and nxt == '/':
                    block_depth -= 1
                    out.append(' ')
                    i += 2
                else:
                    if ch == '\n':
                        out.append('\n')
                    i += 1
                continue
            # Line comment
            if ch == '/' and nxt == '/':
                while i < n and code[i] != '\n':
                    i += 1
                out.append(' ')
                continue
            # Nested block comment
            if ch == '/' and nxt == '*':
                block_depth = 1
                i += 2
                continue
            # Raw string literal: r"...", r#"..."#, br"...", br#"..."#
            if ch == 'r' or (ch == 'b' and nxt == 'r'):
                j = i + (2 if ch == 'b' else 1)
                hashes = 0
                while j < n and code[j] == '#':
                    hashes += 1
                    j += 1
                if j < n and code[j] == '"':
                    end_delim = '"' + ('#' * hashes)
                    end_idx = code.find(end_delim, j + 1)
                    if end_idx == -1:
                        out.append(code[i:])
                        break
                    out.append(code[i:end_idx + len(end_delim)])
                    i = end_idx + len(end_delim)
                    continue
            # Normal string literal
            if ch == '"':
                j = i + 1
                while j < n:
                    if code[j] == '\\' and j + 1 < n:
                        j += 2
                        continue
                    if code[j] == '"':
                        j += 1
                        break
                    j += 1
                out.append(code[i:j])
                i = j
                continue
            # Char literal (avoid confusing lifetimes like 'a with char literals)
            if ch == "'" and i + 2 < n:
                if code[i + 1] == '\\':
                    j = i + 2
                    while j < n and code[j] != "'":
                        j += 1
                    if j < n:
                        out.append(code[i:j + 1])
                        i = j + 1
                        continue
                elif code[i + 2] == "'":
                    out.append(code[i:i + 3])
                    i += 3
                    continue
            out.append(ch)
            i += 1
        return ''.join(out)

    shell_call_re = re.compile(
        r'Command\s*::\s*new(?:\s*::\s*<[^>]+>)?\s*\(\s*r?#*"[^"]*(?:^|[\\/])(?:sh|bash|zsh|dash|fish|csh|tcsh|ksh|ash|cmd|cmd\.exe|powershell|powershell\.exe|pwsh|pwsh\.exe|wscript|cscript|mshta)"#*',
        re.IGNORECASE,
    )
    command_call_re = re.compile(r'Command\s*::\s*new(?:\s*::\s*<[^>]+>)?\s*\(([^)]*)\)', re.DOTALL)
    allowed_update_commands = {'"curl"', '"cargo"', 'cargo_exe', 'new_exe'}
    disallowed_process_re = re.compile(
        r'\bstd\s*::\s*process\s*::\s*(?:Command|Child|Stdio|Output)\b'
        r'|\buse\s+std\s*::\s*process\s*(?:as\b|;|\{|::\s*\*)'
        r'|\buse\s+std\s*::\s*\{[^;]*\bprocess\b'
        r'|\bCommand\s*::\s*new\b'
        r'|\bprocess\s*::\s*Command\b'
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
