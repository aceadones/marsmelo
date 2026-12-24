//! Minimal server-sent-events parser: feed bytes, get `data:` payloads.

#[derive(Default)]
pub struct Parser {
    /// Bytes, not text: a network chunk may end in the middle of a letter ("é", "മ", an emoji).
    buf: Vec<u8>,
    data: Vec<String>,
}

impl Parser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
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

    /// The stream ended: whatever a server left without a closing blank line.
    pub fn finish(&mut self) -> Vec<String> {
        self.push(b"\n\n")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn letters_cut_in_half_by_the_network_arrive_whole() {
        let event = "data: {\"t\":\"café നന്ദി 🎉\"}\n\n".as_bytes();
        for cut in 1..event.len() {
            let mut p = super::Parser::default();
            let mut out = p.push(&event[..cut]);
            out.extend(p.push(&event[cut..]));
            assert_eq!(out, vec!["{\"t\":\"café നന്ദി 🎉\"}".to_string()], "cut at byte {cut}");
        }
    }

    #[test]
    fn a_stream_without_a_last_blank_line_keeps_its_last_event() {
        let mut p = super::Parser::default();
        assert!(p.push(b"data: last").is_empty());
        assert_eq!(p.finish(), vec!["last".to_string()]);
        assert!(p.finish().is_empty());
    }

    #[test]
    fn splits_events_across_chunks() {
        let mut p = super::Parser::default();
        assert!(p.push(b": OPENROUTER PROCESSING\n\ndata: {\"a\"").is_empty());
        let out = p.push(b":1}\n\ndata: [DONE]\n\n");
        assert_eq!(out, vec!["{\"a\":1}".to_string(), "[DONE]".to_string()]);
    }
}
