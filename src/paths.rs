//! Cross-platform portable path rules for generated files.
//!
//! Generated names must be safe on Windows (reserved device names, invalid
//! characters, trailing dots/spaces, case-insensitive NTFS), macOS/iOS
//! (case-insensitive APFS by default), Linux/Android (case-sensitive,
//! backslash is a legal filename character) at the same time. Sanitizing
//! to the strictest common denominator keeps a scaffold portable when it
//! is moved between operating systems.

/// Maximum bytes in one generated path component. Filesystems allow 255;
/// 100 leaves room for deduplication suffixes and extensions.
pub const MAX_COMPONENT_BYTES: usize = 100;

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
    "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6",
    "LPT7", "LPT8", "LPT9",
];

/// True when `component` is a Windows reserved device name, with or
/// without any extension (`CON`, `con.txt`, `COM1.tar.gz`). Windows also
/// reserves the superscript forms COM¹..COM³ / LPT¹..LPT³.
pub fn is_windows_reserved(component: &str) -> bool {
    let first = component.split('.').next().unwrap_or("");
    let normalized: String = first
        .trim_end_matches([' ', '.'])
        .chars()
        .map(|c| match c {
            '¹' => '1',
            '²' => '2',
            '³' => '3',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    RESERVED.contains(&normalized.as_str())
}

fn is_hidden_or_bidi(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFF8}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0080}'..='\u{E00FF}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

fn sanitize_char(c: char) -> char {
    if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || is_hidden_or_bidi(c) {
        '_'
    } else {
        c
    }
}

fn cap_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].trim_end_matches([' ', '.']).to_string()
}

/// Sanitize one generated path component so it is valid on every OS:
/// invalid/control characters become `_`, trailing dots/spaces are
/// trimmed, reserved device names gain a `_` suffix on the stem, and the
/// component is capped at [`MAX_COMPONENT_BYTES`] bytes (extension kept).
pub fn sanitize_component(raw: &str) -> String {
    let cleaned: String = raw.chars().map(sanitize_char).collect();
    let cleaned = cleaned.trim_end_matches([' ', '.']).to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return "_".to_string();
    }
    // Split extension at the last dot, unless it is a leading dotfile dot.
    let (stem, ext) = match cleaned.rfind('.') {
        Some(idx) if idx > 0 => (&cleaned[..idx], &cleaned[idx..]),
        _ => (cleaned.as_str(), ""),
    };
    let stem = stem.trim_end_matches([' ', '.']);
    let stem = if stem.is_empty() { "_" } else { stem };
    let ext_clean: String = ext
        .chars()
        .map(sanitize_char)
        .collect::<String>()
        .trim_end_matches([' ', '.'])
        .to_string();
    let ext_clean = if ext_clean == "." { String::new() } else { ext_clean };
    let mut stem_owned = stem.to_string();
    if is_windows_reserved(&format!("{stem_owned}{ext_clean}")) {
        // CON.txt -> CON_.txt, COM1.tar.gz -> COM1_.tar.gz (stem here is
        // "COM1.tar", so insert after the first dot segment).
        if let Some(dot) = stem_owned.find('.') {
            stem_owned.insert(dot, '_');
        } else {
            stem_owned.push('_');
        }
    }
    let ext_capped = cap_bytes(&ext_clean, 32);
    let stem_budget = MAX_COMPONENT_BYTES.saturating_sub(ext_capped.len()).max(1);
    let stem_capped = cap_bytes(&stem_owned, stem_budget);
    let stem_capped = if stem_capped.is_empty() { "_".to_string() } else { stem_capped };
    format!("{stem_capped}{ext_capped}")
}

/// Sanitize a relative path for generation. Both `/` and `\` are treated
/// as separators here (a backslash in a Unix filename must not become a
/// directory traversal when the scaffold lands on Windows), and `.`/`..`
/// segments become `_` instead of escaping.
pub fn sanitize_rel_path(rel: &str) -> String {
    let parts: Vec<String> = rel
        .split(['/', '\\'])
        .filter(|p| !p.is_empty())
        .map(sanitize_component)
        .collect();
    if parts.is_empty() {
        "_".to_string()
    } else {
        parts.join("/")
    }
}

