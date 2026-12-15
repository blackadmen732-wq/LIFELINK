package app.lifelink.mesh

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Keeps this phone relaying for others while the app is in the background, as a
 * connected-device foreground service with a visible notification. Android may
 * still limit this on some phones (battery savers); that needs testing on devices.
 */
class MeshService : Service() {
    private var mesh: NearbyMesh? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Mesh", NotificationManager.IMPORTANCE_LOW))
        val note = Notification.Builder(this, CHANNEL)
            .setContentTitle("LIFELINK is on")
            .setContentText("Passing messages for people nearby")
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(1, note)
        }
        if (mesh == null) mesh = NearbyMesh(this).also { it.start() }
        return START_STICKY
    }

    override fun onDestroy() {
        mesh?.stop()
        mesh = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private companion object {
        const val CHANNEL = "mesh"
    }
}
