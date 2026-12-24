package com.marsmelo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ShortcutsTest {
    @Test fun alarms() {
        assertEquals(Shortcut.Alarm(6, 0), Shortcuts.parse("set an alarm for 6"))
        assertEquals(Shortcut.Alarm(18, 30), Shortcuts.parse("Hey MarsMelo, set an alarm for 6:30 pm please"))
        assertEquals(Shortcut.Alarm(7, 15), Shortcuts.parse("wake me up at 7:15 am"))
        assertEquals(Shortcut.Alarm(19, 0), Shortcuts.parse("Set an alarm for 7 p.m.")) // how speech is written down
        assertEquals(Shortcut.Alarm(0, 0), Shortcuts.parse("alarm at 12 am"))
    }

    @Test fun timers() {
        assertEquals(Shortcut.Timer(600), Shortcuts.parse("start a 10-minute timer"))
        assertEquals(Shortcut.Timer(600), Shortcuts.parse("set a timer for ten minutes"))
        assertEquals(Shortcut.Timer(30), Shortcuts.parse("bro set a 30 second timer"))
        assertEquals(Shortcut.Timer(7200), Shortcuts.parse("timer for 2 hours"))
        assertEquals(Shortcut.Timer(600), Shortcuts.parse("set a 10 minute timer"))
    }

    @Test fun apps_calls_and_links() {
        assertEquals(Shortcut.OpenApp("whatsapp"), Shortcuts.parse("open WhatsApp"))
        assertEquals(Shortcut.OpenApp("spotify"), Shortcuts.parse("yo can you open spotify for me"))
        assertEquals(Shortcut.OpenApp("google maps"), Shortcuts.parse("launch the google maps app"))
        assertEquals(Shortcut.Dial("+15551234567"), Shortcuts.parse("call +1 555 123 4567"))
        assertEquals(Shortcut.Web("https://youtube.com"), Shortcuts.parse("go to youtube.com"))
    }

    @Test fun not_shortcuts() {
        assertNull(Shortcuts.parse("open spotify and play my liked songs"))
        assertNull(Shortcuts.parse("reply to the last message from Sam"))
        assertNull(Shortcuts.parse("call mom"))
        assertNull(Shortcuts.parse("open the email from Sam about the budget for next quarter"))
    }

    @Test fun questions_talk_commands_do_not() {
        assertTrue(Talk.isQuestion("what can you see on my screen"))
        assertTrue(Talk.isQuestion("is spotify playing?"))
        assertTrue(Talk.isQuestion("can you tell me the time"))
        assertFalse(Talk.isQuestion("open claude"))
        assertFalse(Talk.isQuestion("can you open spotify"))
        assertFalse(Talk.isQuestion("play"))
    }
}
