//! Optional `rustport.toml` configuration.
//!
//! Hand-rolled parser for exactly four keys (`framework`, `copy_assets`,
//! `max_files`, `exclude`), zero dependencies. The file is looked up in
//! the source root first, then the current directory. CLI flags override
//! config values. Unknown keys produce warnings (reported in scan/port
//! output), malformed files are a usage error (exit 2), and
//! `--no-config` disables lookup entirely. Size, line, and entry counts
//! are bounded so a hostile config in an untrusted source tree cannot
//! exhaust memory; a symlinked config file is refused.

use std::fs;
use std::path::{Path, PathBuf};

use crate::safety::{self, SafetyError};

pub const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_CONFIG_LINES: usize = 2_000;
const MAX_EXCLUDE_ENTRIES: usize = 256;
const MAX_PATTERN_CHARS: usize = 512;
pub const MAX_MAX_FILES: usize = 1_000_000;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub framework: Option<String>,
    pub copy_assets: Option<bool>,
    pub max_files: Option<usize>,
    pub exclude: Vec<String>,
    pub warnings: Vec<String>,
    /// File the config was loaded from, if any.
    pub path: Option<PathBuf>,
}

/// Load config for a source tree. `source_root` should be the canonical
/// source directory. Missing files are fine (empty config).
pub fn load_config(source_root: &Path, no_config: bool) -> Result<Config, SafetyError> {
    if no_config {
        return Ok(Config::default());
    }
    let mut candidates = vec![source_root.join("rustport.toml")];
    if let Ok(cwd) = std::env::current_dir() {
        let cwd_candidate = cwd.join("rustport.toml");
        let same = fs::canonicalize(&cwd_candidate)
            .ok()
            .zip(fs::canonicalize(&candidates[0]).ok())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if !same {
            candidates.push(cwd_candidate);
        }
    }
    for candidate in candidates {
        match fs::symlink_metadata(&candidate) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(SafetyError::new(format!(
                        "safety block: rustport.toml must be a regular file, not a symlink ({})",
                        candidate.display()
                    )));
                }
                if meta.len() > MAX_CONFIG_BYTES {
                    return Err(SafetyError::new(format!(
                        "config error: {} exceeds the {MAX_CONFIG_BYTES} byte limit",
                        candidate.display()
                    )));
                }
                let mut file = safety::open_file_nofollow(&candidate)?;
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(
                    &mut std::io::Read::take(&mut file, MAX_CONFIG_BYTES + 1),
                    &mut bytes,
                )
                .map_err(|e| {
                    SafetyError::runtime(format!(
                        "cannot read config ({}): {e}",
                        candidate.display()
                    ))
                })?;
                if bytes.len() as u64 > MAX_CONFIG_BYTES {
                    return Err(SafetyError::new(format!(
                        "config error: {} exceeds the {MAX_CONFIG_BYTES} byte limit",
                        candidate.display()
                    )));
                }
                let text = String::from_utf8(bytes).map_err(|_| {
                    SafetyError::new(format!(
                        "config error: {} is not valid UTF-8",
                        candidate.display()
                    ))
                })?;
                let mut config = parse_config(&text).map_err(|msg| {
                    SafetyError::new(format!("config error: {}: {msg}", candidate.display()))
                })?;
                config.path = Some(candidate);
                return Ok(config);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect config ({}): {e}",
                    candidate.display()
                )));
            }
        }
    }
    Ok(Config::default())
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut in_literal = false;
    let mut prev = '\0';
    for (i, c) in line.char_indices() {
        match c {
            '"' if !in_literal && prev != '\\' => in_str = !in_str,
            '\'' if !in_str => in_literal = !in_literal,
            '#' if !in_str && !in_literal => return &line[..i],
            _ => {}
        }
        prev = c;
    }
    line
}

