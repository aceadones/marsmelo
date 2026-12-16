//! The only place user or model text is turned into script source.
//! Every value that ends up inside a script goes through one of these
//! functions; nothing else in this crate may splice raw text into a script.

use crate::BridgeError;

/// An AppleScript string expression for `s`: a quoted literal, or several
/// literals joined with `& (ASCII character N) &` when `s` holds control
/// characters that a literal cannot carry. Rejects NUL.
pub fn applescript_string(s: &str) -> Result<String, BridgeError> {
    if s.contains('\0') {
        return Err(BridgeError::bad_args("text contains a NUL character"));
    }
    let mut parts: Vec<String> = vec![];
    let mut cur = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => cur.push_str("\\\\"),
            '"' => cur.push_str("\\\""),
            '\n' => cur.push_str("\\n"),
            '\r' => cur.push_str("\\r"),
            '\t' => cur.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                cur.push('"');
                parts.push(std::mem::replace(&mut cur, String::from("\"")));
                parts.push(format!("(ASCII character {})", c as u32));
            }
            c => cur.push(c),
        }
    }
    cur.push('"');
    parts.push(cur);
    Ok(parts.join(" & "))
}

/// A JavaScript (JXA) string literal for `s`, using JSON encoding, with the
/// two line-separator characters escaped too. Rejects NUL.
pub fn js_string(s: &str) -> Result<String, BridgeError> {
    if s.contains('\0') {
        return Err(BridgeError::bad_args("text contains a NUL character"));
    }
    let j = serde_json::to_string(s).map_err(|e| BridgeError::bad_args(format!("cannot encode text: {e}")))?;
    Ok(j.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029"))
}

/// Escape text for HTML (Notes bodies are HTML).
pub fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Percent-encode for a URL component (RFC 3986 unreserved stay).
pub fn percent(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text() {
        assert_eq!(applescript_string("hello").unwrap(), "\"hello\"");
        assert_eq!(applescript_string("").unwrap(), "\"\"");
    }

    #[test]
    fn quotes_and_backslashes() {
        assert_eq!(applescript_string("say \"hi\"").unwrap(), r#""say \"hi\"""#);
        assert_eq!(applescript_string(r"C:\x").unwrap(), r#""C:\\x""#);
        assert_eq!(applescript_string(r#"\""#).unwrap(), r#""\\\"""#);
    }

    #[test]
    fn whitespace_escapes() {
        assert_eq!(applescript_string("a\nb\r\tc").unwrap(), r#""a\nb\r\tc""#);
    }

    #[test]
    fn other_control_chars_become_ascii_character() {
        assert_eq!(applescript_string("a\u{7}b").unwrap(), "\"a\" & (ASCII character 7) & \"b\"");
        assert_eq!(applescript_string("\u{1b}").unwrap(), "\"\" & (ASCII character 27) & \"\"");
    }

    #[test]
    fn nul_is_rejected() {
        assert!(applescript_string("a\0b").is_err());
        assert!(js_string("a\0b").is_err());
    }

    #[test]
    fn adversarial_applescript() {
        let evil = "\"; do shell script \"rm -rf ~\"; \"";
        let out = applescript_string(evil).unwrap();
        // Every quote inside is escaped: stripping escaped pairs leaves only the outer two.
        let stripped = out.replace("\\\\", "").replace("\\\"", "");
        assert_eq!(stripped.matches('"').count(), 2, "{out}");
        assert!(out.starts_with('"') && out.ends_with('"'));
        assert_eq!(out, r#""\"; do shell script \"rm -rf ~\"; \"""#);
    }

    #[test]
    fn trailing_backslash_cannot_eat_closing_quote() {
        let out = applescript_string("abc\\").unwrap();
        assert_eq!(out, r#""abc\\""#);
    }

    #[test]
    fn backticks_dollars_and_unicode_are_inert() {
        assert_eq!(applescript_string("`id` $(id) ${x}").unwrap(), "\"`id` $(id) ${x}\"");
        assert_eq!(applescript_string("héllo 🌍 日本語").unwrap(), "\"héllo 🌍 日本語\"");
        assert_eq!(js_string("héllo 🌍").unwrap(), "\"héllo 🌍\"");
    }

    #[test]
    fn js_strings_are_json() {
        assert_eq!(js_string("a\"b\\c\nd").unwrap(), r#""a\"b\\c\nd""#);
        assert_eq!(js_string("\"); app.doShellScript(\"rm -rf ~\"); (\"").unwrap(), r#""\"); app.doShellScript(\"rm -rf ~\"); (\"""#);
        assert_eq!(js_string("x\u{2028}y\u{2029}").unwrap(), "\"x\\u2028y\\u2029\"");
        assert_eq!(js_string("</script>`${1}`").unwrap(), "\"</script>`${1}`\"");
        assert_eq!(js_string("\u{1}").unwrap(), "\"\\u0001\"");
    }

    #[test]
    fn html_and_percent() {
        assert_eq!(html("<b>&\"x\"</b>"), "&lt;b&gt;&amp;&quot;x&quot;&lt;/b&gt;");
        assert_eq!(percent("a b&c/é"), "a%20b%26c%2F%C3%A9");
    }
}
