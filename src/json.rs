//! Minimal, dependency-free JSON escaping and formatting helpers.

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn str_array(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|s| escape(s)).collect();
    format!("[{}]", inner.join(", "))
}

pub fn string_array(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| escape(s)).collect();
    format!("[{}]", inner.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_control_and_quotes() {
        assert_eq!(escape("a\"b\\c\nd\t"), "\"a\\\"b\\\\c\\nd\\t\"");
        assert_eq!(escape("\u{0001}"), "\"\\u0001\"");
    }

    #[test]
    fn formats_arrays() {
        assert_eq!(str_array(&["a", "b"]), "[\"a\", \"b\"]");
    }
}
