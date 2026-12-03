package nl.markmaaktmedia.tandem.share

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager

/**
 * The Quick Share entry of Tandem in the share menu is only there on a phone without a Quick Share of its own. With both, choosing
 * Tandem opened a second menu with Tandem and Quick Share, and the second one was never needed (Oppo, 2026-12-03).
 */
object QuickShareEntry {
    private const val GOOGLE = "com.google.android.gms"
    private const val SAMSUNG = "com.samsung.android.app.sharelive"

    fun update(context: Context) {
        val packages = context.packageManager
        val component = ComponentName(context, "nl.markmaaktmedia.tandem.share.QuickShareTarget")
        val wanted = if (phoneHasQuickShare(packages)) PackageManager.COMPONENT_ENABLED_STATE_DISABLED else PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
        runCatching {
            if (packages.getComponentEnabledSetting(component) != wanted) {
                packages.setComponentEnabledSetting(component, wanted, PackageManager.DONT_KILL_APP)
            }
        }
    }

    /** A share target of Quick Share that is switched on. Play services has more share targets, so only its nearby one counts. */
    private fun phoneHasQuickShare(packages: PackageManager): Boolean = runCatching {
        listOf(GOOGLE, SAMSUNG).any { owner ->
            packages.queryIntentActivities(Intent(Intent.ACTION_SEND).setType("*/*").setPackage(owner), 0)
                .any { owner != GOOGLE || it.activityInfo.name.contains("nearby", ignoreCase = true) }
        }
    }.getOrDefault(false)
}
