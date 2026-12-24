package com.marsmelo.phone

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.speech.tts.TextToSpeech
import android.view.Gravity
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.widget.LinearLayout
import android.widget.TextView
import com.marsmelo.MainActivity
import com.marsmelo.R
import com.marsmelo.Shortcuts
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.resume

/**
 * The phone side of MarsMelo: reads the front app as a numbered list and taps, types and scrolls.
 * It does nothing on its own; it only acts while a task the person gave is running.
 */
class AgentService : AccessibilityService(), Device {
    private var nodes: Map<Int, AccessibilityNodeInfo> = emptyMap()
    private var els: List<El> = emptyList()
    private var pill: LinearLayout? = null
    private var pillText: TextView? = null
    private var pillButton: TextView? = null
    private var cancelCountdown: CompletableDeferred<Boolean>? = null
    private var tts: TextToSpeech? = null
    private val stopReceiver = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) { Phone.stop() }
    }

    override fun onServiceConnected() {
        instance = this
        tts = TextToSpeech(this) {}
        val f = IntentFilter(ACTION_STOP)
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(stopReceiver, f, RECEIVER_NOT_EXPORTED) else @Suppress("UnspecifiedRegisterReceiverFlag") registerReceiver(stopReceiver, f)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {}
    override fun onInterrupt() {}

    override fun onDestroy() {
        instance = null
        Phone.stop()
        try { unregisterReceiver(stopReceiver) } catch (_: Exception) {}
        tts?.shutdown()
        hidePill()
        super.onDestroy()
    }

    // ------------------------------------------------------------------ reading the screen

    override suspend fun snapshot(): Snap = withContext(Dispatchers.Main) {
        val root = rootInActiveWindow
        val pkg = root?.packageName?.toString()
        val locked = (getSystemService(KEYGUARD_SERVICE) as KeyguardManager).isKeyguardLocked
        val blocked = Safety.blocked(pkg, locked, packageName)
        val keyboard = windows.any { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
        val out = mutableListOf<El>()
        val map = HashMap<Int, AccessibilityNodeInfo>()
        if (root != null && blocked == null) walk(root, out, map, 0)
        nodes = map
        els = out
        val app = (if (pkg?.contains("launcher") == true) "Home screen" else null)
            ?: pkg?.let { appLabel(it) }?.takeIf { it != pkg }
            ?: windows.firstOrNull { it.isActive }?.title?.toString()?.takeIf { it.isNotBlank() }
            ?: pkg ?: "unknown"
        Snap(Screen.text(app, pkg, out, keyboard), out, pkg, blocked)
    }

    private fun walk(n: AccessibilityNodeInfo, out: MutableList<El>, map: HashMap<Int, AccessibilityNodeInfo>, depth: Int, absorbed: Boolean = false) {
        if (out.size >= Screen.MAX_ELEMENTS || depth > 40 || !n.isVisibleToUser) return
        val text = n.text?.toString()?.trim().orEmpty()
        val desc = n.contentDescription?.toString()?.trim().orEmpty()
        val hint = n.hintText?.toString()?.trim().orEmpty()
        val editable = n.isEditable
        val interactive = n.isClickable || editable || n.isScrollable || n.isCheckable
        // Text inside a row that is already listed as one tappable item is part of its label.
        if (absorbed && !interactive) {
            for (i in 0 until n.childCount) n.getChild(i)?.let { walk(it, out, map, depth + 1, true) }
            return
        }
        var label = when {
            editable -> desc.ifEmpty { hint }.ifEmpty { n.viewIdResourceName?.substringAfterLast('/')?.replace('_', ' ').orEmpty() }
            else -> text.ifEmpty { desc }
        }
        // A tappable row with no text of its own ("Internet · AndroidWifi") is named by the text inside it.
        val row = n.isClickable && !editable && label.isEmpty()
        if (row) label = innerText(n).joinToString(" · ").take(100)
        val value = if (editable && !n.isPassword) text.takeIf { it != hint }.orEmpty() else ""
        if (label.isNotEmpty() || editable || n.isScrollable) {
            val r = Rect().also { n.getBoundsInScreen(it) }
            if (r.width() > 0 && r.height() > 0) {
                val id = out.size + 1
                out += El(
                    id = id,
                    role = Screen.role(n.className?.toString(), n.isClickable, editable),
                    label = label,
                    value = value,
                    bounds = r,
                    clickable = n.isClickable,
                    editable = editable,
                    scrollable = n.isScrollable,
                    checked = if (n.isCheckable) n.isChecked else null,
                    enabled = n.isEnabled,
                    password = n.isPassword,
                    focused = n.isFocused,
                )
                map[id] = n
            }
        }
        for (i in 0 until n.childCount) n.getChild(i)?.let { walk(it, out, map, depth + 1, absorbed || (row && label.isNotEmpty())) }
    }

    /** The first few texts inside a node, for naming a row. Stops at nested tappable items. */
    private fun innerText(n: AccessibilityNodeInfo, acc: MutableList<String> = mutableListOf(), depth: Int = 0): List<String> {
        if (acc.size >= 3 || depth > 6) return acc
        for (i in 0 until n.childCount) {
            val c = n.getChild(i) ?: continue
            if (!c.isVisibleToUser || c.isClickable || c.isEditable) continue
            val t = c.text?.toString()?.trim().orEmpty().ifEmpty { c.contentDescription?.toString()?.trim().orEmpty() }
            if (t.isNotEmpty() && t !in acc) acc += t
            innerText(c, acc, depth + 1)
            if (acc.size >= 3) break
        }
        return acc
    }

    private fun appLabel(pkg: String): String = try {
        packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
    } catch (e: Exception) { pkg }

    // ------------------------------------------------------------------ acting

    override suspend fun press(id: Int?, name: String?): String {
        val target: El = when {
            id != null -> els.firstOrNull { it.id == id } ?: return "no element [$id] on this screen"
            !name.isNullOrBlank() -> {
                // The screen just changed: wait for the named element to appear.
                var hit: El? = null
                val until = System.currentTimeMillis() + 2500
                while (hit == null && System.currentTimeMillis() < until) {
                    hit = Screen.findLabel(snapshot().els, name)
                    if (hit == null) delay(150)
                }
                hit ?: return "no \"$name\" on screen"
                if (Safety.saysMore(hit.label, name)) return "that is \"${hit.label}\": look again and press it by id"
                hit
            }
            else -> return "press needs an id or a name"
        }
        return withContext(Dispatchers.Main) {
            var n: AccessibilityNodeInfo? = nodes[target.id]
            while (n != null && !n.isClickable) n = n.parent
            if (n?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true) "ok" else {
                if (tap(target.bounds.exactCenterX(), target.bounds.exactCenterY())) "ok (tapped)" else "the tap did not go through"
            }
        }
    }

    override suspend fun type(id: Int?, text: String, enter: Boolean): String = withContext(Dispatchers.Main) {
        var n: AccessibilityNodeInfo? = id?.let { nodes[it] } ?: rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
        if (n == null) return@withContext "no field to type into: press one first"
        if (n.isPassword) return@withContext "that is a password field; the person types it"
        if (!n.isEditable) {
            n.performAction(AccessibilityNodeInfo.ACTION_CLICK)
            delay(250)
            n = rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: n
        }
        val args = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
        if (!n!!.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) return@withContext "could not type there"
        if (enter && Build.VERSION.SDK_INT >= 30) {
            n.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
        }
        "ok"
    }

    override suspend fun scroll(direction: String, id: Int?): String = withContext(Dispatchers.Main) {
        val forward = direction == "down" || direction == "right"
        val target = id?.let { nodes[it] } ?: els.filter { it.scrollable }.maxByOrNull { it.bounds.width() * it.bounds.height() }?.let { nodes[it.id] }
        val action = if (forward) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
        if (target?.performAction(action) == true) return@withContext "ok"
        val dm = resources.displayMetrics
        val cx = dm.widthPixels / 2f
        val cy = dm.heightPixels / 2f
        val d = dm.heightPixels / 3f
        val ok = when (direction) {
            "down" -> swipe(cx, cy + d, cx, cy - d)
            "up" -> swipe(cx, cy - d, cx, cy + d)
            "right" -> swipe(cx + d / 2, cy, cx - d / 2, cy)
            else -> swipe(cx - d / 2, cy, cx + d / 2, cy)
        }
        if (ok) "ok (swiped)" else "could not scroll"
    }

    override suspend fun key(name: String): String = withContext(Dispatchers.Main) {
        val a = when (name.lowercase()) {
            "back" -> GLOBAL_ACTION_BACK
            "home" -> GLOBAL_ACTION_HOME
            "recents", "recent apps" -> GLOBAL_ACTION_RECENTS
            "notifications" -> GLOBAL_ACTION_NOTIFICATIONS
            "quick_settings", "quick settings" -> GLOBAL_ACTION_QUICK_SETTINGS
            else -> return@withContext "unknown key $name"
        }
        if (performGlobalAction(a)) "ok" else "the key did not work"
    }

    override suspend fun openApp(name: String): String = withContext(Dispatchers.Main) {
        val hit = Shortcuts.findApp(this@AgentService, name) ?: return@withContext "no app called \"$name\""
        startActivity(hit.second)
        "opened ${hit.first}"
    }

    override suspend fun openUrl(url: String): String = withContext(Dispatchers.Main) {
        val u = if (Regex("^[a-z][a-z0-9+.-]*:", RegexOption.IGNORE_CASE).containsMatchIn(url)) url else "https://$url"
        try { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(u)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); "ok" } catch (e: Exception) { "nothing opens $u" }
    }

    private suspend fun tap(x: Float, y: Float) = gesture(Path().apply { moveTo(x, y) }, 60)
    private suspend fun swipe(x1: Float, y1: Float, x2: Float, y2: Float) = gesture(Path().apply { moveTo(x1, y1); lineTo(x2, y2) }, 350)

    private suspend fun gesture(p: Path, ms: Long): Boolean = suspendCancellableCoroutine { cont ->
        val g = GestureDescription.Builder().addStroke(GestureDescription.StrokeDescription(p, 0, ms)).build()
        val ok = dispatchGesture(g, object : GestureResultCallback() {
            override fun onCompleted(d: GestureDescription?) { if (cont.isActive) cont.resume(true) }
            override fun onCancelled(d: GestureDescription?) { if (cont.isActive) cont.resume(false) }
        }, null)
        if (!ok && cont.isActive) cont.resume(false)
    }

    // ------------------------------------------------------------------ the pill, the notification, the voice

    override fun status(text: String) {
        android.os.Handler(mainLooper).post { showPill(text, "Stop") { Phone.stop() } }
        notifyRunning(text)
    }

    override suspend fun countdown(verb: String, label: String): Boolean {
        val d = CompletableDeferred<Boolean>()
        cancelCountdown = d
        for (s in COUNTDOWN downTo 1) {
            withContext(Dispatchers.Main) { showPill("$verb in $s… \"${label.take(24)}\"", "Cancel") { d.complete(false) } }
            if (withTimeoutOrNull(1000) { d.await() } == false) { cancelCountdown = null; return false }
        }
        cancelCountdown = null
        return true
    }

    override fun speak(text: String) {
        tts?.speak(text, TextToSpeech.QUEUE_FLUSH, null, "mm")
    }

    fun finished(text: String) {
        android.os.Handler(mainLooper).post {
            showPill(text, "OK") { hidePill() }
            pill?.postDelayed(hideLater, 4000)
        }
        (getSystemService(NOTIFICATION_SERVICE) as NotificationManager).cancel(NOTE_ID)
    }

    private val hideLater = Runnable { hidePill() }

    private fun showPill(text: String, button: String, onButton: () -> Unit) {
        pill?.removeCallbacks(hideLater) // the last task's pill must not take this one, and its Stop, away
        val wm = getSystemService(WINDOW_SERVICE) as WindowManager
        if (pill == null) {
            val dp = resources.displayMetrics.density
            val box = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding((16 * dp).toInt(), (8 * dp).toInt(), (8 * dp).toInt(), (8 * dp).toInt())
                background = GradientDrawable().apply { cornerRadius = 24 * dp; setColor(Color.argb(235, 255, 255, 255)); setStroke((1 * dp).toInt(), Color.argb(90, 31, 99, 224)) }
                elevation = 8 * dp
            }
            val t = TextView(this).apply { setTextColor(Color.rgb(11, 21, 48)); textSize = 14f; maxLines = 2; maxWidth = (240 * dp).toInt() }
            val b = TextView(this).apply {
                setTextColor(Color.WHITE); textSize = 13f; setPadding((14 * dp).toInt(), (6 * dp).toInt(), (14 * dp).toInt(), (6 * dp).toInt())
                background = GradientDrawable().apply { cornerRadius = 16 * dp; setColor(Color.rgb(31, 99, 224)) }
            }
            box.addView(t)
            box.addView(b, LinearLayout.LayoutParams(-2, -2).apply { marginStart = (10 * dp).toInt() })
            val lp = WindowManager.LayoutParams(
                WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.TRANSLUCENT,
            ).apply { gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL; y = (36 * dp).toInt() }
            wm.addView(box, lp)
            pill = box; pillText = t; pillButton = b
        }
        pillText?.text = text
        pillButton?.text = button
        pillButton?.setOnClickListener { onButton() }
    }

    fun hidePill() {
        val p = pill ?: return
        try { (getSystemService(WINDOW_SERVICE) as WindowManager).removeView(p) } catch (_: Exception) {}
        pill = null; pillText = null; pillButton = null
    }

    private fun notifyRunning(text: String) {
        val nm = getSystemService(NOTIFICATION_SERVICE) as NotificationManager
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "Running tasks", NotificationManager.IMPORTANCE_LOW))
        }
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val stop = PendingIntent.getBroadcast(this, 1, Intent(ACTION_STOP).setPackage(packageName), flags)
        val open = PendingIntent.getActivity(this, 2, Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_PHONE, true), flags)
        val n = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_mic)
            .setContentTitle("MarsMelo is working")
            .setContentText(text)
            .setOngoing(true)
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
        try { nm.notify(NOTE_ID, n) } catch (_: SecurityException) {}
    }

    companion object {
        @Volatile var instance: AgentService? = null
        const val ACTION_STOP = "com.marsmelo.STOP"
        private const val CHANNEL = "run"
        private const val NOTE_ID = 7
        private const val COUNTDOWN = 3
    }
}
