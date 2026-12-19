package com.marsmelo.phone

import android.graphics.Rect

/** One element of the screen as the model sees it: [id] role "label" ="value" (flags). */
data class El(
    val id: Int,
    val role: String,
    val label: String,
    val value: String,
    val bounds: Rect,
    val clickable: Boolean,
    val editable: Boolean,
    val scrollable: Boolean,
    val checked: Boolean?,
    val enabled: Boolean,
    val password: Boolean,
    val focused: Boolean,
)

object Screen {
    const val MAX_ELEMENTS = 180

    fun role(cls: String?, clickable: Boolean, editable: Boolean): String {
        val c = cls?.substringAfterLast('.') ?: ""
        return when {
            editable || c.contains("EditText") -> "field"
            c.contains("Switch") -> "switch"
            c.contains("CheckBox") -> "checkbox"
            c.contains("RadioButton") -> "radio"
            c.contains("SeekBar") -> "slider"
            c.contains("Button") -> "button"
            c.contains("Image") -> if (clickable) "button" else "image"
            c.contains("Tab") -> "tab"
            clickable -> "button"
            else -> "text"
        }
    }

    fun line(e: El): String {
        val sb = StringBuilder("[${e.id}] ${e.role}")
        if (e.label.isNotEmpty()) sb.append(" \"").append(clip(e.label, 80)).append('"')
        if (e.password) sb.append(" =(password, hidden)")
        else if (e.value.isNotEmpty() && e.value != e.label) sb.append(" =\"").append(clip(e.value, 60)).append('"')
        val flags = buildList {
            if (e.checked == true) add("on")
            if (e.checked == false) add("off")
            if (e.scrollable) add("scrolls")
            if (e.focused) add("focused")
            if (!e.enabled) add("disabled")
        }
        if (flags.isNotEmpty()) sb.append(" (").append(flags.joinToString(", ")).append(')')
        return sb.toString()
    }

    fun text(app: String, pkg: String?, els: List<El>, keyboard: Boolean): String {
        val head = "App: $app" + (pkg?.let { " ($it)" } ?: "") + if (keyboard) " · keyboard is open" else ""
        if (els.isEmpty()) return "$head\n(no readable elements: the app may still be loading, or draws its own screen)"
        return head + "\n" + els.joinToString("\n") { line(it) }
    }

    /** The element a spoken name means: exact label, then starts-with, then contains. Ties go to the shorter label. */
    fun findLabel(els: List<El>, name: String): El? {
        val want = name.lowercase().trim()
        if (want.isEmpty()) return null
        fun score(e: El): Int {
            val l = e.label.lowercase().trim()
            val base = when {
                l == want -> 100
                l.startsWith(want) -> 80
                want.split(' ').all { l.contains(it) } -> 60
                else -> 0
            }
            return if (base == 0) 0 else base - if (e.clickable || e.editable) 0 else 15
        }
        return els.map { it to score(it) }.filter { it.second >= 45 }
            .sortedWith(compareByDescending<Pair<El, Int>> { it.second }.thenBy { it.first.label.length })
            .firstOrNull()?.first
    }

    private fun clip(s: String, n: Int) = s.replace('\n', ' ').let { if (it.length > n) it.take(n - 1) + "…" else it }
}
