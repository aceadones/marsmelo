package com.marsmelo

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.speech.RecognizerIntent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.webkit.WebViewAssetLoader
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import com.marsmelo.phone.Phone
import org.json.JSONObject

/**
 * One app, two modes. "Computers" (the default) sends tasks to your Mac or PC through the relay,
 * using the relay's own phone page. "This phone" runs shortcuts here and, in the full build, works
 * inside other apps.
 */
class MainActivity : Activity() {
    private lateinit var secrets: Secrets
    private var web: WebView? = null
    private var webReady = false
    private val pendingJs = mutableListOf<String>()
    private var phoneTab = false

    private val tabComputers by lazy { findViewById<TextView>(R.id.tab_computers) }
    private val tabPhone by lazy { findViewById<TextView>(R.id.tab_phone) }
    private val task by lazy { findViewById<EditText>(R.id.task) }
    private val status by lazy { findViewById<TextView>(R.id.status) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        secrets = Secrets(this)

        tabComputers.setOnClickListener { show(false) }
        tabPhone.setOnClickListener { show(true) }
        findViewById<View>(R.id.go).setOnClickListener { submit(task.text.toString(), false) }
        task.setOnEditorActionListener { _, id, _ -> if (id == EditorInfo.IME_ACTION_GO) { submit(task.text.toString(), false); true } else false }
        findViewById<View>(R.id.mic).setOnClickListener { listen() }
        findViewById<Button>(R.id.setup_a11y).setOnClickListener { startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
        findViewById<Button>(R.id.setup_info).setOnClickListener {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
        }
        setupModel()

        Phone.listener = { u -> runOnUiThread { status.text = u.text } }
        show(secrets.get("tab") == "phone")
        handle(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handle(intent)
    }

    override fun onResume() {
        super.onResume()
        paintSetup()
    }

    override fun onDestroy() {
        Phone.listener = null
        super.onDestroy()
    }

    private fun handle(i: Intent?) {
        i ?: return
        when {
            i.action == Intent.ACTION_SEND -> i.getStringExtra(Intent.EXTRA_TEXT)?.let { shared ->
                show(false)
                js("window.__mmPrefill && window.__mmPrefill(${JSONObject.quote(shared)})")
            }
            i.action == Intent.ACTION_VIEW && i.data?.scheme == "marsmelo" -> {
                show(false)
                js("window.__mmLink && window.__mmLink(${JSONObject.quote(i.dataString ?: "")})")
            }
            i.getBooleanExtra(EXTRA_PHONE, false) -> {
                show(true)
                task.requestFocus()
                if (i.getBooleanExtra(EXTRA_LISTEN, false)) listen()
            }
            // Debug builds only (another app could send this): adb shell am start -n <pkg>/com.marsmelo.MainActivity --es task "open settings"
            BuildConfig.DEBUG && i.getStringExtra(EXTRA_TASK) != null -> {
                show(true)
                submit(i.getStringExtra(EXTRA_TASK)!!, false)
            }
        }
    }

    private fun show(phone: Boolean) {
        phoneTab = phone
        secrets.put("tab", if (phone) "phone" else "computers")
        tabComputers.setBackgroundResource(if (phone) 0 else R.drawable.seg_on)
        tabPhone.setBackgroundResource(if (phone) R.drawable.seg_on else 0)
        findViewById<View>(R.id.remote_box).visibility = if (phone) View.GONE else View.VISIBLE
        findViewById<View>(R.id.phone_box).visibility = if (phone) View.VISIBLE else View.GONE
        if (!phone) ensureWeb()
        paintSetup()
    }

    // ------------------------------------------------------------------ this phone

    private fun paintSetup() {
        val card = findViewById<View>(R.id.setup_card)
        val note = findViewById<TextView>(R.id.note)
        if (!Phone.available) {
            card.visibility = View.GONE
            note.text = getString(R.string.play_phone_note)
            return
        }
        findViewById<View>(R.id.model_card).visibility = View.VISIBLE
        if (Phone.ready(this)) {
            card.visibility = View.GONE
            note.text = "MarsMelo can work inside your apps. Stop it from the pill at the top or the notification. Start it from the Quick Settings tile too."
        } else {
            card.visibility = View.VISIBLE
            findViewById<TextView>(R.id.setup_text).text =
                "To work inside other apps, turn on \"MarsMelo phone agent\" in Accessibility. If Android says the setting is restricted, open App info, tap ⋮ and choose \"Allow restricted settings\" first (needed once for apps installed outside Play)."
            note.text = "Shortcuts (alarms, timers, calls, opening apps) work already."
        }
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 2)
        }
    }

