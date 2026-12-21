
package app.lifelink.mesh

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

class MeshService : Service() {

    private var mesh: NearbyMesh? = null

    override fun onCreate() {
        super.onCreate()
        Log.i(TAG, "SERVICE_CREATED")
    }

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int
    ): Int {
        Log.i(TAG, "SERVICE_START_COMMAND")

        val nm = getSystemService(NotificationManager::class.java)

        val channel = NotificationChannel(
            CHANNEL,
            "Mesh",
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            setShowBadge(false)
        }

        nm.createNotificationChannel(channel)

        val note = Notification.Builder(this, CHANNEL)
            .setContentTitle("LIFELINK is on")
            .setContentText("Passing messages for people nearby")
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setOngoing(true)
            .build()

        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(
                1,
                note,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            )
        } else {
            startForeground(1, note)
        }

        if (mesh == null) {
            Log.i(TAG, "CREATING_NEARBY_MESH")
            mesh = NearbyMesh(this).also {
                it.start()
            }
        } else {
            Log.i(TAG, "MESH_ALREADY_RUNNING")
        }

        return START_STICKY
    }

    override fun onDestroy() {
        Log.w(TAG, "SERVICE_DESTROYED")

        mesh?.stop()
        mesh = null

        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private companion object {
        const val TAG = "MeshService"
        const val CHANNEL = "mesh"
    }
}
