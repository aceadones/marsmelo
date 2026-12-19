package com.marsmelo.phone

import android.content.Context
import com.marsmelo.PhoneAgent

/** The Play build has no phone agent: Google Play does not allow AI agents that drive other apps. */
object Phone : PhoneAgent {
    override val available = false
    override fun ready(ctx: Context) = false
    override fun start(ctx: Context, task: String, byVoice: Boolean) {}
    override fun stop() {}
    override var listener: ((PhoneAgent.Update) -> Unit)? = null
}
