//! Finding something on screen from a screenshot, when the Accessibility tree
//! has nothing (canvases, games, web images). Uses a decision model's `box`
//! question (fractions of the image), falling back to a GUI grounding model.

use crate::Runtime;
use crate::desktop::Desktop;
use anyhow::{Result, anyhow, bail};
use mm_models::{Brain, ChatRequest, Message, OpenAiCompat};
use serde_json::{Value, json};

pub async fn locate(rt: &Runtime, desktop: &dyn Desktop, description: &str) -> Result<(f64, f64)> {
    // A model running on this Mac can do it too: the screenshot never leaves the Mac.
    let settings = rt.settings();
    if settings.provider == "openai-compatible" && crate::privacy::is_local_url(&settings.base_url) {
        return locate_local(rt, &settings, desktop, description).await;
    }
    let key = rt.api_key_for("openrouter.ai").ok_or_else(|| anyhow!("finding things in screenshots needs an OpenRouter key, or a vision model running on this Mac (Settings, Local models)"))?;
    let (data_url, rect, (pw, ph)) = desktop.screenshot()?;
    // A screenshot leaves the Mac here: log it, and refuse it when Local only is on.
    rt.guard_request("OpenRouter", "openrouter.ai", &rt.settings().locator_model, data_url.len(), &["text", "screenshot"])?;
    let client = OpenAiCompat::openrouter(key);
    let settings = rt.settings();

    // 1) Decision model with a bounding-box question.
    let state = json!([format!("Screenshot of the person's screen. Target: {description}"),
                       {"type": "image_url", "image_url": {"url": data_url}}]);
    let q = json!({"target": {"type": "box", "instructions": format!("Locate the {description} in the screenshot.")}});
    if let Ok((answers, _)) = client.decide(&settings.locator_model, state, q).await
        && let Some((x0, y0, x1, y1)) = parse_box(&answers["target"]) {
            return Ok((rect.x + (x0 + x1) / 2.0 * rect.w, rect.y + (y0 + y1) / 2.0 * rect.h));
        }

    // 2) GUI grounding model returning a point.
    let req = ChatRequest {
        model: settings.grounder_model.clone(),
        messages: vec![Message::user_with_image(
            format!("Output only the click point for: {description}. Answer as (x,y) in pixels of this image."),
            data_url,
        )],
        tools: vec![],
        max_tokens: 60,
        temperature: 0.0,
        no_reasoning: true,
    };
    let r = client.chat(req, &|_| {}).await?;
    point_on_screen(&r.text, rect, (pw, ph))
}

/// Read a model's "(x,y)" answer and turn it into a point on the screen.
fn point_on_screen(reply: &str, rect: mm_ax::Rect, (pw, ph): (u32, u32)) -> Result<(f64, f64)> {
    let (px, py) = parse_point(reply).ok_or_else(|| anyhow!("the model gave no point ({})", reply.trim()))?;
    // Some models answer in 0..1000 space, others in image pixels.
    let (fx, fy) = if px <= 1.0 && py <= 1.0 {
        (px, py)
    } else if px > pw as f64 * 1.05 || py > ph as f64 * 1.05 {
        (px / 1000.0, py / 1000.0)
    } else {
        (px / pw as f64, py / ph as f64)
    };
    if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
        bail!("point outside the screenshot");
    }
    Ok((rect.x + fx * rect.w, rect.y + fy * rect.h))
}