fn add_suffix(component: &str, n: usize) -> String {
    match component.rfind('.') {
        Some(idx) if idx > 0 => format!("{}__{}{}", &component[..idx], n, &component[idx..]),
        _ => format!("{component}__{n}"),
    }
}

/// Make a list of generated relative paths unique under case-insensitive
/// comparison (Windows NTFS and default macOS/iOS APFS), deterministically
/// in input order. Later collisions gain `__2`, `__3`, ... suffixes.
/// Directory components that collide case-insensitively with a different
/// spelling are renamed the same way, so `Foo/a.png` and `foo/b.png`
/// do not silently merge into one directory on a case-insensitive disk.
pub fn dedupe_case_insensitive(paths: &[String]) -> Vec<String> {
    use std::collections::HashMap;
    let mut seen_full: HashMap<String, usize> = HashMap::new();
    // lowercase directory prefix -> exact prefix first used
    let mut seen_dirs: HashMap<String, String> = HashMap::new();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let comps: Vec<&str> = path.split('/').collect();
        let mut rebuilt: Vec<String> = Vec::with_capacity(comps.len());
        for (i, comp) in comps.iter().enumerate() {
            let mut candidate = comp.to_string();
            if i + 1 < comps.len() {
                let prefix = rebuilt
                    .iter()
                    .cloned()
                    .chain(std::iter::once(candidate.clone()))
                    .collect::<Vec<_>>()
                    .join("/");
                let lower = prefix.to_lowercase();
                if let Some(existing) = seen_dirs.get(&lower) {
                    if existing != &prefix {
                        let mut n = 2;
                        loop {
                            candidate = add_suffix(comp, n);
                            let trial = rebuilt
                                .iter()
                                .cloned()
                                .chain(std::iter::once(candidate.clone()))
                                .collect::<Vec<_>>()
                                .join("/");
                            if !seen_dirs.contains_key(&trial.to_lowercase()) {
                                break;
                            }
                            n += 1;
                        }
                    }
                }
                let final_prefix = rebuilt
                    .iter()
                    .cloned()
                    .chain(std::iter::once(candidate.clone()))
                    .collect::<Vec<_>>()
                    .join("/");
                seen_dirs
                    .entry(final_prefix.to_lowercase())
                    .or_insert(final_prefix);
            }
            rebuilt.push(candidate);
        }
        let mut candidate = rebuilt.join("/");
        let lower = candidate.to_lowercase();
        if seen_full.contains_key(&lower) {
            let mut n = 2;
            loop {
                let mut parts: Vec<String> = rebuilt.clone();
                if let Some(last) = parts.last_mut() {
                    *last = add_suffix(last, n);
                }
                candidate = parts.join("/");
                if !seen_full.contains_key(&candidate.to_lowercase()) {
                    break;
                }
                n += 1;
            }
        }
        seen_full.insert(candidate.to_lowercase(), out.len());
        out.push(candidate);
    }
    out
}

