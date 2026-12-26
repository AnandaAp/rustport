//! Pure-Rust, bounded-depth HTML tokenizer/parser used by `html_convert`.

const MAX_HTML_DEPTH: usize = crate::safety::MAX_NESTING_DEPTH;

#[derive(Debug, Clone)]
pub enum Node {
    Element {
        tag: String,
        attrs: Vec<(String, Option<String>)>,
        children: Vec<Node>,
        self_closing: bool,
    },
    Text(String),
    Comment(String),
    /// JSX fragment (`<>...</>`); produced by `jsx_convert`, never by the HTML parser.
    Fragment(Vec<Node>),
    /// JSX conditional rendering: `{cond && <X/>}` or `{cond ? <X/> : <Y/>}`.
    /// `cond` is the raw JS condition text; renderers map simple forms to
    /// Rust and keep complex forms as a visible TODO.
    Conditional {
        cond: String,
        then: Vec<Node>,
        else_: Vec<Node>,
    },
    /// JSX list rendering: `{items.map((item) => <li key={item.id}/>)}`.
    List {
        collection: String,
        item: String,
        index: Option<String>,
        key: Option<String>,
        body: Vec<Node>,
    },
    /// Simple identifier/member expression child: `{count}`, `{item.name}`.
    Expr(String),
    /// JSX `{children}` / `{props.children}`: renderers emit the target
    /// children prop and the component signature gains a children parameter.
    Children,
}

pub fn parse_nodes(input: &str) -> Vec<Node> {
    let mut parser = Parser {
        chars: input.chars().collect(),
        pos: 0,
        depth: 0,
    };
    parser.parse_children(None)
}

