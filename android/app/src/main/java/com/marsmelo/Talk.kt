package com.marsmelo

/** MarsMelo is not a chatbot: commands run silently, only questions get a spoken answer. */
object Talk {
    private val FILLER = setOf("hey", "hi", "ok", "okay", "yo", "so", "bro", "dude", "marsmelo", "please", "um", "uh", "and", "also")
    private val ASK = setOf(
        "what", "what's", "whats", "who", "who's", "whose", "where", "where's", "when", "why", "how", "how's", "which",
        "is", "are", "am", "was", "were", "do", "does", "did", "have", "has", "should", "shall",
    )
    private val ASK_VERBS = setOf("see", "tell", "describe", "explain", "summarize", "summarise", "read", "list", "check", "know", "guess", "compare", "count", "hear", "find")

    fun isQuestion(task: String): Boolean {
        val t = task.trim()
        if (t.endsWith("?")) return true
        val w = t.lowercase().split(Regex("[^a-z0-9']+")).filter { it.isNotEmpty() }.dropWhile { it in FILLER }
        val first = w.firstOrNull() ?: return false
        if (first in ASK || first in ASK_VERBS) return true
        return first in setOf("can", "could", "would", "will") && w.getOrNull(1) == "you" && w.getOrNull(2) in ASK_VERBS
    }
}
