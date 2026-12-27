//! Static shell completion scripts for bash, zsh, fish, and PowerShell.
//!
//! Scripts are generated from the command/flag tables below so every shell
//! covers the same CLI surface. No external completion generator is used.

pub const COMMANDS: &[&str] = &[
    "frameworks",
    "scan",
    "convert-html",
    "convert-jsx",
    "convert-sfc",
    "port",
    "status",
    "verify",
    "update",
    "setup",
    "completions",
    "doctor",
    "mcp",
    "help",
];

pub const FLAGS: &[&str] = &[
    "--help",
    "--version",
    "--json",
    "--source",
    "--output",
    "--framework",
    "--input",
    "--target",
    "--component",
    "--format",
    "--mode",
    "--interactive",
    "--files-only",
    "--copy-assets",
    "--resume",
    "--dry-run",
    "--force",
    "--max-files",
    "--max-bytes",
    "--no-config",
    "--no-copy-assets",
    "--workspace",
    "--no-workspace",
    "--limit",
    "--strict",
    "--latest",
    "--release-json",
    "--no-prompt",
    "--agent",
    "--global",
    "--mcp",
    "--plugin",
    "--skip-mcp",
    "--skip-plugin",
    "--copy",
    "--symlink",
    "--refresh",
    "--update-local-plugins",
    "--all",
    "--list",
    "--yes",
    "--only",
    "--file",
];

pub const SHORT_FLAGS: &[&str] = &["-h", "-V", "-s", "-o", "-f", "-i", "-t", "-c", "-a", "-g", "-l", "-y"];

pub const SHELLS: &[&str] = &["bash", "zsh", "fish", "powershell"];

/// Render the completion script for `shell`, or `None` if unsupported.
pub fn completion_script(shell: &str) -> Option<String> {
    match shell.to_ascii_lowercase().as_str() {
        "bash" => Some(bash_script()),
        "zsh" => Some(zsh_script()),
        "fish" => Some(fish_script()),
        "powershell" | "pwsh" => Some(powershell_script()),
        _ => None,
    }
}

fn bash_script() -> String {
    format!(
        r#"# rustport bash completion
_rustport() {{
    local cur prev words cword
    _init_completion || return
    local commands="{commands}"
    local flags="{flags}"
    if [[ $cword -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "$commands $flags" -- "$cur") )
        return
    fi
    case "$prev" in
        --framework|-f)
            COMPREPLY=( $(compgen -W "dioxus leptos yew egui iced slint tauri axum" -- "$cur") ) ;;
        --target|-t)
            COMPREPLY=( $(compgen -W "dioxus leptos yew" -- "$cur") ) ;;
        --format)
            COMPREPLY=( $(compgen -W "vue svelte astro" -- "$cur") ) ;;
        --agent|-a)
            COMPREPLY=( $(compgen -W "claude claude-code gemini gemini-cli codex cursor antigravity opencode hermes hermes-agent generic all" -- "$cur") ) ;;
        completions)
            COMPREPLY=( $(compgen -W "bash zsh fish powershell" -- "$cur") ) ;;
        *)
            COMPREPLY=( $(compgen -W "$flags" -- "$cur") ) ;;
    esac
}}
complete -F _rustport rustport
"#,
        commands = COMMANDS.join(" "),
        flags = format_args!("{} {}", FLAGS.join(" "), SHORT_FLAGS.join(" "))
    )
}

