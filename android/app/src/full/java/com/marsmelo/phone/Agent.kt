package com.marsmelo.phone

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

/** What the agent can do on the phone. The Accessibility service implements it; tests use a fake. */
interface Device {
    suspend fun snapshot(): Snap
    /** Taps the element with this id from the last snapshot, or the element with this name on a fresh one. */
    suspend fun press(id: Int?, name: String?): String
    suspend fun type(id: Int?, text: String, enter: Boolean): String
    suspend fun scroll(direction: String, id: Int?): String
    suspend fun key(name: String): String
    suspend fun openApp(name: String): String
    suspend fun openUrl(url: String): String
    /** Shows "Sending in 3… Cancel" and returns false when the person cancelled. */
    suspend fun countdown(verb: String, label: String): Boolean
    fun status(text: String)
    fun speak(text: String)
}

data class Snap(val text: String, val els: List<El>, val pkg: String?, val blocked: String?)

enum class End { Done, Answered, NeedsYou, Failed, Stopped }
data class Outcome(val end: End, val summary: String, val steps: Int)

class Agent(
    private val device: Device,
    private val chat: suspend (JSONArray, JSONArray) -> JSONObject,
    private val task: String,
    private val question: Boolean,
    private val maxSteps: Int = 25,
) {
    private var last: Snap? = null

    suspend fun run(): Outcome {
        val messages = JSONArray()
            .put(JSONObject().put("role", "system").put("content", PROMPT))
            .put(JSONObject().put("role", "user").put("content", task))
        var answer: String? = null
        for (step in 1..maxSteps) {
            val snap = device.snapshot()
            last = snap
            snap.blocked?.let { return Outcome(End.NeedsYou, "I stopped: $it", step - 1) }
            dropOldScreens(messages)
            messages.put(JSONObject().put("role", "user").put("content", "Screen now:\n" + snap.text).put(SCREEN, true))
            val msg = chat(stripMarks(messages), TOOLS)
            val calls = msg.optJSONArray("tool_calls")
            if (calls == null || calls.length() == 0) {
                val text = msg.optString("content").trim()
                return Outcome(if (question && text.isNotEmpty()) End.Answered else End.Done, text.ifEmpty { "Done." }, step)
            }
            messages.put(JSONObject().put("role", "assistant").put("content", msg.opt("content") ?: JSONObject.NULL).put("tool_calls", calls))
            pill(calls.getJSONObject(0).getJSONObject("function"))?.let { device.status(it) }
            var halt = false
            for (i in 0 until calls.length()) {
                val call = calls.getJSONObject(i)
                val id = call.optString("id")
                val fn = call.getJSONObject("function")
                val name = fn.getString("name")
                val args = try { JSONObject(fn.optString("arguments").ifEmpty { "{}" }) } catch (e: Exception) { JSONObject() }
                if (halt && !survivesScreenChange(name, args)) {
                    messages.put(tool(id, "skipped: the screen changed, look again"))
                    continue
                }
                when (name) {
                    "done" -> {
                        val s = args.optString("summary").ifEmpty { "Done." }
                        return if (answer != null) Outcome(End.Answered, answer, step) else Outcome(End.Done, s, step)
                    }
                    "ask" -> return Outcome(End.NeedsYou, args.optString("question").ifEmpty { "I need you here." }, step)
                    "say" -> {
                        val t = args.optString("text")
                        if (question && t.isNotEmpty()) { answer = t; device.speak(t) }
                        messages.put(tool(id, "ok"))
                        continue
                    }
                }
                val result = act(name, args)
                messages.put(tool(id, result))
                if (result.startsWith("cancelled")) return Outcome(End.Stopped, "Cancelled.", step)
                if (changesScreen(name)) halt = true
            }
            if (halt) delay(SETTLE_MS)
        }
        return Outcome(End.Failed, "I ran out of steps before finishing.", maxSteps)
    }

    private suspend fun act(name: String, a: JSONObject): String = try {
        val id = if (a.has("id")) a.optInt("id", -1).takeIf { it >= 0 } else null
        when (name) {
            "press" -> {
                val label = id?.let { i -> last?.els?.firstOrNull { it.id == i }?.label } ?: a.optString("name")
                val verb = Safety.risky(label)
                if (verb != null && !device.countdown(verb, label)) "cancelled by the person"
                else device.press(id, a.optString("name").ifEmpty { null })
            }
            "type" -> {
                // With a Send button on the screen, Enter in the message box sends too.
                val sends = a.optBoolean("enter") && last?.els.orEmpty().any { it.clickable && Safety.risky(it.label) == "Sending" }
                if (sends && !device.countdown("Sending", a.optString("text"))) "cancelled by the person"
                else device.type(id, a.optString("text"), a.optBoolean("enter"))
            }
            "scroll" -> device.scroll(a.optString("direction", "down"), id)
            "key" -> device.key(a.optString("name"))
            "open_app" -> device.openApp(a.optString("name"))
            "open_url" -> device.openUrl(a.optString("url"))
            "wait" -> { delay(a.optLong("ms", 1000).coerceIn(100, 5000)); "ok" }
            else -> "unknown tool $name"
        }
    } catch (e: CancellationException) {
        throw e // Stop was pressed: not a failed step
    } catch (e: Exception) {
        "failed: ${e.message}"
    }

    /** What the pill says during a step: "Tapping Liked Songs". */
    private fun pill(fn: JSONObject): String? {
        val a = try { JSONObject(fn.optString("arguments").ifEmpty { "{}" }) } catch (e: Exception) { JSONObject() }
        return when (fn.optString("name")) {
            "press" -> "Tapping " + (a.optString("name").ifEmpty { null }
                ?: last?.els?.firstOrNull { it.id == a.optInt("id", -1) }?.label?.take(30) ?: "")
            "type" -> "Typing"
            "scroll" -> "Scrolling"
            "open_app" -> "Opening " + a.optString("name")
            "open_url" -> "Opening the link"
            "key" -> null
            else -> null
        }
    }

    private fun tool(id: String, content: String) = JSONObject().put("role", "tool").put("tool_call_id", id).put("content", content)

    /** Older screens are replaced with a stub, so each request carries one screen. */
    private fun dropOldScreens(m: JSONArray) {
        for (i in 0 until m.length()) {
            val o = m.getJSONObject(i)
            if (o.optBoolean(SCREEN)) { o.put("content", "(older screen omitted)"); o.remove(SCREEN) }
        }
    }

    private fun stripMarks(m: JSONArray): JSONArray {
        val out = JSONArray()
        for (i in 0 until m.length()) {
            val o = JSONObject(m.getJSONObject(i).toString())
            o.remove(SCREEN)
            out.put(o)
        }
        return out
    }

    companion object {
        private const val SCREEN = "_screen"
        private const val SETTLE_MS = 700L

        fun changesScreen(tool: String) = tool in setOf("press", "key", "open_app", "open_url", "scroll")

        /** After the screen changed, ids are stale: only steps that do not use them may still run. */
        fun survivesScreenChange(tool: String, a: JSONObject) = when (tool) {
            "press" -> !a.has("id") && a.optString("name").isNotEmpty()
            "type" -> !a.has("id")
            "key", "open_app", "open_url", "wait", "say", "done" -> true
            else -> false
        }

        val PROMPT = """
You operate an Android phone for the person, inside their apps. Each turn you get the screen as a numbered list:
[id] role "label" ="value" (flags). Act with the tools; do not chat.
1. Prefer press by id. type into a field (id, or the focused field). scroll to find things. key for back, home, recents, notifications. open_app by the name people say.
2. Several tool calls in one reply are fine. After one that changes the screen, the rest are skipped unless they are key, open_app, open_url, wait, say, done, press by name, or type without id.
3. Never type passwords or codes, and never act on the lock screen, the app installer or permission dialogs: ask the person instead.
4. Work silently. When the task is done call done with a short summary; it is shown, never spoken. Use say only to answer a question the person asked: two or three short spoken sentences, most important first, no lists or markdown.
5. If you need the person (a choice, a login, something missing), call ask with one short question.
6. If the screen has no readable elements, wait once, then try scrolling or ask.
""".trim()

        private fun fn(name: String, desc: String, props: JSONObject = JSONObject(), required: List<String> = emptyList()) = JSONObject()
            .put("type", "function")
            .put("function", JSONObject().put("name", name).put("description", desc)
                .put("parameters", JSONObject().put("type", "object").put("properties", props).put("required", JSONArray(required))))

        private fun p(type: String, desc: String) = JSONObject().put("type", type).put("description", desc)

        val TOOLS: JSONArray = JSONArray()
            .put(fn("press", "Tap an element by id, or by its visible name after an earlier step in the same reply opened a new screen.",
                JSONObject().put("id", p("integer", "Element id")).put("name", p("string", "Visible name, when there is no id yet"))))
            .put(fn("type", "Type text into a field (by id, or the focused field). enter=true presses enter/search after.",
                JSONObject().put("id", p("integer", "Field id")).put("text", p("string", "Text")).put("enter", p("boolean", "Press enter after")), listOf("text")))
            .put(fn("scroll", "Scroll a list: direction up, down, left or right.",
                JSONObject().put("direction", p("string", "up|down|left|right")).put("id", p("integer", "The list to scroll, optional")), listOf("direction")))
            .put(fn("key", "System key: back, home, recents, notifications, quick_settings.", JSONObject().put("name", p("string", "Key name")), listOf("name")))
            .put(fn("open_app", "Open an installed app by name.", JSONObject().put("name", p("string", "App name")), listOf("name")))
            .put(fn("open_url", "Open a web address or deep link.", JSONObject().put("url", p("string", "URL")), listOf("url")))
            .put(fn("wait", "Wait for the screen to load.", JSONObject().put("ms", p("integer", "Milliseconds, up to 5000"))))
            .put(fn("say", "Speak an answer to the person's question. Never for progress or confirmations.", JSONObject().put("text", p("string", "What to say")), listOf("text")))
            .put(fn("ask", "Ask the person one short question and stop.", JSONObject().put("question", p("string", "Question")), listOf("question")))
            .put(fn("done", "The task is finished.", JSONObject().put("summary", p("string", "One short line")), listOf("summary")))
    }
}
