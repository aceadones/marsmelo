package com.marsmelo

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.AlarmClock

/** Things the phone does itself through ordinary Android intents, with no model and no special access. */
sealed class Shortcut {
    data class Alarm(val hour: Int, val minute: Int) : Shortcut()
    data class Timer(val seconds: Int) : Shortcut()
    data class OpenApp(val name: String) : Shortcut()
    data class Dial(val number: String) : Shortcut()
    data class Web(val url: String) : Shortcut()
}

object Shortcuts {
    private val FRONT = listOf(
        "hey marsmelo", "hey there", "hey", "hi", "yo", "ok", "okay", "so", "marsmelo", "bro", "dude", "please",
        "can you please", "could you please", "can you", "could you", "would you", "will you", "i want you to", "i need you to",
        "go ahead and", "just", "quickly",
    )
    private val BACK = listOf("please", "for me", "bro", "dude", "thanks", "thank you", "now", "right now", "quickly")

    private val NUMBERS = mapOf(
        "a" to 1, "an" to 1, "one" to 1, "two" to 2, "three" to 3, "four" to 4, "five" to 5, "six" to 6, "seven" to 7,
        "eight" to 8, "nine" to 9, "ten" to 10, "eleven" to 11, "twelve" to 12, "fifteen" to 15, "twenty" to 20,
        "thirty" to 30, "forty" to 40, "forty-five" to 45, "fifty" to 50, "sixty" to 60, "ninety" to 90,
    )

    /** Lower case, no punctuation at the ends, polite and casual words trimmed. */
    fun clean(text: String): String {
        var t = text.lowercase().trim().trim('.', '!', '?', ',').replace(Regex("\\s+"), " ")
        var again = true
        while (again) {
            again = false
            for (f in FRONT) if (t == f || t.startsWith("$f ") || t.startsWith("$f, ")) { t = t.removePrefix(f).trimStart(' ', ','); again = true }
            for (b in BACK) if (t.endsWith(" $b") || t.endsWith(", $b")) { t = t.removeSuffix(b).trimEnd(' ', ','); again = true }
        }
        return t
    }

    private fun num(w: String): Int? = w.toIntOrNull() ?: NUMBERS[w]

    fun parse(text: String): Shortcut? {
        val t = clean(text)
        if (t.isEmpty() || Regex("\\b(and|then|after that)\\b").containsMatchIn(t)) return null
        alarm(t)?.let { return it }
        timer(t)?.let { return it }
        Regex("^(?:call|dial|ring) ([+0-9][0-9 ()-]{2,})$").find(t)?.let { return Shortcut.Dial(it.groupValues[1].filter { c -> c.isDigit() || c == '+' }) }
        Regex("^(?:go to|open|visit) ((?:https?://)?[a-z0-9-]+(?:\\.[a-z0-9-]+)*\\.[a-z]{2,}(?:/\\S*)?)$").find(t)?.let {
            val u = it.groupValues[1]
            return Shortcut.Web(if (u.startsWith("http")) u else "https://$u")
        }
        Regex("^(?:open|launch|start|run|fire up|pull up) (?:the |my |up )?(.+?)(?: app)?$").find(t)?.let {
            val name = it.groupValues[1].trim()
            if (name.split(' ').size <= 4 && !name.contains("timer") && !name.contains("alarm")) return Shortcut.OpenApp(name)
        }
        return null
    }

