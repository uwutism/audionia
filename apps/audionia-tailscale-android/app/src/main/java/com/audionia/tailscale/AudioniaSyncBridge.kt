package com.audionia.tailscale

import android.util.Log

/**
 * JNI bridge between the Android host layer and the Rust `audionia_tailscale_android` library.
 */
object AudioniaSyncBridge {
    private const val TAG = "AudioniaSyncBridge"
    private const val LIB_NAME = "audionia_tailscale_android"

    @Volatile
    private var loaded: Boolean = false

    fun ensureLoaded(): Boolean {
        if (loaded) return true
        return synchronized(this) {
            if (!loaded) {
                runCatching {
                    System.loadLibrary(LIB_NAME)
                    loaded = true
                }.onFailure { err ->
                    Log.e(TAG, "Failed to load native library $LIB_NAME", err)
                }.isSuccess
            } else {
                true
            }
        }
    }

    external fun nativeInitEnvironment(
        dataDir: String,
        isDarkMode: Boolean,
        reducedMotion: Boolean,
        locale: String,
        serverUrl: String,
        deviceToken: String,
        deviceId: String,
    )

    external fun nativeSetWindowInsets(topDp: Float, bottomDp: Float)

    external fun nativeOnSystemAppearanceChanged(isDarkMode: Boolean, reducedMotion: Boolean)

    external fun nativeOnPlaybackStateChanged(
        isPlaying: Boolean,
        positionMs: Long,
        durationMs: Long,
        speed: Float,
    )
}
