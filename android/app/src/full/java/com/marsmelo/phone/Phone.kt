package com.marsmelo.phone

import android.content.ComponentName
import android.content.Context
import android.provider.Settings
import com.marsmelo.MainActivity
import com.marsmelo.PhoneAgent
import com.marsmelo.Secrets
import com.marsmelo.Talk
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlin.coroutines.cancellation.CancellationException

/** This-phone mode in the full build. */
object Phone : PhoneAgent {
    override val available = true
    override var listener: ((PhoneAgent.Update) -> Unit)? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var job: Job? = null

    override fun ready(ctx: Context): Boolean {
        if (AgentService.instance != null) return true
        val on = Settings.Secure.getString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES) ?: return false
        return on.split(':').any { ComponentName.unflattenFromString(it) == ComponentName(ctx, AgentService::class.java) }
    }

    override fun start(ctx: Context, task: String, byVoice: Boolean) {
        val svc = AgentService.instance ?: run { tell("Turn on the phone agent in Accessibility first.", false); return }
        val s = Secrets(ctx)
        val model = Model(s.get("base_url", MainActivity.DEFAULT_BASE), s.apiKey, s.get("model", MainActivity.DEFAULT_MODEL))
        val question = Talk.isQuestion(task)
        val before = job
        before?.cancel()
        job = scope.launch {
            before?.join() // its "Stopped." comes first, not over this task's Stop button
            svc.status("Working…")
            tell("Working…", true)
            val out = try {
                Agent(svc, { m, t -> model.chat(m, t) }, task, question).run()
            } catch (e: CancellationException) {
                Outcome(End.Stopped, "Stopped.", 0)
            } catch (e: Exception) {
                Outcome(End.Failed, e.message ?: "Something went wrong.", 0)
            }
            val line = when (out.end) {
                End.Done -> "Done."
                End.Stopped -> "Stopped."
                else -> out.summary
            }
            svc.finished(line)
            // Quiet: commands end silently. Questions were answered already; a question back or a failure is said only when you spoke.
            if (byVoice && (out.end == End.NeedsYou || out.end == End.Failed)) svc.speak(out.summary)
            tell(if (out.end == End.Done) out.summary else line, false)
        }
    }

    override fun stop() {
        job?.cancel()
        job = null
    }

    private fun tell(text: String, running: Boolean) { listener?.invoke(PhoneAgent.Update(text, running)) }
}