    private fun alarm(t: String): Shortcut? {
        val m = Regex("^(?:set |make |create |add )?(?:an |a |my )?(?:alarm|wake me up|wake me)(?: up)? (?:for|at|to) (\\w+)(?::(\\d{2}))? ?(am|pm|a\\.m\\.?|p\\.m\\.?|in the morning|in the evening|tonight)?$").find(t)
            ?: Regex("^(?:wake me up|wake me) at (\\w+)(?::(\\d{2}))? ?(am|pm|a\\.m\\.?|p\\.m\\.?|in the morning|in the evening)?$").find(t)
            ?: return null
        var h = num(m.groupValues[1]) ?: return null
        val min = m.groupValues[2].toIntOrNull() ?: 0
        val ap = m.groupValues[3]
        if (h > 23 || min > 59) return null
        if ((ap.startsWith("p") || ap.contains("evening") || ap == "tonight") && h < 12) h += 12
        if ((ap.startsWith("a") || ap.contains("morning")) && h == 12) h = 0
        return Shortcut.Alarm(h, min)
    }

    private fun timer(t: String): Shortcut? {
        val unit = "(seconds?|secs?|minutes?|mins?|hours?|hrs?)"
        val m = Regex("^(?:set |start |make |create )?(?:a |an )?(\\w+)[ -]$unit timer$").find(t)
            ?: Regex("^(?:set |start |make |create )?(?:a |an )?timer (?:for )?(\\w+) $unit$").find(t)
            ?: return null
        val n = num(m.groupValues[1]) ?: return null
        val u = m.groupValues[2]
        val s = when {
            u.startsWith("h") -> n * 3600
            u.startsWith("m") -> n * 60
            else -> n
        }
        return if (s in 1..86_400) Shortcut.Timer(s) else null
    }

    /** Finds a launchable app by the name people say: exact label first, then starts-with, then contains. */
    fun findApp(ctx: Context, name: String): Pair<String, Intent>? {
        val pm = ctx.packageManager
        val q = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val apps = if (android.os.Build.VERSION.SDK_INT >= 33) pm.queryIntentActivities(q, PackageManager.ResolveInfoFlags.of(0)) else @Suppress("DEPRECATION") pm.queryIntentActivities(q, 0)
        val want = norm(name)
        if (want.isEmpty()) return null
        val labelled = apps.map { it to norm(it.loadLabel(pm).toString()) }
        val hit = labelled.firstOrNull { it.second == want }
            ?: labelled.firstOrNull { it.second.startsWith(want) || want.startsWith(it.second) && it.second.length >= 4 }
            ?: labelled.firstOrNull { it.second.contains(want) && want.length >= 4 }
            ?: return null
        val info = hit.first.activityInfo
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            .setClassName(info.packageName, info.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
        return hit.first.loadLabel(pm).toString() to intent
    }

    private fun norm(s: String) = s.lowercase().replace(Regex("[^a-z0-9]"), "")

    /** Runs a shortcut. Returns a short line for the screen, or null when it could not run here. */
    fun run(ctx: Context, s: Shortcut): String? {
        fun go(i: Intent): Boolean = try { ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); true } catch (e: Exception) { android.util.Log.w("MarsMelo", "shortcut failed: $s", e); false }
        return when (s) {
            is Shortcut.Alarm -> if (go(Intent(AlarmClock.ACTION_SET_ALARM).putExtra(AlarmClock.EXTRA_HOUR, s.hour).putExtra(AlarmClock.EXTRA_MINUTES, s.minute).putExtra(AlarmClock.EXTRA_SKIP_UI, true)))
                "Alarm set for %d:%02d.".format(s.hour, s.minute) else null
            is Shortcut.Timer -> if (go(Intent(AlarmClock.ACTION_SET_TIMER).putExtra(AlarmClock.EXTRA_LENGTH, s.seconds).putExtra(AlarmClock.EXTRA_SKIP_UI, true)))
                "Timer started." else null
            is Shortcut.Dial -> if (go(Intent(Intent.ACTION_DIAL, Uri.parse("tel:" + s.number)))) "Dialling." else null
            is Shortcut.Web -> if (go(Intent(Intent.ACTION_VIEW, Uri.parse(s.url)))) "Opened." else null
            is Shortcut.OpenApp -> findApp(ctx, s.name)?.let { (label, i) -> if (go(i)) "Opened $label." else null }
        }
    }
}
