//! Minimal server-sent-events parser: feed bytes, get `data:` payloads.

#[derive(Default)]
pub struct Parser {
    buf: String,
    data: Vec<String>,
}

impl Parser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.push_str(&String::from_utf8_lossy(bytes));
        let mut out = Vec::new();
        while let Some(pos) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=pos).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(d) = line.strip_prefix("data:") {
                self.data.push(d.trim_start().to_string());
            }
            // Comments (": OPENROUTER PROCESSING") and other fields are ignored.
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn splits_events_across_chunks() {
        let mut p = super::Parser::default();
        assert!(p.push(b": OPENROUTER PROCESSING\n\ndata: {\"a\"").is_empty());
        let out = p.push(b":1}\n\ndata: [DONE]\n\n");
        assert_eq!(out, vec!["{\"a\":1}".to_string(), "[DONE]".to_string()]);
    }
}
