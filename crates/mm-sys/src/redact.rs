//! Keep secrets out of text that gets shown, logged or stored.
//!
//! [`redact`] cleans a piece of text (an error, a connector's stderr, a log line): anything that
//! looks like an API key, a bot token or a bearer header is replaced by `[hidden]`. It works on
//! shapes, so it also catches a key the app never saw.

const HIDDEN: &str = "[hidden]";

/// Prefixes of well-known key shapes, and the fewest characters after the prefix that make it a key.
const PREFIXES: &[(&str, usize)] = &[
    ("sk-", 16),
    ("sk_", 16),
    ("pk-", 16),
    ("rk-", 16),
    ("AIza", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghs_", 20),
    ("ghu_", 20),
    ("github_pat_", 20),
    ("xoxb-", 12),
    ("xoxp-", 12),
    ("xapp-", 12),
    ("AKIA", 12),
    ("ya29.", 20),
    ("eyJ", 30),
];

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | '/' | ':')
}

/// A bot token like `123456789:AAH...` (digits, a colon, 30+ token characters).
fn is_bot_token(w: &str) -> bool {
    match w.split_once(':') {
        Some((id, rest)) => id.len() >= 6 && id.chars().all(|c| c.is_ascii_digit()) && rest.len() >= 30 && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        None => false,
    }
}

fn looks_like_key(w: &str) -> bool {
    if is_bot_token(w) {
        return true;
    }
    PREFIXES.iter().any(|(p, n)| w.strip_prefix(p).is_some_and(|rest| rest.len() >= *n && rest.chars().all(is_key_char)))
}

/// A very long run of key characters with letters and digits mixed is a secret too (a 40+ character token).
fn looks_like_long_token(w: &str) -> bool {
    w.len() >= 40 && w.chars().all(is_key_char) && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_alphabetic())
}

/// Names whose value is a secret, as they appear in headers, query strings and JSON.
const NAMES: &[&str] = &[
    "authorization", "x-api-key", "api_key", "api-key", "apikey", "access_token", "access-token", "auth_token", "token", "secret", "password", "passwd", "bearer",
];

fn is_value_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '&' | ',' | ';' | ')' | '}' | ']' | '>' | '`')
}

/// Pass one: hide the value after a secret name (`api_key=...`, `"token":"..."`, `Authorization: Bearer ...`).
fn hide_named_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase(); // ASCII only: byte offsets stay the same
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let before_ok = i == 0 || !lower.as_bytes()[i - 1].is_ascii_alphanumeric();
        if before_ok {
            for name in NAMES {
                if !lower[i..].starts_with(name) {
                    continue;
                }
                let after = i + name.len();
                let mut j = after;
                let bytes = lower.as_bytes();
                // an optional closing quote, then `=` or `:`; `bearer` takes just spaces
                if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
                    j += 1;
                }
                let mut had_sep = *name == "bearer" && j < bytes.len() && bytes[j] == b' ';
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'=' | b':') {
                    had_sep = true;
                    j += 1;
                }
                if !had_sep {
                    continue;
                }
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'"' | b'\'') {
                    j += 1;
                }
                // a scheme word before the secret: `Bearer xyz`, `Basic xyz`
                let mut k = j;
                let rest = &lower[j..];
                for scheme in ["bearer ", "basic "] {
                    if rest.starts_with(scheme) {
                        k = j + scheme.len();
                    }
                }
                let vend = text[k..].find(is_value_end).map_or(text.len(), |n| k + n);
                if vend == k {
                    continue;
                }
                out.push_str(&text[i..k]);
                out.push_str(HIDDEN);
                i = vend;
                continue 'outer;
            }
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `text` with every key-like piece replaced by `[hidden]`.
///
/// Hides the value after `Bearer`, `Authorization:`, `api_key=`, `token=` and the like, and any word
/// shaped like a key (an `sk-` key, a Gemini or GitHub key, a bot token, a long mixed token).
pub fn redact(text: &str) -> String {
    let named = hide_named_values(text);
    let mut out = String::with_capacity(named.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            let core = word.trim_end_matches(['!', '.', ':', '?', '*']);
            if looks_like_key(core) || looks_like_long_token(core) {
                out.push_str(HIDDEN);
                out.push_str(&word[core.len()..]);
            } else {
                out.push_str(word);
            }
            word.clear();
        }
    };
    for c in named.chars() {
        if is_value_end(c) || matches!(c, '(' | '<' | '{' | '[' | '?' | '=') {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Replace the default panic message with one that has key-like text hidden, so a crash report
/// or a terminal scrollback never carries a key. The location is kept.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_string()
        };
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        eprintln!("marsmelo panicked at {at}: {}", redact(&msg));
    }));
}

/// Is this env var name one that holds a secret (so its value must never be echoed)?
pub fn is_secret_env_name(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "AUTH"].iter().any(|w| n.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_known_shapes_are_hidden() {
        for k in [
            "sk-or-v1-0123456789abcdef0123456789abcdef",
            "sk-proj-AbCdEfGhIjKlMnOpQrStUv",
            "AIzaSyD-0123456789abcdefghijklmnop",
            "ghp_0123456789abcdefghijABCDEFGHIJ",
            "github_pat_11ABCDEFG0123456789_abcdefghij",
            "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw",
        ] {
            let t = redact(&format!("request to host failed with key {k} (status 401)"));
            assert!(!t.contains(k), "{t}");
            assert!(t.contains("[hidden]") && t.contains("status 401"), "{t}");
        }
    }

    #[test]
    fn headers_and_assignments_are_hidden() {
        assert_eq!(redact("Authorization: Bearer abc.def"), "Authorization: Bearer [hidden]");
        assert_eq!(redact("header authorization: bearer s3cr3t-value here"), "header authorization: bearer [hidden] here");
        assert_eq!(redact("GET /v1?api_key=hunter2&x=1"), "GET /v1?api_key=[hidden]&x=1");
        assert_eq!(redact("token=abc123 done"), "token=[hidden] done");
        assert!(!redact(r#"{"api_key":"hunter2"}"#).contains("hunter2"));
    }

    #[test]
    fn long_mixed_tokens_are_hidden_but_plain_words_are_not() {
        let tok = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4";
        assert!(!redact(&format!("secret is {tok}!")).contains(tok));
        let plain = "Could not reach the server at api.example.com: connection refused. Try the skill-name check again.";
        assert_eq!(redact(plain), plain);
        assert_eq!(redact("/Users/me/Library/Application Support/Marsmelo/marsmelo.db"), "/Users/me/Library/Application Support/Marsmelo/marsmelo.db");
    }

    #[test]
    fn secret_env_names() {
        assert!(is_secret_env_name("GITHUB_PERSONAL_ACCESS_TOKEN") && is_secret_env_name("BRAVE_API_KEY"));
        assert!(!is_secret_env_name("HOME") && !is_secret_env_name("NODE_ENV"));
    }
}