    private fun setupModel() {
        val base = findViewById<EditText>(R.id.base_url)
        val model = findViewById<EditText>(R.id.model)
        val key = findViewById<EditText>(R.id.api_key)
        base.setText(secrets.get("base_url", DEFAULT_BASE))
        model.setText(secrets.get("model", DEFAULT_MODEL))
        if (secrets.apiKey.isNotEmpty()) key.hint = "API key saved (type to replace)"
        findViewById<Button>(R.id.save_model).setOnClickListener {
            secrets.put("base_url", base.text.toString().trim().ifEmpty { DEFAULT_BASE })
            secrets.put("model", model.text.toString().trim().ifEmpty { DEFAULT_MODEL })
            if (key.text.isNotEmpty()) { secrets.apiKey = key.text.toString().trim(); key.setText(""); key.hint = "API key saved (type to replace)" }
            Toast.makeText(this, "Saved", Toast.LENGTH_SHORT).show()
        }
    }

    private fun submit(raw: String, byVoice: Boolean) {
        val text = raw.trim()
        if (text.isEmpty()) return
        task.setText("")
        Shortcuts.parse(text)?.let { s ->
            Shortcuts.run(this, s)?.let { status.text = it; return }
        }
        if (Phone.available) {
            if (!Phone.ready(this)) { status.text = "Turn on the phone agent first (above)."; paintSetup(); return }
            if (secrets.apiKey.isEmpty() && !secrets.get("base_url", DEFAULT_BASE).let { it.startsWith("http://") }) {
                status.text = "Add your model and key below first."
                return
            }
            status.text = "Working…"
            Phone.start(this, text, byVoice)
            moveTaskToBack(true)
            return
        }
        // Play build: anything that is not a shortcut goes to one of your computers.
        status.text = "Sent to your computer tab."
        show(false)
        js("window.__mmPrefill && window.__mmPrefill(${JSONObject.quote(text)})")
    }

    @Deprecated("Activity result API is not used to keep the app free of AndroidX activity")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_SPEECH && resultCode == RESULT_OK) {
            data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.let { submit(it, true) }
        }
    }

    private fun listen() {
        val i = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PROMPT, "What should I do?")
        try {
            @Suppress("DEPRECATION") startActivityForResult(i, REQ_SPEECH)
        } catch (e: Exception) {
            Toast.makeText(this, "No speech recognizer on this phone", Toast.LENGTH_SHORT).show()
        }
    }

    // ------------------------------------------------------------------ computers (remote mode)

    @SuppressLint("SetJavaScriptEnabled")
    private fun ensureWeb() {
        if (web != null) return
        val loader = WebViewAssetLoader.Builder().addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this)).build()
        val w = WebView(this)
        w.settings.javaScriptEnabled = true
        w.settings.domStorageEnabled = true
        w.settings.allowFileAccess = false
        w.settings.allowContentAccess = false
        w.setBackgroundColor(0)
        w.addJavascriptInterface(Bridge(), "MMAndroid")
        w.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                loader.shouldInterceptRequest(request.url)

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val u = request.url
                if (u.host == "appassets.androidplatform.net") return false
                // Links in task results open in the browser, never inside the app.
                try { startActivity(Intent(Intent.ACTION_VIEW, u)) } catch (_: Exception) {}
                return true
            }

            override fun onPageFinished(view: WebView, url: String) {
                webReady = true
                pendingJs.forEach { view.evaluateJavascript(it, null) }
                pendingJs.clear()
            }
        }
        findViewById<FrameLayout>(R.id.remote_box).addView(w, FrameLayout.LayoutParams(-1, -1))
        w.loadUrl("https://appassets.androidplatform.net/assets/remote/index.html")
        web = w
    }

    private fun js(code: String) {
        ensureWeb()
        if (webReady) web?.evaluateJavascript(code, null) else pendingJs += code
    }

    /** What the relay page may ask of the app: only the QR scanner. */
    inner class Bridge {
        @JavascriptInterface
        fun scan() = runOnUiThread {
            GmsBarcodeScanning.getClient(this@MainActivity).startScan()
                .addOnSuccessListener { b -> js("window.__mmScanned(${JSONObject.quote(b.rawValue ?: "")})") }
                .addOnFailureListener { Toast.makeText(this@MainActivity, "Scanner not available, paste the link instead", Toast.LENGTH_SHORT).show() }
        }
    }

    companion object {
        const val EXTRA_PHONE = "phone"
        const val EXTRA_LISTEN = "listen"
        const val EXTRA_TASK = "task"
        const val DEFAULT_BASE = "https://openrouter.ai/api/v1"
        const val DEFAULT_MODEL = "deepseek/deepseek-v4.1-flash-1214"
        private const val REQ_SPEECH = 7
    }
}
