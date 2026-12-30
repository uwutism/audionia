package com.audionia.app

import android.Manifest
import android.app.Activity
import android.app.NativeActivity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.Settings
import android.util.Log
import android.view.WindowInsets
import java.util.Locale
import java.util.concurrent.Executors

/**
 * Main NativeActivity host for the Slint-based Audionia Android UI.
 * Handles SAF document-tree selection, dark mode / reduced motion reporting,
 * and notification permission requests.
 */
class AudioniaActivity : NativeActivity() {
    private val ioExecutor = Executors.newSingleThreadExecutor()

    override fun onCreate(savedInstanceState: Bundle?) {
        AudioniaBridge.ensureLoaded()
        super.onCreate(savedInstanceState)

        requestNotificationPermissionIfNeeded()

        val dataDir = filesDir.absolutePath
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeInitEnvironment(
                    dataDir = dataDir,
                    isDarkMode = isDarkModeEnabled(resources.configuration),
                    reducedMotion = isReducedMotionEnabled(),
                )
            }
            reportWindowInsetsFallback()
            reportLocale(resolveInitialLocale())
        }

        window.decorView.setOnApplyWindowInsetsListener { _, insets ->
            reportWindowInsets(insets)
            insets
        }
        window.decorView.requestApplyInsets()

        restoreAndRescanSafRoots()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        reportAppearance(newConfig)
    }

    override fun onResume() {
        super.onResume()
        reportAppearance(resources.configuration)
        reportWindowInsetsFallback()
        reportLocale(resolveInitialLocale())
    }

    /** Called from Rust via JNI to persist the selected UI locale across restarts. */
    @Suppress("unused")
    fun saveLocalePreference(locale: String) {
        val normalized = if (locale.lowercase(Locale.ROOT).startsWith("ru")) "ru" else "en"
        getSharedPreferences(UI_PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(PREF_LOCALE, normalized)
            .apply()
    }

    /** Called from Rust via JNI to open the Android SAF document-tree picker on the UI thread. */
    @Suppress("unused")
    fun requestSafFolderPicker() {
        runOnUiThread {
            runCatching { launchSafFolderPicker() }
                .onFailure { err -> Log.e(TAG, "Failed to launch SAF folder picker", err) }
        }
    }

    /** Called from Rust via JNI to trigger a background rescan of all persisted SAF roots. */
    @Suppress("unused")
    fun requestSafRescan() {
        rescanAllSafRoots()
    }

    /** Called from Rust via JNI to load and play an audiobook content URI in AudioniaAudioService. */
    @Suppress("unused")
    fun loadAudioUri(uri: String, title: String, author: String) {
        val extras = Bundle().apply {
            putString(AudioniaAudioService.EXTRA_MEDIA_URI, uri)
            putString(AudioniaAudioService.EXTRA_TITLE, title)
            putString(AudioniaAudioService.EXTRA_AUTHOR, author)
        }
        runOnUiThread {
            runCatching { startAudioServiceAction(AudioniaAudioService.ACTION_LOAD_URI, extras) }
                .onFailure { err -> Log.e(TAG, "Failed to load audio URI $uri", err) }
        }
    }

    /** Called from Rust via JNI to dispatch playback commands to AudioniaAudioService. */
    @Suppress("unused")
    fun dispatchAudioCommand(command: String, argLong: Long, argFloat: Float) {
        val (action, extras) = when (command) {
            "play", "resume" -> AudioniaAudioService.ACTION_PLAY to null
            "pause" -> AudioniaAudioService.ACTION_PAUSE to null
            "toggle" -> AudioniaAudioService.ACTION_TOGGLE to null
            "stop" -> AudioniaAudioService.ACTION_STOP to null
            "rewind" -> AudioniaAudioService.ACTION_REWIND to null
            "forward" -> AudioniaAudioService.ACTION_FORWARD to null
            "seek" -> AudioniaAudioService.ACTION_SEEK to Bundle().apply {
                putLong(AudioniaAudioService.EXTRA_POSITION_MS, argLong)
            }
            "seek_relative" -> AudioniaAudioService.ACTION_SEEK_RELATIVE to Bundle().apply {
                putLong(AudioniaAudioService.EXTRA_SEEK_DELTA_MS, argLong)
            }
            "speed" -> AudioniaAudioService.ACTION_SET_SPEED to Bundle().apply {
                putFloat(AudioniaAudioService.EXTRA_SPEED, argFloat)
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

    fun launchSafFolderPicker() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            addFlags(Intent.FLAG_GRANT_PREFIX_URI_PERMISSION)
        }
        startActivityForResult(intent, REQUEST_CODE_OPEN_TREE)
    }

    @Deprecated("Uses framework NativeActivity result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_CODE_OPEN_TREE || resultCode != Activity.RESULT_OK) {
            return
        }
        val treeUri = data?.data ?: return
        val takeFlags = Intent.FLAG_GRANT_READ_URI_PERMISSION
        runCatching {
            contentResolver.takePersistableUriPermission(treeUri, takeFlags)
        }
        persistSafRoot(treeUri)
        val displayName = resolveTreeDisplayName(treeUri)
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeOnSafRootAdded(treeUri.toString(), displayName)
            }
        }
        scanSafRootAsync(treeUri)
    }

    fun restoreAndRescanSafRoots() {
        val roots = loadPersistedSafRoots()
        if (roots.isEmpty()) return
        for (uriStr in roots) {
            val treeUri = runCatching { Uri.parse(uriStr) }.getOrNull() ?: continue
            val displayName = resolveTreeDisplayName(treeUri)
            if (AudioniaBridge.ensureLoaded()) {
                runCatching {
                    AudioniaBridge.nativeOnSafRootAdded(treeUri.toString(), displayName)
                }
            }
            scanSafRootAsync(treeUri)
        }
    }

    fun rescanAllSafRoots() {
        val roots = loadPersistedSafRoots()
        for (uriStr in roots) {
            val treeUri = runCatching { Uri.parse(uriStr) }.getOrNull() ?: continue
            scanSafRootAsync(treeUri)
        }
    }

    private fun persistSafRoot(treeUri: Uri) {
        val prefs = getSharedPreferences(SAF_PREFS, Context.MODE_PRIVATE)
        val existing = prefs.getStringSet(PREF_SAF_TREE_URIS, emptySet())?.toMutableSet() ?: mutableSetOf()
        existing.add(treeUri.toString())
        prefs.edit().putStringSet(PREF_SAF_TREE_URIS, existing).apply()
    }

    private fun loadPersistedSafRoots(): Set<String> {
        val prefs = getSharedPreferences(SAF_PREFS, Context.MODE_PRIVATE)
        val saved = prefs.getStringSet(PREF_SAF_TREE_URIS, emptySet())?.toMutableSet() ?: mutableSetOf()
        runCatching {
            for (permission in contentResolver.persistedUriPermissions) {
                if (permission.isReadPermission) {
                    saved.add(permission.uri.toString())
                }
            }
        }
        return saved
    }

    fun scanSafRootAsync(treeUri: Uri) {
        val resolver = contentResolver
        ioExecutor.execute {
            val items = SafLibraryScanner.scanTree(resolver, treeUri)
            val json = SafLibraryScanner.itemsToJson(items)
            if (AudioniaBridge.ensureLoaded()) {
                runCatching {
                    AudioniaBridge.nativeOnSafScanComplete(treeUri.toString(), json)
                }
            }
        }
    }

    fun startAudioServiceAction(action: String, extras: Bundle? = null) {
        val intent = Intent(this, AudioniaAudioService::class.java).apply {
            this.action = action
            if (extras != null) {
                putExtras(extras)
            }
        }
        if (action == AudioniaAudioService.ACTION_PLAY || action == AudioniaAudioService.ACTION_LOAD_URI) {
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
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeSetWindowInsets(topDp, bottomDp)
            }
        }
    }

    private fun resolveInitialLocale(): String {
        val prefs = getSharedPreferences(UI_PREFS, Context.MODE_PRIVATE)
        val saved = prefs.getString(PREF_LOCALE, null)
        if (!saved.isNullOrBlank()) {
            return if (saved.lowercase(Locale.ROOT).startsWith("ru")) "ru" else "en"
        }
        val sysLang = Locale.getDefault().language.lowercase(Locale.ROOT)
        return if (sysLang.startsWith("ru")) "ru" else "en"
    }

    private fun reportLocale(locale: String) {
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeSetLocale(locale)
            }
        }
    }

    private fun reportAppearance(config: Configuration) {
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeOnSystemAppearanceChanged(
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

    private fun resolveTreeDisplayName(treeUri: Uri): String {
        return runCatching {
            val docId = DocumentsContract.getTreeDocumentId(treeUri)
            docId.substringAfterLast(':').substringAfterLast('/').ifBlank { docId }
        }.getOrDefault(treeUri.lastPathSegment ?: "Library Folder")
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

    override fun onDestroy() {
        ioExecutor.shutdownNow()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "AudioniaActivity"
        private const val REQUEST_CODE_OPEN_TREE = 4101
        private const val REQUEST_CODE_NOTIFICATIONS = 4102
        const val SAF_PREFS = "audionia_saf_prefs"
        const val PREF_SAF_TREE_URIS = "tree_uris"
        const val UI_PREFS = "audionia_ui_prefs"
        const val PREF_LOCALE = "locale"
    }
}
