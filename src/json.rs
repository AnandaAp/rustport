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
    fn parses_and_round_trips_values() {
        let v = parse(r#"{"a":[1,true,null,"x\n\u0041"],"b":{"c":-2.5e2}}"#).unwrap();
        assert_eq!(v.get("a").unwrap().to_json(), r#"[1,true,null,"x\nA"]"#);
        assert_eq!(v.get("b").unwrap().get("c"), Some(&Value::Number(-250.0)));
        let round = parse(&v.to_json()).unwrap();
        assert_eq!(round, v);
        assert_eq!(parse(r#""\ud83d\ude00""#).unwrap(), Value::String("\u{1f600}".into()));
    }

    #[test]
    fn rejects_malformed_json() {
        for bad in ["{", "[1,]", "{\"a\":}", "tru", "\"unterminated", "{} extra", "01x"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let deep = "[".repeat(200);
        assert!(parse(&deep).is_err());
    }

    #[test]
    fn formats_arrays() {
        assert_eq!(str_array(&["a", "b"]), "[\"a\", \"b\"]");
    }

    #[test]
    fn rejects_duplicate_keys_strict_numbers_and_node_floods() {
        assert!(parse(r#"{"a":1,"a":2}"#).is_err());
        for bad in ["01", "1.", "1e", "-", "1e999", "-1e999", "+1", ".5"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(parse("-0.5e+2").unwrap(), Value::Number(-50.0));
        let flood = format!("[{}]", "0,".repeat(100_001));
        assert!(parse(&flood).is_err());
        assert_eq!(Value::Number(f64::INFINITY).to_json(), "null");
    }
}

/// Minimal JSON value for the MCP server (hand-rolled, zero dependencies).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Compact JSON serialization.
    pub fn to_json(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => {
                if !n.is_finite() {
                    "null".to_string()
                } else if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            Value::String(s) => escape(s),
            Value::Array(items) => {
                let inner: Vec<String> = items.iter().map(|v| v.to_json()).collect();
                format!("[{}]", inner.join(","))
            }
            Value::Object(pairs) => {
                let inner: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| format!("{}:{}", escape(k), v.to_json()))
                    .collect();
                format!("{{{}}}", inner.join(","))
            }
        }
    }
}

const MAX_JSON_DEPTH: usize = 64;
/// Total values in one document, so a 16 MiB MCP line of tiny values
/// cannot amplify into unbounded allocations.
const MAX_JSON_NODES: usize = 100_000;

/// Parse JSON text. Bounded nesting; trailing garbage is an error.
pub fn parse(input: &str) -> Result<Value, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut parser = Parser { chars: &chars, pos: 0, nodes: 0 };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != chars.len() {
        return Err(format!("trailing characters at offset {}", parser.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{c}' at offset {}", self.pos))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        self.nodes += 1;
        if self.nodes > MAX_JSON_NODES {
            return Err("JSON document has too many values".to_string());
        }
        if depth > MAX_JSON_DEPTH {
            return Err("JSON nesting too deep".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some('{') => {
                self.pos += 1;
                let mut pairs = Vec::new();
                self.skip_ws();
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Ok(Value::Object(pairs));
                }
                loop {
                    self.skip_ws();
                    let key = match self.parse_value(depth + 1)? {
                        Value::String(s) => s,
                        _ => return Err(format!("object key must be a string at offset {}", self.pos)),
                    };
                    self.skip_ws();
                    self.expect(':')?;
                    let value = self.parse_value(depth + 1)?;
                    if pairs.iter().any(|(k, _)| k == &key) {
                        return Err(format!("duplicate object key '{key}'"));
                    }
                    pairs.push((key, value));
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some('}') => {
                            self.pos += 1;
                            return Ok(Value::Object(pairs));
                        }
                        _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
                    }
                }
            }
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                loop {
                    items.push(self.parse_value(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {
                            self.pos += 1;
                            return Ok(Value::Array(items));
                        }
                        _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
                    }
                }
            }
            Some('"') => Ok(Value::String(self.parse_string()?)),
            Some('t') => self.parse_keyword("true", Value::Bool(true)),
            Some('f') => self.parse_keyword("false", Value::Bool(false)),
            Some('n') => self.parse_keyword("null", Value::Null),
            Some(c) if c == '-' || c.is_ascii_digit() => self.parse_number(),
            _ => Err(format!("unexpected character at offset {}", self.pos)),
        }
    }

    fn parse_keyword(&mut self, keyword: &str, value: Value) -> Result<Value, String> {
        for expected in keyword.chars() {
            if self.peek() != Some(expected) {
                return Err(format!("invalid literal at offset {}", self.pos));
            }
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        // Strict JSON number grammar: -?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        match self.peek() {
            Some('0') => self.pos += 1,
            Some(c) if c.is_ascii_digit() => {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at offset {start}")),
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(format!("invalid number at offset {start}"));
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(format!("invalid number at offset {start}"));
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let value: f64 = text
            .parse()
            .map_err(|_| format!("invalid number '{text}'"))?;
        if !value.is_finite() {
            return Err(format!("number out of range '{text}'"));
        }
        Ok(Value::Number(value))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("unterminated string".to_string()),
                Some('"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some('\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some('"') => out.push('"'),
                        Some('\\') => out.push('\\'),
                        Some('/') => out.push('/'),
                        Some('b') => out.push('\u{08}'),
                        Some('f') => out.push('\u{0C}'),
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some('u') => {
                            self.pos += 1;
                            let first = self.parse_hex4()?;
                            if (0xD800..0xDC00).contains(&first) {
                                // High surrogate: expect a low surrogate pair.
                                if self.peek() == Some('\\') {
                                    self.pos += 1;
                                    if self.peek() == Some('u') {
                                        self.pos += 1;
                                        let second = self.parse_hex4()?;
                                        if (0xDC00..0xE000).contains(&second) {
                                            let cp = 0x10000
                                                + ((first - 0xD800) << 10)
                                                + (second - 0xDC00);
                                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                            continue;
                                        }
                                    }
                                }
                                out.push('\u{FFFD}');
                                continue;
                            }
                            out.push(char::from_u32(first).unwrap_or('\u{FFFD}'));
                            continue;
                        }
                        _ => return Err(format!("invalid escape at offset {}", self.pos)),
                    }
                    self.pos += 1;
                }
                Some(c) if (c as u32) < 0x20 => {
                    return Err(format!("control character in string at offset {}", self.pos));
                }
                Some(c) => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let c = self.peek().ok_or("truncated \\u escape")?;
            let digit = c.to_digit(16).ok_or("invalid \\u escape")?;
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }
}