pub fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        let mut idx = self.pos;
        for ch in s.chars() {
            match self.chars.get(idx) {
                Some(&c) if c == ch => idx += 1,
                _ => return false,
            }
        }
        true
    }

    fn starts_with_ignore_case(&self, s: &str) -> bool {
        let mut idx = self.pos;
        for ch in s.chars() {
            match self.chars.get(idx) {
                Some(&c) if c.eq_ignore_ascii_case(&ch) => idx += 1,
                _ => return false,
            }
        }
        true
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn read_until(&mut self, needle: &str) -> String {
        let mut out = String::new();
        while !self.eof() && !self.starts_with(needle) {
            out.push(self.chars[self.pos]);
            self.pos += 1;
        }
        if self.starts_with(needle) {
            self.pos += needle.chars().count();
        }
        out
    }

    fn read_name(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':' || c == '.' {
                out.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        out
    }

    fn parse_children(&mut self, closing_tag: Option<&str>) -> Vec<Node> {
        let mut nodes = Vec::new();
        while !self.eof() {
            if self.starts_with("<!--") {
                self.pos += 4;
                let comment = self.read_until("-->");
                nodes.push(Node::Comment(comment));
                continue;
            }
            if self.starts_with_ignore_case("<!doctype") {
                let _ = self.read_until(">");
                continue;
            }
            if self.starts_with("</") {
                if let Some(expected) = closing_tag {
                    self.pos += 2;
                    self.skip_ws();
                    let name = self.read_name();
                    let _ = self.read_until(">");
                    if name.eq_ignore_ascii_case(expected) {
                        return nodes;
                    }
                    continue;
                } else {
                    let _ = self.read_until(">");
                    continue;
                }
            }
            if self.peek() == Some('<') {
                if let Some(el) = self.parse_element() {
                    nodes.push(el);
                    continue;
                }
            }
            let mut text = String::new();
            while !self.eof() && self.peek() != Some('<') {
                text.push(self.chars[self.pos]);
                self.pos += 1;
            }
            if !text.trim().is_empty() {
                nodes.push(Node::Text(text));
            }
        }
        nodes
    }

    fn parse_element(&mut self) -> Option<Node> {
        if self.peek() != Some('<') {
            return None;
        }
        self.pos += 1;
        let tag = self.read_name();
        if tag.is_empty() {
            return None;
        }

        let mut attrs = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_ws();
            if self.eof() {
                break;
            }
            if self.starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.peek() == Some('>') {
                self.pos += 1;
                break;
            }
            let name = self.read_name();
            if name.is_empty() {
                self.pos += 1;
                continue;
            }
            self.skip_ws();
            let val = if self.peek() == Some('=') {
                self.pos += 1;
                self.skip_ws();
                Some(self.parse_attr_value())
            } else {
                None
            };
            attrs.push((name, val));
        }

        let lower = tag.to_ascii_lowercase();
        let void = is_void_tag(&lower);
        let children = if self_closing || void {
            Vec::new()
        } else if lower == "script" || lower == "style" {
            let close = format!("</{lower}");
            let mut raw = String::new();
            while !self.eof() && !self.starts_with_ignore_case(&close) {
                raw.push(self.chars[self.pos]);
                self.pos += 1;
            }
            if !self.eof() {
                let _ = self.read_until(">");
            }
            vec![Node::Comment(format!(
                "inline <{lower}> skipped ({} chars) — port manually",
                raw.len()
            ))]
        } else if self.depth >= MAX_HTML_DEPTH {
            vec![Node::Comment(
                "nesting depth limit reached — truncated for safety".to_string(),
            )]
        } else {
            self.depth += 1;
            let parsed = self.parse_children(Some(&tag));
            self.depth -= 1;
            parsed
        };

        Some(Node::Element {
            tag,
            attrs,
            children,
            self_closing: self_closing || void,
        })
    }

    fn parse_attr_value(&mut self) -> String {
        let raw = match self.peek() {
            Some('"') => {
                self.pos += 1;
                self.read_until("\"")
            }
            Some('\'') => {
                self.pos += 1;
                self.read_until("'")
            }
            _ => {
                let mut out = String::new();
                while let Some(c) = self.peek() {
                    if c.is_whitespace() || c == '>' || c == '/' {
                        break;
                    }
                    out.push(c);
                    self.pos += 1;
                }
                out
            }
        };
        // Strip internal AST sentinel control bytes so untrusted HTML/SFC
        // attribute values can never spoof converter sentinels.
        raw.chars()
            .filter(|&c| !matches!(c, '\u{1}' | '\u{2}' | '\u{3}'))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_void_tags_and_comments_without_nesting_children() {
        let nodes = parse_nodes("<!-- note --><br><img src=\"a.png\"><p>ok</p>");
        assert_eq!(nodes.len(), 4);
        assert!(matches!(nodes[0], Node::Comment(_)));
        assert!(matches!(nodes[1], Node::Element { self_closing: true, .. }));
        assert!(matches!(nodes[2], Node::Element { self_closing: true, .. }));
    }

    #[test]
    fn skips_inline_script_and_style_bodies() {
        let nodes = parse_nodes("<script>const x = 1;</script><style>.a{}</style>");
        assert_eq!(nodes.len(), 2);
        if let Node::Element { children, .. } = &nodes[0] {
            assert!(matches!(&children[0], Node::Comment(c) if c.contains("<script>")));
        } else {
            panic!("expected script element");
        }
    }

    #[test]
    fn mutated_html_never_panics_seeded_lcg() {
        // Deterministic pseudo-random mutations of markup fragments; the
        // parser must always terminate without panicking.
        let fragments = [
            "<div>", "</div>", "<p class=\"x\">", "<br>", "<!--", "-->",
            "<script>", "</script>", "<a href='u'>", "text", "&amp;", "<",
            ">", "/", "=", "\"", "'", "<svg viewBox=\"0 0 1 1\">", "</svg>",
            "<input required>", "<!doctype html>", "{}", "\u{1f600}",
        ];
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for _ in 0..2000 {
            let mut input = String::new();
            for _ in 0..(next() % 40) {
                input.push_str(fragments[next() % fragments.len()]);
            }
            let nodes = parse_nodes(&input);
            assert!(nodes.len() <= input.len() + 1);
        }
    }

    #[test]
    fn bounds_deeply_nested_html_against_stack_overflow() {
        let open = "<div>".repeat(MAX_HTML_DEPTH + 40);
        let close = "</div>".repeat(MAX_HTML_DEPTH + 40);
        let nodes = parse_nodes(&format!("{open}deep{close}"));
        assert_eq!(nodes.len(), 1);
    }
}