/// Parse the supported TOML subset. Errors are plain messages; the caller
/// adds the file path and maps them to exit 2.
pub fn parse_config(text: &str) -> Result<Config, String> {
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(format!("file exceeds the {MAX_CONFIG_BYTES} byte limit"));
    }
    // Join multiline arrays into logical lines first.
    let mut logical: Vec<(usize, String)> = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (idx, raw) in text.lines().enumerate() {
        if idx >= MAX_CONFIG_LINES {
            return Err(format!("more than {MAX_CONFIG_LINES} lines"));
        }
        let line = strip_comment(raw).trim().to_string();
        match &mut pending {
            Some((_, buf)) => {
                buf.push(' ');
                buf.push_str(&line);
                if line.contains(']') {
                    if let Some(entry) = pending.take() {
                        logical.push(entry);
                    }
                }
            }
            None => {
                if line.starts_with("exclude") && line.contains('[') && !line.contains(']') {
                    pending = Some((idx + 1, line));
                } else {
                    logical.push((idx + 1, line));
                }
            }
        }
    }
    if pending.is_some() {
        return Err("unterminated exclude array".to_string());
    }

    let mut config = Config::default();
    let mut section = String::new();
    let mut seen: Vec<String> = Vec::new();
    for (lineno, line) in logical {
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 {
                return Err(format!("line {lineno}: malformed section header"));
            }
            section = line[1..line.len() - 1].trim().to_string();
            config
                .warnings
                .push(format!("unknown config section [{section}] ignored"));
            continue;
        }
        let Some(eq) = line.find('=') else {
            return Err(format!("line {lineno}: expected key = value"));
        };
        let key = line[..eq].trim().trim_matches('"').trim_matches('\'').to_string();
        let value = line[eq + 1..].trim().to_string();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("line {lineno}: invalid key '{key}'"));
        }
        let full_key = if section.is_empty() {
            key.clone()
        } else {
            format!("{section}.{key}")
        };
        let known = section.is_empty()
            && matches!(key.as_str(), "framework" | "copy_assets" | "max_files" | "exclude");
        if !known {
            let warning = format!("unknown config key '{full_key}' ignored");
            if !config.warnings.contains(&warning) {
                config.warnings.push(warning);
            }
            continue;
        }
        if seen.contains(&key) {
            return Err(format!("line {lineno}: duplicate key '{key}'"));
        }
        seen.push(key.clone());
        match key.as_str() {
            "framework" => {
                let v = parse_string(&value)
                    .ok_or_else(|| format!("line {lineno}: framework must be a string"))?;
                if v.is_empty() || v.len() > 64 || v.chars().any(|c| c.is_control()) {
                    return Err(format!("line {lineno}: invalid framework value"));
                }
                config.framework = Some(v);
            }
            "copy_assets" => {
                config.copy_assets = Some(match value.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err(format!("line {lineno}: copy_assets must be true or false")),
                });
            }
            "max_files" => {
                let cleaned: String = value.chars().filter(|c| *c != '_').collect();
                let n: usize = cleaned
                    .parse()
                    .map_err(|_| format!("line {lineno}: max_files must be a positive integer"))?;
                if n == 0 || n > MAX_MAX_FILES {
                    return Err(format!(
                        "line {lineno}: max_files must be between 1 and {MAX_MAX_FILES}"
                    ));
                }
                config.max_files = Some(n);
            }
            "exclude" => {
                config.exclude = parse_string_array(&value)
                    .ok_or_else(|| format!("line {lineno}: exclude must be an array of strings"))?;
                if config.exclude.len() > MAX_EXCLUDE_ENTRIES {
                    return Err(format!(
                        "line {lineno}: exclude has more than {MAX_EXCLUDE_ENTRIES} entries"
                    ));
                }
                for pattern in &config.exclude {
                    validate_exclude_pattern(pattern)
                        .map_err(|msg| format!("line {lineno}: {msg}"))?;
                }
            }
            _ => unreachable!(),
        }
    }
    Ok(config)
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix('\'') {
        let end = rest.find('\'')?;
        if !rest[end + 1..].trim().is_empty() {
            return None;
        }
        return Some(rest[..end].to_string());
    }
    let rest = value.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars().peekable();
    loop {
        match chars.next()? {
            '"' => {
                if chars.collect::<String>().trim().is_empty() {
                    return Some(out);
                }
                return None;
            }
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if hex.len() != 4 {
                        return None;
                    }
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c if (c as u32) < 0x20 => return None,
            c => out.push(c),
        }
    }
}

fn parse_string_array(value: &str) -> Option<Vec<String>> {
    let inner = value.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    // Split on commas outside strings.
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_str = false;
    let mut in_literal = false;
    let mut prev = '\0';
    for c in inner.chars() {
        match c {
            '"' if !in_literal && prev != '\\' => {
                in_str = !in_str;
                current.push(c);
            }
            '\'' if !in_str => {
                in_literal = !in_literal;
                current.push(c);
            }
            ',' if !in_str && !in_literal => {
                items.push(current.trim().to_string());
                current = String::new();
            }
            _ => current.push(c),
        }
        prev = c;
    }
    if in_str || in_literal {
        return None;
    }
    let last = current.trim().to_string();
    if !last.is_empty() {
        items.push(last);
    }
    items.iter().map(|item| parse_string(item)).collect()
}

