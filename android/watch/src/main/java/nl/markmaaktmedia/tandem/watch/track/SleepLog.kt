package nl.markmaaktmedia.tandem.watch.track

import android.content.Context
import android.util.Log
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * When the watch itself and the movement of the wrist each saw someone fall asleep, one line per change, in the folder `adb pull` reaches.
 * Android does not say how late the watch tells apps that someone sleeps, so a few nights of this decide whether lying still can go.
 */
internal object SleepLog {
    private const val TAG = "TandemWatchSleep"
    private const val MAX_BYTES = 64 * 1024L

    fun clock(ms: Long): String = SimpleDateFormat("HH:mm", Locale.ROOT).format(Date(ms))

    fun write(context: Context, atMs: Long, what: String) {
        Log.i(TAG, "${clock(atMs)} $what")
        runCatching {
            val dir = (context.getExternalFilesDir("sleep") ?: File(context.filesDir, "sleep")).apply { mkdirs() }
            val file = File(dir, "signals.txt")
            // The older half goes: weeks of nights stay, and it never grows on.
            if (file.length() > MAX_BYTES) file.writeText(file.readLines().let { it.drop(it.size / 2) }.joinToString("\n", postfix = "\n"))
            file.appendText(SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.ROOT).format(Date(atMs)) + " $what\n")
        }.onFailure { Log.w(TAG, "Could not write the sleep log", it) }
    }
}
