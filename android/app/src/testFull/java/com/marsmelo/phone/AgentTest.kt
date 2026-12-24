package com.marsmelo.phone

import android.graphics.Rect
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentTest {
    private fun el(id: Int, label: String, clickable: Boolean = true) =
        El(id, "button", label, "", Rect(), clickable, false, false, null, true, false, false)

    private class Fake(val screens: MutableList<List<El>>) : Device {
        val log = mutableListOf<String>()
        var spoken = mutableListOf<String>()
        var cancel = false
        override suspend fun snapshot(): Snap {
            val e = if (screens.size > 1) screens.removeAt(0) else screens[0]
            return Snap(Screen.text("Test", "t", e, false), e, "t", null)
        }
        override suspend fun press(id: Int?, name: String?) = "ok".also { log += "press ${id ?: name}" }
        override suspend fun type(id: Int?, text: String, enter: Boolean) = "ok".also { log += "type $text" }
        override suspend fun scroll(direction: String, id: Int?) = "ok".also { log += "scroll $direction" }
        override suspend fun key(name: String) = "ok".also { log += "key $name" }
        override suspend fun openApp(name: String) = "opened".also { log += "open $name" }
        override suspend fun openUrl(url: String) = "ok"
        override suspend fun countdown(verb: String, label: String) = !cancel.also { log += "countdown $verb" }
        override fun status(text: String) {}
        override fun speak(text: String) { spoken += text }
    }

    private fun call(name: String, args: String) = JSONObject().put("id", "c" + name).put("type", "function")
        .put("function", JSONObject().put("name", name).put("arguments", args))

    private fun reply(vararg calls: JSONObject) = JSONObject().put("role", "assistant").put("tool_calls", JSONArray(calls.toList()))

    @Test fun ids_go_stale_after_the_screen_changes_but_names_do_not() = runBlocking {
        val dev = Fake(mutableListOf(listOf(el(1, "Spotify")), listOf(el(1, "Liked Songs"))))
        val replies = mutableListOf(
            reply(call("open_app", "{\"name\":\"Spotify\"}"), call("press", "{\"id\":4}"), call("press", "{\"name\":\"Liked Songs\"}")),
            reply(call("done", "{\"summary\":\"Opened Liked Songs\"}")),
        )
        val out = Agent(dev, { _, _ -> replies.removeAt(0) }, "open spotify and go to liked songs", false).run()
        assertEquals(End.Done, out.end)
        assertEquals(listOf("open Spotify", "press Liked Songs"), dev.log)
        assertTrue("commands are silent", dev.spoken.isEmpty())
    }

    @Test fun a_risky_tap_waits_and_can_be_cancelled() = runBlocking {
        val dev = Fake(mutableListOf(listOf(el(1, "Send")))).apply { cancel = true }
        val replies = mutableListOf(reply(call("press", "{\"id\":1}")))
        val out = Agent(dev, { _, _ -> replies.removeAt(0) }, "send it", false).run()
        assertEquals(End.Stopped, out.end)
        assertEquals(listOf("countdown Sending"), dev.log)
    }

    @Test fun enter_beside_a_send_button_waits_like_the_button() = runBlocking {
        val dev = Fake(mutableListOf(listOf(el(1, "Message", false), el(2, "Send")))).apply { cancel = true }
        val replies = mutableListOf(reply(call("type", "{\"id\":1,\"text\":\"on my way\",\"enter\":true}")))
        val out = Agent(dev, { _, _ -> replies.removeAt(0) }, "tell Sam I'm on my way", false).run()
        assertEquals(End.Stopped, out.end)
        assertEquals(listOf("countdown Sending"), dev.log)

        // A search box has no Send button: no wait.
        val dev2 = Fake(mutableListOf(listOf(el(1, "Search", false))))
        val r2 = mutableListOf(reply(call("type", "{\"text\":\"cats\",\"enter\":true}")), reply(call("done", "{\"summary\":\"x\"}")))
        Agent(dev2, { _, _ -> r2.removeAt(0) }, "search cats", false).run()
        assertEquals(listOf("type cats"), dev2.log)
    }

    @Test fun stop_in_the_middle_of_a_step_ends_the_task() = runBlocking {
        val dev = object : Device by Fake(mutableListOf(listOf(el(1, "Next")))) {
            override suspend fun press(id: Int?, name: String?): String { kotlinx.coroutines.awaitCancellation() }
        }
        var asked = 0
        val job = launch { Agent(dev, { _, _ -> asked++; reply(call("press", "{\"id\":1}"), call("wait", "{\"ms\":100}")) }, "go", false).run() }
        kotlinx.coroutines.delay(50)
        job.cancel(); job.join()
        assertTrue(job.isCancelled)
        assertEquals(1, asked)
    }

    @Test fun only_questions_are_spoken() = runBlocking {
        val dev = Fake(mutableListOf(listOf(el(1, "Inbox"))))
        val replies = mutableListOf(reply(call("say", "{\"text\":\"You have Gmail open with 3 unread.\"}"), call("done", "{\"summary\":\"answered\"}")))
        val out = Agent(dev, { _, _ -> replies.removeAt(0) }, "what's on my screen", true).run()
        assertEquals(End.Answered, out.end)
        assertEquals(listOf("You have Gmail open with 3 unread."), dev.spoken)

        val dev2 = Fake(mutableListOf(listOf(el(1, "Inbox"))))
        val r2 = mutableListOf(reply(call("say", "{\"text\":\"I opened it.\"}"), call("done", "{\"summary\":\"ok\"}")))
        Agent(dev2, { _, _ -> r2.removeAt(0) }, "open gmail", false).run()
        assertTrue(dev2.spoken.isEmpty())
    }

    @Test fun each_request_carries_one_screen() = runBlocking {
        val dev = Fake(mutableListOf(listOf(el(1, "A")), listOf(el(1, "B")), listOf(el(1, "C"))))
        val seen = mutableListOf<JSONArray>()
        val replies = mutableListOf(reply(call("press", "{\"id\":1}")), reply(call("press", "{\"id\":1}")), reply(call("done", "{\"summary\":\"x\"}")))
        Agent(dev, { m, _ -> seen += m; replies.removeAt(0) }, "go", false).run()
        val last = seen.last()
        var screens = 0
        for (i in 0 until last.length()) if (last.getJSONObject(i).optString("content").startsWith("Screen now:")) screens++
        assertEquals(1, screens)
    }

    @Test fun safety_rules() {
        assertEquals("Sending", Safety.risky("Send"))
        assertEquals("Deleting", Safety.risky("Delete chat"))
        assertNull(Safety.risky("Liked Songs"))
        assertTrue(Safety.saysMore("Delete all", "all"))
        assertTrue(!Safety.saysMore("Delete all", "delete all") && !Safety.saysMore("Liked Songs", "liked"))
        assertNull(Safety.risky("Sent from my phone and a long line of text that is clearly a message body"))
        assertTrue(Safety.blocked("com.google.android.packageinstaller", false, "x")!!.contains("installer"))
        assertTrue(Safety.blocked("com.whatsapp", true, "x")!!.contains("locked"))
        assertNull(Safety.blocked("com.whatsapp", false, "x"))
    }

    @Test fun spoken_names_find_the_element() {
        val els = listOf(el(1, "Liked Songs"), el(2, "Liked Songs and more playlists"), el(3, "Home"))
        assertEquals(1, Screen.findLabel(els, "liked songs")!!.id)
        assertEquals(3, Screen.findLabel(els, "home")!!.id)
        assertNull(Screen.findLabel(els, "settings"))
    }
}