/// Exclude patterns are relative globs. Absolute paths, drive letters,
/// UNC prefixes, and `..` segments are rejected so a config cannot point
/// exclusion (or confusion) outside the source tree.
pub fn validate_exclude_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() || pattern.chars().count() > MAX_PATTERN_CHARS {
        return Err(format!("invalid exclude pattern '{pattern}'"));
    }
    if pattern.chars().any(|c| c.is_control()) {
        return Err("exclude pattern contains control characters".to_string());
    }
    let normalized = pattern.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("exclude pattern must be relative: '{pattern}'"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(format!("exclude pattern must be relative: '{pattern}'"));
    }
    if normalized.split('/').any(|seg| seg == "..") {
        return Err(format!("exclude pattern must not contain '..': '{pattern}'"));
    }
    if normalized.matches("**").count() > 4 {
        return Err(format!("exclude pattern has too many '**': '{pattern}'"));
    }
    Ok(())
}

/// True when source-relative `rel` (forward slashes) matches any exclude
/// pattern. Patterns without a slash match the basename at any depth;
/// a pattern also matches everything under a matched directory prefix.
pub fn is_excluded(rel: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        let pat = pattern.replace('\\', "/");
        let pat = pat.strip_prefix("./").unwrap_or(&pat);
        let pat = pat.trim_end_matches('/');
        if pat.is_empty() {
            return false;
        }
        if !pat.contains('/') {
            let base = rel.rsplit('/').next().unwrap_or(rel);
            return glob_match(pat, base) || glob_match(pat, rel);
        }
        if glob_match(pat, rel) {
            return true;
        }
        // Directory prefix: pattern "src/gen" excludes "src/gen/a.ts".
        let mut prefix = String::new();
        for (i, seg) in rel.split('/').enumerate() {
            if i > 0 {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if glob_match(pat, &prefix) {
                return true;
            }
        }
        false
    })
}

