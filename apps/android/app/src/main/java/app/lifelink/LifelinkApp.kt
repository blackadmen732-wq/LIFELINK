package app.lifelink

import android.app.Application

class LifelinkApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Core.init(this)
    }
}
