package com.marsmelo

import android.content.Context

/** This-phone mode. The full build drives other apps; the Play build only has shortcuts. */
interface PhoneAgent {
    /** Whether this build can work inside other apps at all. */
    val available: Boolean
    /** Whether it is switched on (the Accessibility service is running). */
    fun ready(ctx: Context): Boolean
    /** Starts a task; progress and the end come through [listener]. */
    fun start(ctx: Context, task: String, byVoice: Boolean)
    fun stop()
    var listener: ((Update) -> Unit)?

    data class Update(val text: String, val running: Boolean)
}
