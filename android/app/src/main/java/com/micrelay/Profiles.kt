package com.micrelay

import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

/** Un perfil guarda el modo de audio, el micrófono y los ajustes de cámara para activarlos con un toque. */
data class Profile(
    val name: String,
    val audioMode: String,   // "pcm" | "opus" | "udp"
    val micKey: String,      // "" = Automático
    val front: Boolean,
    val height: Int,
    val fps: Int,
    val codec: String,       // "h264" | "jpeg"
    val builtin: Boolean = false,
)

object Profiles {
    val BUILTIN = listOf(
        Profile("Directo 1080p", "pcm", "", false, 1080, 30, "h264", true),
        Profile("Calidad máxima 4K", "pcm", "", false, 2160, 30, "h264", true),
        Profile("Solo voz eficiente", "opus", "", false, 720, 30, "h264", true),
        Profile("Mínima demora", "udp", "", false, 720, 30, "h264", true),
    )

    private const val KEY = "profiles"

    fun loadUser(prefs: SharedPreferences): List<Profile> = try {
        val array = JSONArray(prefs.getString(KEY, "[]"))
        (0 until array.length()).map { i ->
            val o = array.getJSONObject(i)
            Profile(
                name = o.getString("name"),
                audioMode = o.optString("audio", "pcm"),
                micKey = o.optString("mic", ""),
                front = o.optBoolean("front", false),
                height = o.optInt("height", 720),
                fps = o.optInt("fps", 30),
                codec = o.optString("codec", "h264"),
            )
        }
    } catch (e: Exception) {
        emptyList()
    }

    fun saveUser(prefs: SharedPreferences, list: List<Profile>) {
        val array = JSONArray()
        list.filter { !it.builtin }.forEach {
            array.put(
                JSONObject()
                    .put("name", it.name).put("audio", it.audioMode).put("mic", it.micKey)
                    .put("front", it.front).put("height", it.height).put("fps", it.fps).put("codec", it.codec)
            )
        }
        prefs.edit().putString(KEY, array.toString()).apply()
    }
}
