//! mm-live: live voice sessions. One WebSocket carries the person's voice and screen frames to a
//! real-time model; the model answers with speech and function calls. Provider-neutral: an
//! [`Adapter`] translates for one service ([`GeminiAdapter`], [`OpenAiAdapter`],
//! [`OpenRouterAdapter`]) and [`session::run`] drives any of them.
//!
//! This crate knows nothing about the Mac agent. What a function call does is decided by a
//! [`ToolHost`] the app provides (mm-core maps it onto the normal agent tools and safety gates).

pub mod adapter;
#[cfg(feature = "audio")]
pub mod audio;
pub mod echo;
pub mod gemini;
pub mod openai;
pub mod openrouter;
pub mod quiet;
pub mod resample;
pub mod session;
pub mod types;

pub use adapter::Adapter;
pub use gemini::GeminiAdapter;
pub use openai::OpenAiAdapter;
pub use openrouter::OpenRouterAdapter;
pub use session::{AudioSink, FrameSource, SessionParts, ToolHost, run};
pub use types::*;

/// Build the adapter for a provider.
pub fn adapter_for(kind: ProviderKind, key: &str, model: Option<&str>) -> Box<dyn Adapter> {
    match kind {
        ProviderKind::Gemini => Box::new(GeminiAdapter::new(key)),
        ProviderKind::OpenAi => Box::new(OpenAiAdapter::new(key, model)),
        ProviderKind::OpenRouter => Box::new(OpenRouterAdapter::new(key, model)),
    }
}