/// Glob match: `*` within a segment, `?` one non-slash character,
/// `**` across segments. Dynamic programming, so hostile patterns
/// cannot cause exponential backtracking.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Tok {
        Char(char),
        AnyOne,
        Star,
        DoubleStar,
    }
    let pchars: Vec<char> = pattern.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < pchars.len() {
        match pchars[i] {
            '*' if pchars.get(i + 1) == Some(&'*') => {
                toks.push(Tok::DoubleStar);
                i += 2;
                // "**/" also matches zero directories.
                if pchars.get(i) == Some(&'/') {
                    i += 1;
                    toks.push(Tok::Char('/'));
                    // handled by DoubleStar consuming the slash below
                }
            }
            '*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            '?' => {
                toks.push(Tok::AnyOne);
                i += 1;
            }
            c => {
                toks.push(Tok::Char(c));
                i += 1;
            }
        }
    }
    let t: Vec<char> = text.chars().collect();
    // dp[ti][pi]
    let mut dp = vec![vec![false; toks.len() + 1]; t.len() + 1];
    dp[t.len()][toks.len()] = true;
    for ti in (0..=t.len()).rev() {
        for pi in (0..toks.len()).rev() {
            dp[ti][pi] = match toks[pi] {
                Tok::Char(c) => {
                    ti < t.len()
                        && t[ti] == c
                        && dp[ti + 1][pi + 1]
                        // "**/x" matching "x": DoubleStar then '/' may
                        // consume nothing at all.
                        || (c == '/' && pi > 0 && toks[pi - 1] == Tok::DoubleStar && dp[ti][pi + 1])
                }
                Tok::AnyOne => ti < t.len() && t[ti] != '/' && dp[ti + 1][pi + 1],
                Tok::Star => {
                    dp[ti][pi + 1] || (ti < t.len() && t[ti] != '/' && dp[ti + 1][pi])
                }
                Tok::DoubleStar => dp[ti][pi + 1] || (ti < t.len() && dp[ti + 1][pi]),
            };
        }
    }
    dp[0][0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_keys_and_warns_unknown() {
        let cfg = parse_config(
            "# comment\nframework = \"leptos\"\ncopy_assets = true\nmax_files = 1234\nexclude = [\"dist/**\", '*.log', \"src/gen\"]\nunknown_key = 1\n[extra]\nfoo = \"bar\"\n",
        )
        .unwrap();
        assert_eq!(cfg.framework.as_deref(), Some("leptos"));
        assert_eq!(cfg.copy_assets, Some(true));
        assert_eq!(cfg.max_files, Some(1234));
        assert_eq!(cfg.exclude.len(), 3);
        assert!(cfg.warnings.iter().any(|w| w.contains("unknown_key")), "{:?}", cfg.warnings);
        assert!(cfg.warnings.iter().any(|w| w.contains("extra")), "{:?}", cfg.warnings);
    }

    #[test]
    fn multiline_exclude_array() {
        let cfg = parse_config("exclude = [\n  \"a/**\",\n  \"b.log\",\n]\n").unwrap();
        assert_eq!(cfg.exclude, vec!["a/**", "b.log"]);
    }

    #[test]
    fn malformed_and_hostile_configs_rejected() {
        for bad in [
            "framework = leptos",
            "framework = \"a\"\nframework = \"b\"",
            "copy_assets = yes",
            "max_files = 0",
            "max_files = -5",
            "max_files = 99999999999999999999",
            "exclude = \"dist\"",
            "exclude = [\"../outside\"]",
            "exclude = [\"/etc/**\"]",
            "exclude = [\"C:\\\\Windows\"]",
            "exclude = [\"\\\\\\\\server\\\\share\"]",
            "not a config line",
            "framework = \"unterminated",
            "exclude = [\"a\", 42]",
        ] {
            assert!(parse_config(bad).is_err(), "{bad}");
        }
        let huge = format!("framework = \"{}\"\n", "x".repeat(70 * 1024));
        assert!(parse_config(&huge).is_err());
        let many: Vec<String> = (0..300).map(|i| format!("\"f{i}.log\"")).collect();
        assert!(parse_config(&format!("exclude = [{}]", many.join(","))).is_err());
    }

    #[test]
    fn exclude_glob_semantics() {
        let pats = vec![
            "*.log".to_string(),
            "src/gen".to_string(),
            "docs/**/*.tmp".to_string(),
            "build/**".to_string(),
        ];
        assert!(is_excluded("a/b/c.log", &pats));
        assert!(is_excluded("src/gen/page.tsx", &pats));
        assert!(is_excluded("docs/x.tmp", &pats));
        assert!(is_excluded("docs/a/b/x.tmp", &pats));
        assert!(is_excluded("build/out.js", &pats));
        assert!(!is_excluded("src/app.tsx", &pats));
        assert!(!is_excluded("docs/x.md", &pats));
        assert!(glob_match("src/*.tsx", "src/App.tsx"));
        assert!(!glob_match("src/*.tsx", "src/deep/App.tsx"));
        assert!(glob_match("**/*.png", "logo.png"));
        // Hostile pattern cannot hang the matcher.
        assert!(!glob_match("**/**/**/**/x", &"a/".repeat(200)));
    }

    #[test]
    fn mutated_glob_match_never_panics_and_resists_redos_seeded_lcg() {
        let alphabet: &[char] = &['a', 'b', '/', '\\', '*', '?', '.', '-', '_', '\0', '🦀'];
        let mut seed: u64 = 0x5EED_C0DE_0242;
        let next = |s: &mut u64| -> usize {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*s >> 33) as usize
        };

        assert!(glob_match("", ""));
        assert!(!glob_match("", "a"));

        for _ in 0..512 {
            let plen = next(&mut seed) % 36;
            let tlen = next(&mut seed) % 48;
            let pat: String = (0..plen)
                .map(|_| alphabet[next(&mut seed) % alphabet.len()])
                .collect();
            let txt: String = (0..tlen)
                .map(|_| alphabet[next(&mut seed) % alphabet.len()])
                .collect();
            let _ = glob_match(&pat, &txt);
            let _ = is_excluded(&txt, std::slice::from_ref(&pat));
            if !pat.contains('*') && !pat.contains('?') {
                assert!(glob_match(&pat, &pat), "literal self-match failed for {pat:?}");
            }
        }

        // Classic ReDoS wildcard-flood and nested `**/a/**` patterns must finish without panic.
        let redos_pat = format!("{}b", "*a".repeat(24));
        let redos_txt = format!("{}c", "a".repeat(64));
        assert!(!glob_match(&redos_pat, &redos_txt));
        let redos_nested = format!("{}b", "**/a/".repeat(16));
        assert!(!glob_match(&redos_nested, &"a/".repeat(64)));
    }
}
