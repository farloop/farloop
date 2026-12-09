package dev.farloop.android

import android.content.Context
import android.util.AtomicFile
import android.util.Log
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

/**
 * One sign-in that went through this phone, for the list on the home screen. It holds the
 * site's host, the command's short name, the computer's name, how it ended and when, and
 * nothing of the login itself: no address, no code, no arguments.
 */
data class RecentSignIn(
    val host: String,
    val command: String,
    val computer: String,
    val result: EndKind,
    /** Wall-clock milliseconds. */
    val at: Long,
)

/**
 * The last sign-ins, kept in ordinary app storage on this phone only: the app is never
 * backed up or copied to another device (see the manifest).
 */
internal class History(context: Context) {
    private val file = AtomicFile(File(context.filesDir, "recent.json"))

    /** Newest first. Empty when there is nothing, or the file cannot be read. */
    fun load(): List<RecentSignIn> {
        if (!file.baseFile.exists()) return emptyList()
        return try {
            val entries = JSONArray(String(file.readFully(), Charsets.UTF_8))
            (0 until entries.length()).mapNotNull { index ->
                val entry = entries.getJSONObject(index)
                val result = EndKind.entries.firstOrNull { it.name == entry.getString("result") } ?: return@mapNotNull null
                RecentSignIn(entry.getString("host"), entry.getString("command"), entry.getString("computer"), result, entry.getLong("at"))
            }.take(KEPT)
        } catch (error: Exception) {
            Log.w(TAG, "the list of recent sign-ins could not be read: ${error.javaClass.simpleName}")
            emptyList()
        }
    }

    fun store(entries: List<RecentSignIn>) {
        if (entries.isEmpty()) {
            file.delete()
            return
        }
        val json = JSONArray()
        for (entry in entries.take(KEPT)) {
            json.put(
                JSONObject()
                    .put("host", entry.host)
                    .put("command", entry.command)
                    .put("computer", entry.computer)
                    .put("result", entry.result.name)
                    .put("at", entry.at)
            )
        }
        try {
            val stream = file.startWrite()
            try {
                stream.write(json.toString().toByteArray(Charsets.UTF_8))
                file.finishWrite(stream)
            } catch (error: Exception) {
                file.failWrite(stream)
                throw error
            }
        } catch (error: Exception) {
            Log.w(TAG, "the list of recent sign-ins could not be stored: ${error.javaClass.simpleName}")
        }
    }

    companion object {
        private const val TAG = "Farloop"

        /** How many are kept. The home screen shows the newest few of them. */
        const val KEPT = 20

        /**
         * The program's name alone: the first word of the command line, without its
         * directory. Arguments can hold anything, so they are neither stored nor shown
         * once the request is over.
         */
        fun shortName(commandLine: String): String =
            commandLine.trim().substringBefore(' ').substringAfterLast('/').take(40).ifEmpty { "?" }
    }
}
