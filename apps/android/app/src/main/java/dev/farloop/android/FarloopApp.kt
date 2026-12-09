package dev.farloop.android

import android.app.Application

/** Holds the one [Link] for the life of the process. */
class FarloopApp : Application() {
    lateinit var link: Link
        private set

    override fun onCreate() {
        super.onCreate()
        link = Link(this)
        link.start()
    }
}
