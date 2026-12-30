package com.audionia.tailscale

import android.Manifest
import android.app.NativeActivity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import android.view.WindowInsets
import java.util.Locale

/**
 * Main NativeActivity host for the Slint-based Audionia Sync (Tailscale) Android UI.
 * Manages safe-area insets, persisted locale, Tailscale device credentials, and
 * delegates remote audio streaming to AudioniaSyncAudioService.
 */
class AudioniaSyncActivity : NativeActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        AudioniaSyncBridge.ensureLoaded()
        super.onCreate(savedInstanceState)

        requestNotificationPermissionIfNeeded()

        val prefs = getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE)
        val serverUrl = prefs.getString(PREF_SERVER_URL, "") ?: ""
        val deviceToken = prefs.getString(PREF_DEVICE_TOKEN, "") ?: ""
        val deviceId = prefs.getString(PREF_DEVICE_ID, "") ?: ""
        val locale = resolveInitialLocale()

        if (AudioniaSyncBridge.ensureLoaded()) {
            runCatching {
                AudioniaSyncBridge.nativeInitEnvironment(
                    dataDir = filesDir.absolutePath,
                    isDarkMode = isDarkModeEnabled(resources.configuration),
                    reducedMotion = isReducedMotionEnabled(),
                    locale = locale,
                    serverUrl = serverUrl,
                    deviceToken = deviceToken,
                    deviceId = deviceId,
                )
            }
            reportWindowInsetsFallback()
        }

        window.decorView.setOnApplyWindowInsetsListener { _, insets ->
            reportWindowInsets(insets)
            insets
        }
        window.decorView.requestApplyInsets()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        reportAppearance(newConfig)
    }

    override fun onResume() {
        super.onResume()
        reportAppearance(resources.configuration)
        reportWindowInsetsFallback()
    }

    /** Called from Rust via JNI to persist the selected UI locale across restarts. */
    @Suppress("unused")
    fun saveLocalePreference(locale: String) {
        val normalized = if (locale.lowercase(Locale.ROOT).startsWith("ru")) "ru" else "en"
        getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(PREF_LOCALE, normalized)
            .apply()
    }

    /** Called from Rust via JNI to persist Tailscale server URL and paired device credentials. */
    @Suppress("unused")
    fun saveCredentials(serverUrl: String, deviceId: String, deviceToken: String) {
        getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(PREF_SERVER_URL, serverUrl.trim())
            .putString(PREF_DEVICE_ID, deviceId.trim())
            .putString(PREF_DEVICE_TOKEN, deviceToken.trim())
            .apply()
    }

    /** Called from Rust via JNI to clear paired device credentials while leaving UI locale intact. */
    @Suppress("unused")
    fun clearCredentials() {
        getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE)
            .edit()
            .remove(PREF_DEVICE_ID)
            .remove(PREF_DEVICE_TOKEN)
            .apply()
    }

    /** Called from Rust via JNI to stream a remote audiobook URL in AudioniaSyncAudioService. */
    @Suppress("unused")
    fun loadRemoteAudio(
        url: String,
        token: String,
        title: String,
        author: String,
        startPositionMs: Long,
    ) {
        val extras = Bundle().apply {
            putString(AudioniaSyncAudioService.EXTRA_MEDIA_URL, url)
            putString(AudioniaSyncAudioService.EXTRA_AUTH_TOKEN, token)
            putString(AudioniaSyncAudioService.EXTRA_TITLE, title)
            putString(AudioniaSyncAudioService.EXTRA_AUTHOR, author)
            putLong(AudioniaSyncAudioService.EXTRA_POSITION_MS, startPositionMs.coerceAtLeast(0L))
            putBoolean(AudioniaSyncAudioService.EXTRA_AUTO_PLAY, true)
        }
        runOnUiThread {
            runCatching {
                startAudioServiceAction(AudioniaSyncAudioService.ACTION_LOAD_REMOTE, extras)
            }.onFailure { err ->
                Log.e(TAG, "Failed to load remote audio URL", err)
            }
        }
    }

    /** Called from Rust via JNI to dispatch playback commands to AudioniaSyncAudioService. */
    @Suppress("unused")
    fun dispatchAudioCommand(command: String, argLong: Long, argFloat: Float) {
        val (action, extras) = when (command) {
            "play", "resume" -> AudioniaSyncAudioService.ACTION_PLAY to null
            "pause" -> AudioniaSyncAudioService.ACTION_PAUSE to null
            "toggle" -> AudioniaSyncAudioService.ACTION_TOGGLE to null
            "stop" -> AudioniaSyncAudioService.ACTION_STOP to null
            "rewind" -> AudioniaSyncAudioService.ACTION_REWIND to null
            "forward" -> AudioniaSyncAudioService.ACTION_FORWARD to null
            "seek" -> AudioniaSyncAudioService.ACTION_SEEK to Bundle().apply {
                putLong(AudioniaSyncAudioService.EXTRA_POSITION_MS, argLong)
            }
            "seek_relative" -> AudioniaSyncAudioService.ACTION_SEEK_RELATIVE to Bundle().apply {
                putLong(AudioniaSyncAudioService.EXTRA_SEEK_DELTA_MS, argLong)
            }
            "speed" -> AudioniaSyncAudioService.ACTION_SET_SPEED to Bundle().apply {
                putFloat(AudioniaSyncAudioService.EXTRA_SPEED, argFloat)
            }
            else -> {
                Log.w(TAG, "Ignoring unknown audio command: $command")
                return
            }
        }
        runOnUiThread {
            runCatching { startAudioServiceAction(action, extras) }
                .onFailure { err -> Log.e(TAG, "Failed to dispatch audio command $command", err) }
        }
    }

    private fun startAudioServiceAction(action: String, extras: Bundle? = null) {
        val intent = Intent(this, AudioniaSyncAudioService::class.java).apply {
            this.action = action
            if (extras != null) {
                putExtras(extras)
            }
        }
        if (
            action == AudioniaSyncAudioService.ACTION_LOAD_REMOTE ||
            action == AudioniaSyncAudioService.ACTION_PLAY
        ) {
            startForegroundService(intent)
        } else {
            startService(intent)
        }
    }

    private fun reportWindowInsets(insets: WindowInsets) {
        val density = resources.displayMetrics.density.coerceAtLeast(1.0f)
        val (topPx, bottomPx) = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bars = insets.getInsets(WindowInsets.Type.systemBars())
            bars.top to bars.bottom
        } else {
            @Suppress("DEPRECATION")
            insets.systemWindowInsetTop to insets.systemWindowInsetBottom
        }
        val topDp = topPx / density
        val bottomDp = bottomPx / density
        if (topDp > 0f || bottomDp > 0f) {
            sendWindowInsets(topDp, bottomDp)
        } else {
            reportWindowInsetsFallback()
        }
    }

    private fun reportWindowInsetsFallback() {
        val density = resources.displayMetrics.density.coerceAtLeast(1.0f)
        val statusBarPx = readSystemDimenPx("status_bar_height")
        val navBarPx = readSystemDimenPx("navigation_bar_height")
        sendWindowInsets(statusBarPx / density, navBarPx / density)
    }

    private fun readSystemDimenPx(name: String): Int {
        val resId = resources.getIdentifier(name, "dimen", "android")
        return if (resId > 0) resources.getDimensionPixelSize(resId) else 0
    }

    private fun sendWindowInsets(topDp: Float, bottomDp: Float) {
        if (AudioniaSyncBridge.ensureLoaded()) {
            runCatching {
                AudioniaSyncBridge.nativeSetWindowInsets(topDp, bottomDp)
            }
        }
    }

    private fun resolveInitialLocale(): String {
        val prefs = getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE)
        val saved = prefs.getString(PREF_LOCALE, null)
        if (!saved.isNullOrBlank()) {
            return if (saved.lowercase(Locale.ROOT).startsWith("ru")) "ru" else "en"
        }
        val sysLang = Locale.getDefault().language.lowercase(Locale.ROOT)
        return if (sysLang.startsWith("ru")) "ru" else "en"
    }

    private fun reportAppearance(config: Configuration) {
        if (AudioniaSyncBridge.ensureLoaded()) {
            runCatching {
                AudioniaSyncBridge.nativeOnSystemAppearanceChanged(
                    isDarkMode = isDarkModeEnabled(config),
                    reducedMotion = isReducedMotionEnabled(),
                )
            }
        }
    }

    private fun isDarkModeEnabled(config: Configuration): Boolean {
        val nightMask = config.uiMode and Configuration.UI_MODE_NIGHT_MASK
        return nightMask == Configuration.UI_MODE_NIGHT_YES
    }

    private fun isReducedMotionEnabled(): Boolean {
        val scale = runCatching {
            Settings.Global.getFloat(
                contentResolver,
                Settings.Global.ANIMATOR_DURATION_SCALE,
                1.0f,
            )
        }.getOrDefault(1.0f)
        return scale == 0.0f
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED
            if (!granted) {
                requestPermissions(
                    arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                    REQUEST_CODE_NOTIFICATIONS,
                )
            }
        }
    }

    companion object {
        private const val TAG = "AudioniaSyncActivity"
        private const val REQUEST_CODE_NOTIFICATIONS = 5102

        const val SYNC_PREFS = "audionia_sync_prefs"
        const val PREF_LOCALE = "locale"
        const val PREF_SERVER_URL = "server_url"
        const val PREF_DEVICE_ID = "device_id"
        const val PREF_DEVICE_TOKEN = "device_token"
    }
}
