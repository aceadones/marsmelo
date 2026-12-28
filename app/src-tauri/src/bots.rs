//! Bots: the commands behind the Bots page and the questions they ask through the Island. The work itself
//! is in `mm_core::bots`.

use mm_core::bots::{BotState, Worker};
use mm_core::events::{Control, Event};
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;

type R<T> = Result<T, String>;

/// Every change goes to the windows. A question or an ending also brings up the Island and a notification,
/// because the person is looking at something else.
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    app.state::<AppState>().rt.on_bots(Arc::new(move |e: Event| {
        let _ = handle.emit("mm", &e);
        let Event::Bot { bot } = &e else { return };
        let said = match bot.state {
            BotState::NeedsYou => format!("A bot needs you: {}", bot.ask.as_ref().map(|a| a.text.as_str()).unwrap_or(&bot.task)),
            BotState::Done => format!("Bot done: {}", bot.line),
            BotState::Failed => format!("A bot could not finish: {}", bot.line),
            _ => return,
        };
        crate::island::show(&handle);
        crate::notify(&handle, false, crate::short(&said, 110));
    }));
}

#[tauri::command]
pub fn bots_list(st: State<'_, AppState>) -> Value {
    json!(st.rt.bots())
}

#[tauri::command]
pub async fn bot_start(st: State<'_, AppState>, task: String, worker: Worker, folder: Option<String>) -> R<Value> {
    let folder = folder.unwrap_or_default();
    if !folder.trim().is_empty() && !std::path::Path::new(&mm_core::bots::home_path(&folder)).is_dir() {
        return Err("That folder does not exist.".into());
    }
    st.rt.start_bot(&task, worker, &folder).map(|b| json!(b)).map_err(|e| format!("{e:#}"))
}

/// Stop one bot, or all of them.
#[tauri::command]
pub fn bot_stop(st: State<'_, AppState>, id: Option<u32>) -> usize {
    st.rt.stop_bots(id)
}

/// `answer` is `{type: "answer", text}`, `{type: "approve", id}` or `{type: "cancel", id}`.
#[tauri::command]
pub fn bot_answer(st: State<'_, AppState>, id: u32, answer: Control) -> bool {
    st.rt.answer_bot(id, answer)
}

/// Take finished bots off the page.
#[tauri::command]
pub fn bot_clear(st: State<'_, AppState>, id: Option<u32>) {
    st.rt.clear_bots(id);
}

/// "in the background, check my mail", said or typed while another task runs: a bot starts at once.
pub fn take(app: &AppHandle, text: &str) -> bool {
    let Some(job) = mm_core::bots::asked(text) else { return false };
    app.state::<AppState>().rt.start_bot(&job, Worker::Apps, "").is_ok()
}