fn zsh_script() -> String {
    format!(
        r#"#compdef rustport
# rustport zsh completion
_rustport() {{
    local -a commands flags
    commands=({commands})
    flags=({flags})
    if (( CURRENT == 2 )); then
        _describe 'command' commands
        _values 'flag' $flags
        return
    fi
    case "${{words[CURRENT-1]}}" in
        --framework|-f)
            _values 'framework' dioxus leptos yew egui iced slint tauri axum
            return ;;
        --target|-t)
            _values 'target' dioxus leptos yew
            return ;;
        --format)
            _values 'format' vue svelte astro
            return ;;
        --agent|-a)
            _values 'agent' claude claude-code gemini gemini-cli codex cursor antigravity opencode hermes hermes-agent generic all
            return ;;
    esac
    case "${{words[2]}}" in
        completions)
            _values 'shell' bash zsh fish powershell ;;
        *)
            _values 'flag' $flags ;;
    esac
}}
_rustport "$@"
"#,
        commands = COMMANDS
            .iter()
            .map(|c| format!("'{c}'"))
            .collect::<Vec<_>>()
            .join(" "),
        flags = FLAGS
            .iter()
            .chain(SHORT_FLAGS.iter())
            .map(|f| format!("'{f}'"))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn fish_script() -> String {
    let mut out = String::from("# rustport fish completion\n");
    out.push_str("complete -c rustport -f\n");
    for cmd in COMMANDS {
        out.push_str(&format!(
            "complete -c rustport -n '__fish_use_subcommand' -a {cmd}\n"
        ));
    }
    for flag in FLAGS {
        let long = flag.trim_start_matches('-');
        out.push_str(&format!("complete -c rustport -l {long}\n"));
    }
    out.push_str(
        "complete -c rustport -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish powershell'\n",
    );
    out.push_str(
        "complete -c rustport -l framework -xa 'dioxus leptos yew egui iced slint tauri axum'\n",
    );
    out.push_str("complete -c rustport -l target -xa 'dioxus leptos yew'\n");
    out.push_str("complete -c rustport -l format -xa 'vue svelte astro'\n");
    out.push_str("complete -c rustport -l agent -xa 'claude claude-code gemini gemini-cli codex cursor antigravity opencode hermes hermes-agent generic all'\n");
    out.push_str("complete -c rustport -s a -xa 'claude claude-code gemini gemini-cli codex cursor antigravity opencode hermes hermes-agent generic all'\n");
    for short in SHORT_FLAGS {
        let name = short.trim_start_matches('-');
        out.push_str(&format!("complete -c rustport -s {name}\n"));
    }
    out.push_str(
        "complete -c rustport -s f -xa 'dioxus leptos yew egui iced slint tauri axum'\n",
    );
    out.push_str("complete -c rustport -s t -xa 'dioxus leptos yew'\n");
    out
}

fn powershell_script() -> String {
    format!(
        r#"# rustport PowerShell completion
Register-ArgumentCompleter -CommandName rustport -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $commands = @({commands})
    $flags = @({flags})
    $elements = $commandAst.CommandElements
    $candidates = if ($elements.Count -le 2) {{ $commands + $flags }} else {{ $flags }}
    if ($elements.Count -ge 2 -and $elements[1].Value -eq 'completions') {{
        $candidates = @('bash', 'zsh', 'fish', 'powershell')
    }}
    if ($elements.Count -ge 2) {{
        $prev = $elements[$elements.Count - 2].Value
        if ($prev -eq '--framework' -or $prev -eq '-f') {{
            $candidates = @('dioxus', 'leptos', 'yew', 'egui', 'iced', 'slint', 'tauri', 'axum')
        }} elseif ($prev -eq '--target' -or $prev -eq '-t') {{
            $candidates = @('dioxus', 'leptos', 'yew')
        }} elseif ($prev -eq '--format') {{
            $candidates = @('vue', 'svelte', 'astro')
        }} elseif ($prev -eq '--agent' -or $prev -eq '-a') {{
            $candidates = @('claude', 'claude-code', 'gemini', 'gemini-cli', 'codex', 'cursor', 'antigravity', 'opencode', 'hermes', 'hermes-agent', 'generic', 'all')
        }}
    }}
    $candidates |
        Where-Object {{ $_ -like "$wordToComplete*" }} |
        ForEach-Object {{
            [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
        }}
}}
"#,
        commands = COMMANDS
            .iter()
            .map(|c| format!("'{c}'"))
            .collect::<Vec<_>>()
            .join(", "),
        flags = FLAGS
            .iter()
            .chain(SHORT_FLAGS.iter())
            .map(|f| format!("'{f}'"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shell_covers_all_commands_and_flags() {
        for shell in SHELLS {
            let script = completion_script(shell).unwrap();
            for cmd in COMMANDS {
                assert!(script.contains(cmd), "{shell} missing command {cmd}");
            }
            for flag in FLAGS {
                // fish spells long flags as `-l name`, others as `--name`.
                let needle = if *shell == "fish" {
                    flag.trim_start_matches('-')
                } else {
                    flag
                };
                assert!(script.contains(needle), "{shell} missing flag {flag}");
            }
        }
        for shell in SHELLS {
            let script = completion_script(shell).unwrap();
            for short in SHORT_FLAGS {
                let needle = if *shell == "fish" {
                    format!("-s {}", short.trim_start_matches('-'))
                } else {
                    short.to_string()
                };
                assert!(script.contains(&needle), "{shell} missing short flag {short}");
            }
            // Value completion for framework/target in every shell.
            assert!(script.contains("dioxus"), "{shell} missing framework values");
            assert!(script.contains("leptos"), "{shell} missing target values");
        }
        assert!(completion_script("tcsh").is_none());
        assert!(completion_script("pwsh").is_some());
    }
}
