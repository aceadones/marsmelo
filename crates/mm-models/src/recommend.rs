//! Which model should Marsmelo use with this key?
//!
//! Everything that changes over time lives in the three tables at the top of this
//! file (`PREFS`, `PRICES`, `NOT_CHAT`). A preference is a pattern on the model id,
//! never a hard-coded id: a model that disappears from a provider's live list is
//! simply skipped and the next preference wins.

use crate::connect::{ModelEntry, ProviderKind};
use serde::Serialize;

/// A typical Marsmelo task (measured in docs/SPEED.md): about 8,000 tokens in, 300 out.
pub const TASK_INPUT_TOKENS: f64 = 8_000.0;
pub const TASK_OUTPUT_TOKENS: f64 = 300.0;
/// "Steady use" for the hourly estimate.
pub const TASKS_PER_HOUR: f64 = 60.0;

/// One preference: the first model in the live list whose id contains every
/// `all` word and none of the `not` words. Listed best first.
pub struct Pref {
    pub all: &'static [&'static str],
    pub not: &'static [&'static str],
    /// Shown next to the pick.
    pub why: &'static str,
    /// Shown as a warning (slow models etc.). Such a model is only picked when nothing else matches.
    pub warn: Option<&'static str>,
}

const fn p(all: &'static [&'static str], not: &'static [&'static str], why: &'static str) -> Pref {
    Pref { all, not, why, warn: None }
}

/// Ids that are not chat models, never recommended (they stay in the list).
pub const NOT_CHAT: &[&str] =
    &["embed", "whisper", "tts", "dall-e", "moderation", "rerank", "image", "audio", "realtime", "transcribe", "guard", "-live"];

/// Per provider, best first. Edit here when models change.
pub fn prefs(kind: ProviderKind) -> &'static [Pref] {
    match kind {
        ProviderKind::OpenRouter => OPENROUTER,
        ProviderKind::DeepSeek => DEEPSEEK,
        ProviderKind::OpenAi => OPENAI,
        ProviderKind::Gemini => GEMINI,
        ProviderKind::Anthropic => ANTHROPIC,
        ProviderKind::Ollama | ProviderKind::LmStudio => &[],
        ProviderKind::Custom => CUSTOM,
    }
}

const OPENROUTER: &[Pref] = &[
    p(&["deepseek", "v4", "flash"], &["free"], "Fast and cheap with good tool calling"),
    p(&["deepseek/deepseek-chat"], &["free"], "Fast and cheap with good tool calling"),
    p(&["gemma-4"], &["free"], "Very cheap, quick, handles tools"),
    p(&["gemini", "flash"], &["free", "lite"], "Quick Google model with good tool calling"),
    p(&["qwen3.5"], &["free", "coder"], "Cheap and quick with tools"),
    p(&["claude", "haiku"], &[], "Anthropic's fast model, reliable tool calling"),
    p(&["gpt", "mini"], &["free"], "OpenAI's small, quick model"),
    p(&["gemini", "flash", "lite"], &["free"], "Cheapest Google option"),
];

const DEEPSEEK: &[Pref] = &[
    p(&["deepseek-chat"], &[], "The fast one: answers right away"),
    p(&["deepseek-v4", "flash"], &[], "Fast and cheap"),
    Pref {
        all: &["deepseek-reasoner"],
        not: &[],
        why: "Thinks before every step",
        warn: Some("Too slow for step-by-step control: it reasons for many seconds on every step. Use deepseek-chat."),
    },
];

const OPENAI: &[Pref] = &[
    p(&["gpt-6.1-terra"], &["audio", "search"], "Fast, made for screen work, cheap while its cache is warm"),
    p(&["gpt-6-luna"], &["audio", "search"], "OpenAI's cheapest, for simple jobs"),
    p(&["gpt-6.2-sol"], &["audio", "search"], "Stronger and steadier, costs more"),
    p(&["gpt-5", "mini"], &["audio", "search"], "Small, quick, good tool calling"),
    p(&["gpt-4.1-mini"], &[], "Small, quick, good tool calling"),
    p(&["gpt-4o-mini"], &["audio", "search"], "Small, quick, good tool calling"),
    p(&["mini"], &["audio", "search"], "A small, quick OpenAI model"),
    p(&["nano"], &[], "The smallest, cheapest OpenAI model"),
];

