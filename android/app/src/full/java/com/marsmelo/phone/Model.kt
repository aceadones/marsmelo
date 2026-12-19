package com.marsmelo.phone

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Any OpenAI-compatible chat endpoint: OpenRouter, DeepSeek, OpenAI, Gemini's, Ollama, LM Studio. */
class Model(private val base: String, private val key: String, private val model: String) {
    suspend fun chat(messages: JSONArray, tools: JSONArray): JSONObject = withContext(Dispatchers.IO) {
        val body = JSONObject()
            .put("model", model)
            .put("messages", messages)
            .put("tools", tools)
            .put("tool_choice", "auto")
            .put("temperature", 0)
        val c = URL(base.trimEnd('/') + "/chat/completions").openConnection() as HttpURLConnection
        try {
            c.requestMethod = "POST"
            c.connectTimeout = 15_000
            c.readTimeout = 90_000
            c.doOutput = true
            c.setRequestProperty("content-type", "application/json")
            if (key.isNotEmpty()) c.setRequestProperty("authorization", "Bearer $key")
            c.setRequestProperty("x-title", "MarsMelo")
            c.outputStream.use { it.write(body.toString().toByteArray()) }
            val code = c.responseCode
            val text = (if (code in 200..299) c.inputStream else c.errorStream)?.bufferedReader()?.use { it.readText() } ?: ""
            if (code !in 200..299) throw ModelError(code, text.take(300))
            val msg = JSONObject(text).getJSONArray("choices").getJSONObject(0).getJSONObject("message")
            msg
        } finally {
            c.disconnect()
        }
    }
}

class ModelError(val code: Int, val body: String) : Exception(
    when (code) {
        401, 403 -> "The model refused the key. Check it in This phone > Your model."
        402 -> "The model account is out of credit."
        429 -> "The model is rate-limiting; try again in a moment."
        else -> "The model answered $code."
    }
)