/// Normalize a path string for JSON/state output: forward slashes only.
/// (Source-relative names reported by the scanner keep a Unix backslash
/// filename faithful; that backslash is a filename character, not a
/// separator. Generated paths never contain backslashes after
/// [`sanitize_rel_path`].)
pub fn normalize_display(path: &str) -> String {
    let norm = path.replace('\\', "/");
    if let Some(unc) = norm.strip_prefix("//?/UNC/") {
        format!("//{unc}")
    } else if let Some(rest) = norm.strip_prefix("//?/") {
        rest.to_string()
    } else {
        norm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_names_any_extension_and_case() {
        for name in ["CON", "con.txt", "Prn", "AUX.md", "nul", "COM1", "com9.tar.gz", "LPT1", "lpt9.png", "COM¹.txt"] {
            assert!(is_windows_reserved(name), "{name}");
            let safe = sanitize_component(name);
            assert!(!is_windows_reserved(&safe), "{name} -> {safe}");
        }
        assert_eq!(sanitize_component("CON.txt"), "CON_.txt");
        assert_eq!(sanitize_component("console.txt"), "console.txt");
        assert_eq!(sanitize_component("COM10.txt"), "COM10.txt");
    }

    #[test]
    fn invalid_chars_trailing_dots_spaces_and_controls() {
        assert_eq!(sanitize_component("a<b>c:d\"e|f?g*h.png"), "a_b_c_d_e_f_g_h.png");
        assert_eq!(sanitize_component("name...   "), "name");
        assert_eq!(sanitize_component("name. .txt"), "name.txt");
        assert_eq!(sanitize_component("a\u{0001}b\u{007f}.png"), "a_b_.png");
        assert_eq!(sanitize_component(".."), "_");
        assert_eq!(sanitize_component(""), "_");
        assert_eq!(sanitize_component(".gitignore"), ".gitignore");
    }

    #[test]
    fn component_length_capped_keeping_extension() {
        let long = format!("{}.png", "a".repeat(300));
        let safe = sanitize_component(&long);
        assert!(safe.len() <= MAX_COMPONENT_BYTES, "{}", safe.len());
        assert!(safe.ends_with(".png"));
        let unicode = "é".repeat(200);
        assert!(sanitize_component(&unicode).len() <= MAX_COMPONENT_BYTES);
    }

    #[test]
    fn rel_path_splits_backslashes_and_neutralizes_dotdot() {
        assert_eq!(sanitize_rel_path(r"a\b\..\CON.png"), "a/b/_/CON_.png");
        assert_eq!(sanitize_rel_path("src//logo .png"), "src/logo.png");
        assert_eq!(sanitize_rel_path(""), "_");
    }

    #[test]
    fn dedupe_case_insensitive_files_and_dirs() {
        let input: Vec<String> = [
            "assets/Logo.png",
            "assets/logo.PNG",
            "assets/LOGO.png",
            "Foo/a.png",
            "foo/b.png",
            "foo/a.png",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = dedupe_case_insensitive(&input);
        assert_eq!(out[0], "assets/Logo.png");
        assert_eq!(out[1], "assets/logo__2.PNG");
        assert_eq!(out[2], "assets/LOGO__3.png");
        assert_eq!(out[3], "Foo/a.png");
        assert_ne!(out[4].to_lowercase(), "foo/b.png");
        let lowers: Vec<String> = out.iter().map(|p| p.to_lowercase()).collect();
        let mut sorted = lowers.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), lowers.len(), "{out:?}");
        // Deterministic: same input, same output.
        assert_eq!(dedupe_case_insensitive(&input), out);
    }

    #[test]
    fn display_normalizes_separators() {
        assert_eq!(normalize_display(r"C:\Users\app\out"), "C:/Users/app/out");
        assert_eq!(normalize_display(r"\\?\C:\work\out"), "C:/work/out");
        assert_eq!(normalize_display(r"\\?\UNC\srv\share\out"), "//srv/share/out");
    }

    #[test]
    fn neutralizes_bidi_c1_and_zero_width_chars_in_paths() {
        let trojan = "assets/invoice_\u{202E}gpj.exe";
        let safe = sanitize_rel_path(trojan);
        assert!(!safe.contains('\u{202E}'), "{safe:?}");
        assert_eq!(safe, "assets/invoice__gpj.exe");

        let c1_zw = "dir/\u{0085}file\u{200B}\u{FEFF}\u{00AD}\u{061C}\u{2066}\u{E0041}.png";
        let safe2 = sanitize_rel_path(c1_zw);
        assert!(!safe2.chars().any(is_hidden_or_bidi), "{safe2:?}");
        assert_eq!(safe2, "dir/_file______.png");

        // Invisible fillers, Khmer inherent vowels, and variation selector supplements.
        let extra = "a\u{115F}\u{1160}\u{17B4}\u{17B5}\u{2800}\u{3164}\u{FFA0}\u{E0100}\u{E01EF}b.txt";
        let safe3 = sanitize_rel_path(extra);
        assert!(!safe3.chars().any(is_hidden_or_bidi), "{safe3:?}");
        assert_eq!(safe3, "a_________b.txt");

        // Remaining Unicode Cf / Default Ignorable format controls.
        let cf_extra = "x\u{0600}\u{06DD}\u{070F}\u{0890}\u{08E2}\u{110BD}\u{110CD}\u{13430}\u{1BCA0}\u{1D173}\u{FFF0}\u{E0080}y.txt";
        let safe4 = sanitize_rel_path(cf_extra);
        assert!(!safe4.chars().any(is_hidden_or_bidi), "{safe4:?}");
        assert_eq!(safe4, "x____________y.txt");

        // Hidden-char obfuscated Windows reserved name stays safe.
        let obf = sanitize_component("CON\u{200B}.txt");
        assert!(!is_windows_reserved(&obf), "{obf:?}");
        assert!(!obf.chars().any(is_hidden_or_bidi), "{obf:?}");
    }

    #[test]
    fn mutated_paths_sanitize_never_panics_seeded_lcg() {
        let alphabet: &[char] = &[
            'a', 'A', 'c', 'C', 'o', 'O', 'n', 'N', '1', '.', '/', '\\', ':', '*', '?', ' ',
            '\0', '\u{0085}', '\u{00AD}', '\u{202E}', '\u{200B}', '\u{2066}', '¹', 'é', 'É', '🦀',
        ];
        let reserved_seeds = ["CON", "PRN.txt", "AUX.tar.gz", "COM1.png", "COM¹.txt", "LPT9"];
        let mut seed: u64 = 0x9A7B_0241_0001;
        let next = |s: &mut u64| -> usize {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*s >> 33) as usize
        };

        let mut sanitized = Vec::with_capacity(262);
        for r in reserved_seeds {
            sanitized.push(sanitize_rel_path(r));
        }
        for _ in 0..256 {
            // Length up to 139 chars exceeds MAX_COMPONENT_BYTES (100) to exercise UTF-8 truncation.
            let len = next(&mut seed) % 140;
            let raw: String = (0..len)
                .map(|_| alphabet[next(&mut seed) % alphabet.len()])
                .collect();
            let rel = sanitize_rel_path(&raw);
            assert!(!rel.is_empty());
            assert!(!rel.contains('\\'), "{rel:?}");
            assert!(!rel.chars().any(is_hidden_or_bidi), "{rel:?}");
            for comp in rel.split('/') {
                assert!(!comp.is_empty(), "empty component in {rel:?}");
                assert!(comp.len() <= MAX_COMPONENT_BYTES, "{comp:?}");
                assert_ne!(comp, ".");
                assert_ne!(comp, "..");
                assert!(!is_windows_reserved(comp), "reserved leaked: {comp:?}");
            }
            sanitized.push(rel);
        }

        let deduped = dedupe_case_insensitive(&sanitized);
        assert_eq!(deduped.len(), sanitized.len());
        for rel in &deduped {
            assert!(!rel.chars().any(is_hidden_or_bidi), "{rel:?}");
            for comp in rel.split('/') {
                assert!(!comp.is_empty(), "empty deduped component in {rel:?}");
                assert_ne!(comp, ".");
                assert_ne!(comp, "..");
                assert!(!is_windows_reserved(comp), "reserved deduped: {comp:?}");
            }
        }
        let mut lowers: Vec<String> = deduped.iter().map(|s| s.to_lowercase()).collect();
        lowers.sort();
        lowers.dedup();
        assert_eq!(lowers.len(), deduped.len());
    }
}