/// Find something with the vision model that is already running on this Mac (Ollama, LM Studio...).
async fn locate_local(rt: &Runtime, settings: &crate::Settings, desktop: &dyn Desktop, description: &str) -> Result<(f64, f64)> {
    use mm_models::local::{Basis, ServerKind, inspect, pull_for};
    let model = settings.brain_model.clone();
    // Ask the server whether this model can see pictures, before sending one.
    if let Ok(server) = inspect(ServerKind::Other, &settings.base_url).await
        && let Some(m) = server.models.iter().find(|m| m.id == model)
        && !m.vision
        && m.basis == Basis::Server
    {
        let pull = pull_for(server.kind, mm_models::local::mac_ram_gb());
        bail!(
            "The model \"{model}\" cannot look at pictures, so it cannot find things that are not in the screen list. Pick a vision model in Settings, Local models, for example {} (run: {}).",
            pull.model,
            pull.command
        );
    }
    let (data_url, rect, (pw, ph)) = desktop.screenshot()?;
    let host = crate::rules::host_of(&settings.base_url).unwrap_or_default();
    rt.guard_request(settings.endpoint_label(), &host, &model, data_url.len(), &["text", "screenshot"])?;
    let client = OpenAiCompat::new(&settings.base_url, "", settings.endpoint_label());
    let req = ChatRequest {
        model,
        messages: vec![Message::user_with_image(format!("Output only the click point for: {description}. Answer as (x,y) in pixels of this image."), data_url)],
        tools: vec![],
        max_tokens: 80,
        temperature: 0.0,
        no_reasoning: true,
    };
    let r = client.chat(req, &|_| {}).await?;
    point_on_screen(&r.text, rect, (pw, ph))
}

/// Accepts {"box":{"x0","y0","x1","y1"}} / {"box":[x0,y0,x1,y1]} / {"x_min",...} / {"left","top","right","bottom"}.
pub fn parse_box(v: &Value) -> Option<(f64, f64, f64, f64)> {
    let b = v.get("box").or_else(|| v.get("bbox")).unwrap_or(v);
    if let Some(a) = b.as_array()
        && a.len() == 4 {
            let n: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            if n.len() == 4 {
                return Some((n[0], n[1], n[2], n[3]));
            }
        }
    for keys in [["x0", "y0", "x1", "y1"], ["x_min", "y_min", "x_max", "y_max"], ["left", "top", "right", "bottom"], ["xmin", "ymin", "xmax", "ymax"]] {
        let n: Vec<f64> = keys.iter().filter_map(|k| b[*k].as_f64()).collect();
        if n.len() == 4 {
            return Some((n[0], n[1], n[2], n[3]));
        }
    }
    if let (Some(x), Some(y), Some(w), Some(h)) = (b["x"].as_f64(), b["y"].as_f64(), b["width"].as_f64(), b["height"].as_f64()) {
        return Some((x, y, x + w, y + h));
    }
    None
}

/// First "(x, y)" or "x,y" pair of numbers in a reply.
pub fn parse_point(s: &str) -> Option<(f64, f64)> {
    let nums: Vec<f64> = s
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|p| !p.is_empty() && *p != ".")
        .filter_map(|p| p.parse().ok())
        .collect();
    (nums.len() >= 2).then(|| (nums[0], nums[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_point_in_any_scale_lands_on_the_screen() {
        let rect = mm_ax::Rect { x: 100.0, y: 50.0, w: 1000.0, h: 500.0 };
        // Image pixels (2000 x 1000 screenshot of a 1000 x 500 pt window).
        assert_eq!(point_on_screen("(1000, 500)", rect, (2000, 1000)).unwrap(), (600.0, 300.0));
        // A 0..1000 answer for a smaller image.
        assert_eq!(point_on_screen("(900, 100)", rect, (800, 600)).unwrap(), (1000.0, 100.0));
        assert!(point_on_screen("no idea", rect, (2000, 1000)).is_err());
    }

    #[test]
    fn boxes_and_points() {
        assert_eq!(parse_box(&json!({"box": {"x0": 0.1, "y0": 0.2, "x1": 0.3, "y1": 0.4}})), Some((0.1, 0.2, 0.3, 0.4)));
        assert_eq!(parse_box(&json!({"box": [0.1, 0.2, 0.3, 0.4]})), Some((0.1, 0.2, 0.3, 0.4)));
        assert_eq!(parse_point("click(start_box='(512,300)')"), Some((512.0, 300.0)));
        assert_eq!(parse_point("nothing"), None);
    }
}
