package nl.markmaaktmedia.tandem.watch.track

import androidx.health.services.client.PassiveListenerService
import androidx.health.services.client.data.DataPointContainer
import androidx.health.services.client.data.UserActivityInfo

/** What Health Services binds to when it has steps, a heart rate or sleep for this app. Everything is handled in [PassiveHealth]. */
class PassiveHealthService : PassiveListenerService() {
    override fun onNewDataPointsReceived(dataPoints: DataPointContainer) = PassiveHealth.onData(this, dataPoints)

    override fun onUserActivityInfoReceived(info: UserActivityInfo) = PassiveHealth.onActivity(this, info)

    override fun onPermissionLost() = PassiveHealth.onPermissionLost(this)
}
