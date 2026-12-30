package com.audionia.app

import android.util.Log

/**
 * JNI bridge between the Android host layer and the Rust `audionia_android` library.
 */
object AudioniaBridge {
    private const val TAG = "AudioniaBridge"
    private const val LIB_NAME = "audionia_android"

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

    external fun nativeInitEnvironment(dataDir: String, isDarkMode: Boolean, reducedMotion: Boolean)

    external fun nativeOnSystemAppearanceChanged(isDarkMode: Boolean, reducedMotion: Boolean)

    external fun nativeOnSafRootAdded(treeUri: String, displayName: String)

    external fun nativeOnSafScanComplete(rootUri: String, entriesJson: String)

    external fun nativeOnPlaybackStateChanged(
        isPlaying: Boolean,
        positionMs: Long,
        durationMs: Long,
        speed: Float,
    )

    external fun nativeSetWindowInsets(topDp: Float, bottomDp: Float)

    external fun nativeSetLocale(locale: String)
}
