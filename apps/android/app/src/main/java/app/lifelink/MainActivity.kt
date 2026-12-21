package app.lifelink

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import app.lifelink.mesh.MeshService
import app.lifelink.ui.ChatScreen
import app.lifelink.ui.LifelinkTheme

class MainActivity : ComponentActivity() {
    private val permissions = buildList {
        if (Build.VERSION.SDK_INT >= 31) {
            add(Manifest.permission.BLUETOOTH_SCAN)
            add(Manifest.permission.BLUETOOTH_ADVERTISE)
            add(Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            add(Manifest.permission.ACCESS_FINE_LOCATION)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            add(Manifest.permission.NEARBY_WIFI_DEVICES)
            add(Manifest.permission.POST_NOTIFICATIONS)
        } else if (Build.VERSION.SDK_INT == 32) {
            add(Manifest.permission.ACCESS_FINE_LOCATION)
        }
    }.toTypedArray()

    private val ask =
    registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->

        val requiredGranted = granted
            .filterKeys { it != Manifest.permission.POST_NOTIFICATIONS }
            .values
            .all { it }

        if (requiredGranted) {
            startForegroundService(Intent(this, MeshService::class.java))
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ask.launch(permissions)
        setContent { LifelinkTheme { ChatScreen() } }
    }
}