const GEMINI: &[Pref] = &[
    p(&["flash"], &["lite", "thinking", "tts", "live", "image", "audio"], "Quick and cheap with good tool calling"),
    p(&["flash", "lite"], &["image", "tts"], "The cheapest Gemini"),
    p(&["flash"], &["tts", "live", "image", "audio"], "Quick Gemini"),
];

const ANTHROPIC: &[Pref] = &[p(&["haiku"], &[], "Anthropic's fast model")];

/// Unknown endpoint: look for the usual "small and quick" names.
const CUSTOM: &[Pref] = &[
    p(&["flash"], &["lite", "thinking"], "Looks like a fast model"),
    p(&["chat"], &["reasoner", "r1"], "Looks like a fast chat model"),
    p(&["mini"], &[], "Looks like a small, quick model"),
    p(&["haiku"], &[], "Looks like a fast model"),
];

/// Approximate list prices (USD per million tokens) for providers whose model list has none.
/// First match wins, so list specific names before general ones. Always shown as approximate.
pub const PRICES: &[(&[&str], f64, f64)] = &[
    (&["deepseek-chat"], 0.28, 0.42),
    (&["deepseek-reasoner"], 0.28, 0.42),
    (&["deepseek-v4", "flash"], 0.28, 0.42),
    (&["gpt-6.1-terra"], 1.00, 5.00),
    (&["gpt-6-luna"], 0.10, 0.50),
    (&["gpt-6.2-sol"], 2.00, 10.00),
    (&["gpt-5", "nano"], 0.05, 0.40),
    (&["gpt-5", "mini"], 0.25, 2.00),
    (&["gpt-4.1-nano"], 0.10, 0.40),
    (&["gpt-4.1-mini"], 0.40, 1.60),
    (&["gpt-4o-mini"], 0.15, 0.60),
    (&["gemini", "flash", "lite"], 0.10, 0.40),
    (&["gemini-2.5-flash"], 0.30, 2.50),
    (&["gemini-2.0-flash"], 0.10, 0.40),
    (&["gemini-3", "flash"], 0.30, 2.50),
];

/// Built-in approximate price for a model id, if known.
pub fn approx_price(id: &str) -> Option<(f64, f64)> {
    let id = id.to_lowercase();
    PRICES.iter().find(|(words, _, _)| words.iter().all(|w| id.contains(w))).map(|(_, i, o)| (*i, *o))
}

// ------------------------------------------------------------------ cost

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Estimate {
    pub per_task: f64,
    pub per_hour: f64,
    pub free: bool,
    /// True when the price itself is a built-in guess, or unknown.
    pub approx: bool,
    pub known: bool,
    /// Ready to show: "≈ $0.003 per task · ≈ $0.2 per hour of steady use (60 tasks)".
    pub label: String,
}

/// "0.003", "0.2", "1.5": enough digits to be useful, no trailing zeros.
pub fn fmt_usd(x: f64) -> String {
    let s = if x >= 10.0 {
        format!("{x:.0}")
    } else if x >= 0.1 {
        format!("{x:.2}")
    } else if x >= 0.01 {
        format!("{x:.3}")
    } else {
        format!("{x:.4}")
    };
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s.is_empty() { "0".into() } else { s }
}

/// Cost of one typical task and of an hour of steady use. `None` prices mean "unknown".
pub fn estimate(price_in: Option<f64>, price_out: Option<f64>, approx: bool, free: bool) -> Estimate {
    if free {
        return Estimate { per_task: 0.0, per_hour: 0.0, free: true, approx: false, known: true, label: "Free (runs on this Mac)".into() };
    }
    let (Some(i), Some(o)) = (price_in, price_out) else {
        return Estimate { per_task: 0.0, per_hour: 0.0, free: false, approx: true, known: false, label: "Price unknown".into() };
    };
    let per_task = i * TASK_INPUT_TOKENS / 1e6 + o * TASK_OUTPUT_TOKENS / 1e6;
    let per_hour = per_task * TASKS_PER_HOUR;
    let label = if per_task == 0.0 {
        "Free".to_string()
    } else {
        format!(
            "≈ ${} per task · ≈ ${} per hour of steady use ({} tasks){}",
            fmt_usd(per_task),
            fmt_usd(per_hour),
            TASKS_PER_HOUR as u32,
            if approx { " · approx. price" } else { "" }
        )
    };
    Estimate { per_task, per_hour, free: per_task == 0.0, approx, known: true, label }
}

pub fn estimate_for(m: &ModelEntry) -> Estimate {
    estimate(m.price_in, m.price_out, m.price_approx, m.free)
}

