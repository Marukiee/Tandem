package nl.markmaaktmedia.tandem.messages

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CallLog
import androidx.core.content.ContextCompat
import uniffi.tandem_core.TandemCallKind
import uniffi.tandem_core.TandemPhoneCall

/**
 * The call history of the phone, for the list of calls beside the messages on a computer. It needs READ_CALL_LOG, which Tandem already
 * asks for to see who is calling; without it the computer is told so and says why.
 */
object CallHistory {
    data class Page(val items: List<TandemPhoneCall>, val more: Boolean)

    fun allowed(context: Context): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALL_LOG) == PackageManager.PERMISSION_GRANTED

    /** The calls at or before [before] (milliseconds, 0 for the newest), newest first, at most [limit]. */
    fun page(context: Context, before: Long, limit: Int): Page {
        val wanted = limit.coerceIn(1, 100)
        val projection = arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.TYPE, CallLog.Calls.DATE, CallLog.Calls.DURATION)
        val selection = if (before > 0) "${CallLog.Calls.DATE} <= ?" else null
        val args = if (before > 0) arrayOf(before.toString()) else null
        val items = mutableListOf<TandemPhoneCall>()
        var more = false
        context.contentResolver.query(CallLog.Calls.CONTENT_URI, projection, selection, args, "${CallLog.Calls.DATE} DESC")?.use { cursor ->
            while (cursor.moveToNext()) {
                // One more than asked says whether there is a page after this one, without counting them all.
                if (items.size == wanted) {
                    more = true
                    break
                }
                items += TandemPhoneCall(
                    number = cursor.getString(0).orEmpty(),
                    name = cursor.getString(1).orEmpty(),
                    kind = kind(cursor.getInt(2)),
                    date = cursor.getLong(3).coerceAtLeast(0).toULong(),
                    duration = cursor.getLong(4).coerceIn(0, Int.MAX_VALUE.toLong()).toUInt(),
                )
            }
        }
        return Page(items, more)
    }

    private fun kind(type: Int): TandemCallKind = when (type) {
        CallLog.Calls.INCOMING_TYPE, CallLog.Calls.ANSWERED_EXTERNALLY_TYPE -> TandemCallKind.INCOMING
        CallLog.Calls.OUTGOING_TYPE -> TandemCallKind.OUTGOING
        CallLog.Calls.MISSED_TYPE -> TandemCallKind.MISSED
        CallLog.Calls.REJECTED_TYPE, CallLog.Calls.BLOCKED_TYPE -> TandemCallKind.REJECTED
        else -> TandemCallKind.OTHER
    }
}