// ------------------------------------------------------------------ ranking

#[derive(Clone, Debug, Serialize)]
pub struct Pick {
    pub id: String,
    /// 1 = best.
    pub rank: usize,
    pub why: String,
    pub warning: Option<String>,
    /// Slow models (warning set) are never speed-tested or preferred.
    pub slow: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Recommendation {
    pub picks: Vec<Pick>,
    /// What Marsmelo will use: the configured model if the key can use it, else the top pick.
    pub selected: Option<String>,
    /// Set when the configured model is not in the list and was swapped.
    pub notice: Option<String>,
}

fn matches(pref: &Pref, id: &str) -> bool {
    let id = id.to_lowercase();
    pref.all.iter().all(|w| id.contains(w)) && !pref.not.iter().any(|w| id.contains(w))
}

fn usable(m: &ModelEntry) -> bool {
    let id = m.id.to_lowercase();
    m.tools != Some(false) && !NOT_CHAT.iter().any(|w| id.contains(w))
}

/// Cheapest first (unknown prices last), then the greatest id, which is usually the newest.
fn best_of(mut cands: Vec<&ModelEntry>) -> Option<&ModelEntry> {
    cands.sort_by(|a, b| {
        let pa = a.price_in.unwrap_or(f64::MAX) + a.price_out.unwrap_or(0.0);
        let pb = b.price_in.unwrap_or(f64::MAX) + b.price_out.unwrap_or(0.0);
        pa.total_cmp(&pb).then_with(|| b.id.cmp(&a.id))
    });
    cands.into_iter().next()
}

/// Parameter count in billions from names like `llama3.1:70b` or `qwen3-coder-30b-a3b`.
pub fn size_billions(id: &str) -> Option<f64> {
    let id = id.to_lowercase();
    let b = id.as_bytes();
    let mut best: Option<f64> = None;
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'-' || b[i - 1] == b':' || b[i - 1] == b'_') {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                j += 1;
            }
            if j < b.len()
                && b[j] == b'b'
                && (j + 1 == b.len() || !b[j + 1].is_ascii_alphabetic())
                && let Ok(n) = id[i..j].parse::<f64>()
            {
                best = Some(best.map_or(n, |x: f64| x.max(n)));
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    best
}

/// Local models that Ollama / LM Studio serve with working tool calling, by name.
const LOCAL_TOOL_FAMILIES: &[&str] =
    &["llama3.1", "llama3.2", "llama3.3", "llama-3.1", "llama-3.2", "llama-3.3", "qwen2.5", "qwen3", "mistral", "mixtral", "gpt-oss", "command-r", "hermes", "granite3", "granite4", "firefunction", "devstral", "magistral", "smollm3", "gemma-4", "gemma4"];

/// Whether a local model name looks like one that can call tools.
pub fn local_tools_likely(id: &str) -> bool {
    let id = id.to_lowercase();
    !NOT_CHAT.iter().any(|w| id.contains(w)) && LOCAL_TOOL_FAMILIES.iter().any(|f| id.contains(f))
}

fn local_picks(models: &[ModelEntry], kind: ProviderKind) -> Vec<Pick> {
    let mut cands: Vec<&ModelEntry> = models.iter().filter(|m| usable(m) && local_tools_likely(&m.id)).collect();
    // Biggest first; unknown sizes last.
    cands.sort_by(|a, b| size_billions(&b.id).unwrap_or(-1.0).total_cmp(&size_billions(&a.id).unwrap_or(-1.0)).then_with(|| a.id.cmp(&b.id)));
    let who = if kind == ProviderKind::LmStudio { "LM Studio" } else { "Ollama" };
    cands
        .into_iter()
        .take(3)
        .enumerate()
        .map(|(i, m)| Pick {
            id: m.id.clone(),
            rank: i + 1,
            why: if i == 0 { "The biggest installed model that can use tools".into() } else { "Another installed model that can use tools".into() },
            warning: Some(format!(
                "Local models are slower than cloud ones: expect several seconds per step, more for big models. Make sure {who} has the model loaded."
            )),
            slow: false,
        })
        .collect()
}

/// Rank the models of a key. `configured` is the model currently saved in Settings.
pub fn recommend(kind: ProviderKind, models: &[ModelEntry], configured: Option<&str>) -> Recommendation {
    let mut picks: Vec<Pick> = Vec::new();
    if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) {
        picks = local_picks(models, kind);
    } else {
        for pref in prefs(kind) {
            let found = best_of(models.iter().filter(|m| usable(m) && matches(pref, &m.id) && !picks.iter().any(|p| p.id == m.id)).collect());
            if let Some(m) = found {
                picks.push(Pick {
                    id: m.id.clone(),
                    rank: picks.len() + 1,
                    why: pref.why.into(),
                    warning: pref.warn.map(Into::into),
                    slow: pref.warn.is_some(),
                });
            }
        }
        if picks.is_empty() {
            // Nothing we know by name: cheapest model that can use tools.
            let pool: Vec<&ModelEntry> = models.iter().filter(|m| usable(m)).collect();
            if let Some(m) = best_of(pool) {
                picks.push(Pick {
                    id: m.id.clone(),
                    rank: 1,
                    why: "No familiar model names here: the cheapest one that should handle tools".into(),
                    warning: Some("Not tested with Marsmelo. Run the speed test to check it.".into()),
                    slow: false,
                });
            }
        }
        // Slow models go last whatever their preference position.
        picks.sort_by_key(|p| p.slow);
        for (i, p) in picks.iter_mut().enumerate() {
            p.rank = i + 1;
        }
    }
    let top = picks.first().map(|p| p.id.clone());
    let (selected, notice) = match configured.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if models.iter().any(|m| m.id == c) => (Some(c.to_string()), None),
        Some(c) => match &top {
            Some(t) => (Some(t.clone()), Some(format!("Your saved model \"{c}\" is not available with this key, so I picked \"{t}\" for you."))),
            None => (None, Some(format!("Your saved model \"{c}\" is not available with this key and I found no good replacement."))),
        },
        None => (top, None),
    };
    Recommendation { picks, selected, notice }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, pin: f64, pout: f64, tools: Option<bool>) -> ModelEntry {
        ModelEntry {
            id: id.into(),
            name: id.into(),
            context: None,
            price_in: Some(pin),
            price_out: Some(pout),
            price_approx: false,
            tools,
            free: pin == 0.0 && pout == 0.0,
        }
    }

    #[test]
    fn cost_math() {
        // DeepSeek-ish: 8000 * 0.28/M + 300 * 0.42/M = 0.00224 + 0.000126
        let e = estimate(Some(0.28), Some(0.42), true, false);
        assert!((e.per_task - 0.002366).abs() < 1e-9);
        assert!((e.per_hour - 0.14196).abs() < 1e-9);
        assert!(e.label.contains("≈ $0.0024 per task") && e.label.contains("$0.14 per hour") && e.label.contains("approx"), "{}", e.label);
        assert_eq!(estimate(None, None, false, true).label, "Free (runs on this Mac)");
        assert!(!estimate(None, None, false, false).known);
        assert_eq!(fmt_usd(0.2), "0.2");
        assert_eq!(fmt_usd(0.0030), "0.003");
        assert_eq!(fmt_usd(12.4), "12");
    }

    #[test]
    fn openrouter_prefers_fast_cheap_tool_models_that_exist() {
        let list = vec![
            m("anthropic/claude-opus-9", 15.0, 75.0, Some(true)),
            m("openai/gpt-9-mini", 0.3, 1.2, Some(true)),
            m("google/gemini-3-flash", 0.3, 2.5, Some(true)),
            m("deepseek/deepseek-v4.2-flash", 0.1, 0.3, Some(false)), // no tools: skipped
            m("deepseek/deepseek-v5-flash:free", 0.0, 0.0, Some(true)), // free tier: skipped
        ];
        let r = recommend(ProviderKind::OpenRouter, &list, None);
        assert_eq!(r.picks[0].id, "google/gemini-3-flash");
        assert_eq!(r.picks[1].id, "openai/gpt-9-mini");
        assert!(r.picks.iter().all(|p| p.id != "anthropic/claude-opus-9"));
        // When the DeepSeek model is there with tools, it wins.
        let mut list2 = list.clone();
        list2.push(m("deepseek/deepseek-v4.1-flash-1214", 0.14, 0.28, Some(true)));
        assert_eq!(recommend(ProviderKind::OpenRouter, &list2, None).picks[0].id, "deepseek/deepseek-v4.1-flash-1214");
    }

    #[test]
    fn deepseek_chat_beats_reasoner_and_reasoner_warns() {
        let list = vec![m("deepseek-reasoner", 0.28, 0.42, None), m("deepseek-chat", 0.28, 0.42, None)];
        let r = recommend(ProviderKind::DeepSeek, &list, None);
        assert_eq!(r.picks[0].id, "deepseek-chat");
        assert_eq!(r.picks[1].id, "deepseek-reasoner");
        assert!(r.picks[1].warning.as_deref().unwrap().contains("too slow") || r.picks[1].warning.as_deref().unwrap().contains("Too slow"));
        // Reasoner only: still offered, with the warning.
        let only = recommend(ProviderKind::DeepSeek, &list[..1], None);
        assert_eq!(only.picks[0].id, "deepseek-reasoner");
        assert!(only.picks[0].slow);
    }

    #[test]
    fn openai_mini_gemini_flash_and_ollama_biggest() {
        let oa = vec![m("gpt-9", 5.0, 15.0, None), m("gpt-4o-mini", 0.15, 0.6, None), m("text-embedding-3-small", 0.02, 0.0, None)];
        assert_eq!(recommend(ProviderKind::OpenAi, &oa, None).picks[0].id, "gpt-4o-mini");
        // With Terra on the account it comes first, then Luna.
        let oa2 = vec![m("gpt-6.2-sol", 2.0, 10.0, None), m("gpt-6-luna", 0.1, 0.5, None), m("gpt-6.1-terra", 1.0, 5.0, None), m("gpt-live-1.1", 0.0, 0.0, None), m("gpt-realtime-2.1", 0.0, 0.0, None)];
        let r = recommend(ProviderKind::OpenAi, &oa2, None);
        assert_eq!(r.picks[0].id, "gpt-6.1-terra");
        assert!(r.picks.iter().all(|p| !p.id.contains("live") && !p.id.contains("realtime")));
        let ge = vec![m("gemini-2.5-pro", 1.0, 10.0, None), m("gemini-2.5-flash", 0.3, 2.5, None), m("gemini-2.5-flash-lite", 0.1, 0.4, None)];
        let r = recommend(ProviderKind::Gemini, &ge, None);
        assert_eq!(r.picks[0].id, "gemini-2.5-flash");
        let ol = vec![m("llama3.2:3b", 0.0, 0.0, None), m("qwen3:32b", 0.0, 0.0, None), m("llama3.1:8b", 0.0, 0.0, None), m("nomic-embed-text", 0.0, 0.0, None), m("gemma3:27b", 0.0, 0.0, None)];
        let r = recommend(ProviderKind::Ollama, &ol, None);
        assert_eq!(r.picks[0].id, "qwen3:32b");
        assert!(r.picks[0].warning.as_deref().unwrap().contains("slower"));
        assert!(r.picks.iter().all(|p| p.id != "gemma3:27b" && p.id != "nomic-embed-text"));
        assert_eq!(size_billions("qwen3-coder-30b-a3b"), Some(30.0));
        assert_eq!(size_billions("llama3.1:70b"), Some(70.0));
        assert_eq!(size_billions("gpt-4o-mini"), None);
    }

    #[test]
    fn missing_configured_model_is_replaced_and_explained() {
        let list = vec![m("deepseek-chat", 0.28, 0.42, None)];
        let r = recommend(ProviderKind::DeepSeek, &list, Some("deepseek/deepseek-v4.1-flash-1214"));
        assert_eq!(r.selected.as_deref(), Some("deepseek-chat"));
        assert!(r.notice.as_deref().unwrap().contains("not available with this key"));
        // A configured model that the key can use is kept.
        let keep = recommend(ProviderKind::DeepSeek, &list, Some("deepseek-chat"));
        assert_eq!((keep.selected.as_deref(), keep.notice), (Some("deepseek-chat"), None));
    }

    #[test]
    fn unknown_names_fall_back_to_cheapest_tool_model() {
        let list = vec![m("zeta-big", 3.0, 9.0, Some(true)), m("zeta-small", 0.2, 0.4, Some(true))];
        let r = recommend(ProviderKind::Custom, &list, None);
        assert_eq!(r.picks[0].id, "zeta-small");
        assert!(r.picks[0].warning.is_some());
    }

    #[test]
    fn approx_prices_known_for_deepseek() {
        assert_eq!(approx_price("deepseek-chat"), Some((0.28, 0.42)));
        assert_eq!(approx_price("gemini-2.5-flash-lite"), Some((0.10, 0.40)));
        assert_eq!(approx_price("mystery"), None);
    }
}
