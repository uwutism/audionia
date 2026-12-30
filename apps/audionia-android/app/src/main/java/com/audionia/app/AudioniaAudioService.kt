package com.audionia.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.MediaPlayer
import android.media.PlaybackParams
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.Uri
import android.os.Binder
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import java.io.File
import kotlin.math.max
import kotlin.math.min

/**
 * Local foreground audiobook playback service powered by Android MediaPlayer,
 * PlaybackParams (0.5x..3.0x), MediaSession, AudioFocus, noisy-output pausing,
 * and an optional sleep timer.
 */
class AudioniaAudioService : Service() {
    inner class LocalBinder : Binder() {
        fun getService(): AudioniaAudioService = this@AudioniaAudioService
    }

    private val binder = LocalBinder()
    private val mainHandler = Handler(Looper.getMainLooper())

    private lateinit var audioManager: AudioManager
    private lateinit var mediaSession: MediaSession
    private var mediaPlayer: MediaPlayer? = null
    private var audioFocusRequest: AudioFocusRequest? = null

    private var currentUri: String = ""
    private var currentTitle: String = "Audionia"
    private var currentAuthor: String = ""
    private var currentSpeed: Float = 1.0f
    private var lastKnownPositionMs: Long = 0L
    private var isPrepared: Boolean = false
    private var noisyReceiverRegistered: Boolean = false
    private var resumeOnFocusGain: Boolean = false

    private val sleepTimerRunnable = Runnable {
        pausePlayback()
    }

    private val progressTickRunnable = object : Runnable {
        override fun run() {
            val player = mediaPlayer
            if (player != null && isPrepared) {
                val playing = runCatching { player.isPlaying }.getOrDefault(false)
                val pos = runCatching { player.currentPosition.toLong() }.getOrDefault(0L)
                val dur = runCatching { player.duration.toLong() }.getOrDefault(0L)
                lastKnownPositionMs = pos
                updateMediaSessionState(playing, pos)
                if (AudioniaBridge.ensureLoaded()) {
                    runCatching {
                        AudioniaBridge.nativeOnPlaybackStateChanged(playing, pos, dur, currentSpeed)
                    }
                }
                if (playing) {
                    mainHandler.postDelayed(this, PROGRESS_TICK_MS)
                }
            }
        }
    }

    private val becomingNoisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                pausePlayback()
            }
        }
    }

    private val audioFocusListener = AudioManager.OnAudioFocusChangeListener { focusChange ->
        when (focusChange) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                resumeOnFocusGain = false
                pausePlayback()
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                resumeOnFocusGain = isPlaying()
                pausePlayback(keepForeground = true)
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                mediaPlayer?.setVolume(0.25f, 0.25f)
            }
            AudioManager.AUDIOFOCUS_GAIN -> {
                mediaPlayer?.setVolume(1.0f, 1.0f)
                if (resumeOnFocusGain) {
                    resumeOnFocusGain = false
                    startPlayback()
                }
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        ensureNotificationChannel()
        restorePlaybackState()

        mediaSession = MediaSession(this, "AudioniaMediaSession").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() {
                    startPlayback()
                }

                override fun onPause() {
                    pausePlayback()
                }

                override fun onStop() {
                    stopPlayback()
                }

                override fun onSeekTo(pos: Long) {
                    seekTo(pos)
                }

                override fun onRewind() {
                    seekRelative(-15_000L)
                }

                override fun onFastForward() {
                    seekRelative(30_000L)
                }
            })
            isActive = true
        }
    }

    override fun onBind(intent: Intent?): IBinder = binder

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_LOAD_URI -> {
                val uriStr = intent.getStringExtra(EXTRA_MEDIA_URI)
                if (uriStr.isNullOrBlank()) {
                    Log.w(TAG, "ACTION_LOAD_URI called without media_uri")
                    stopForegroundSafely(removeNotification = true)
                    return START_NOT_STICKY
                }
                val title = intent.getStringExtra(EXTRA_TITLE) ?: "Audionia"
                val author = intent.getStringExtra(EXTRA_AUTHOR) ?: ""
                val startPosMs = intent.getLongExtra(EXTRA_POSITION_MS, 0L)
                val autoPlay = intent.getBooleanExtra(EXTRA_AUTO_PLAY, true)
                startForeground(NOTIFICATION_ID, buildNotification(isPlaying = false))
                loadAndPrepare(parseMediaUri(uriStr), title, author, startPosMs, autoPlay)
            }
            ACTION_PLAY -> {
                val explicitUri = intent.getStringExtra(EXTRA_MEDIA_URI)
                startForeground(NOTIFICATION_ID, buildNotification(isPlaying = false))
                if (!explicitUri.isNullOrBlank()) {
                    val title = intent.getStringExtra(EXTRA_TITLE) ?: titleFromUri(explicitUri)
                    val author = intent.getStringExtra(EXTRA_AUTHOR) ?: ""
                    val startPosMs = intent.getLongExtra(EXTRA_POSITION_MS, 0L)
                    if (intent.hasExtra(EXTRA_SPEED)) {
                        currentSpeed = intent.getFloatExtra(EXTRA_SPEED, currentSpeed).coerceIn(0.5f, 3.0f)
                    }
                    loadAndPrepare(parseMediaUri(explicitUri), title, author, startPosMs, autoPlay = true)
                } else if (mediaPlayer != null && isPrepared) {
                    startPlayback()
                } else {
                    restorePlaybackState()
                    if (currentUri.isNotBlank()) {
                        loadAndPrepare(
                            parseMediaUri(currentUri),
                            currentTitle,
                            currentAuthor,
                            lastKnownPositionMs,
                            autoPlay = true,
                        )
                    } else {
                        Log.i(TAG, "ACTION_PLAY received with no active or saved URI")
                        notifyState()
                        stopForegroundSafely(removeNotification = false)
                    }
                }
            }
            ACTION_PAUSE -> pausePlayback()
            ACTION_TOGGLE -> if (isPlaying()) pausePlayback() else startPlayback()
            ACTION_REWIND -> seekRelative(-15_000L)
            ACTION_FORWARD -> seekRelative(30_000L)
            ACTION_SEEK -> {
                val targetMs = intent.getLongExtra(EXTRA_POSITION_MS, 0L)
                seekTo(targetMs)
            }
            ACTION_SEEK_RELATIVE -> {
                val deltaMs = intent.getLongExtra(EXTRA_SEEK_DELTA_MS, 0L)
                seekRelative(deltaMs)
            }
            ACTION_SET_SPEED -> {
                val speed = intent.getFloatExtra(EXTRA_SPEED, 1.0f)
                setPlaybackSpeed(speed)
            }
            ACTION_SET_SLEEP_TIMER -> {
                val delayMs = intent.getLongExtra(EXTRA_SLEEP_DELAY_MS, 0L)
                setSleepTimer(delayMs)
            }
            ACTION_STOP -> stopPlayback()
        }
        return START_NOT_STICKY
    }

    fun loadAndPrepare(
        uri: Uri,
        title: String,
        author: String,
        startPositionMs: Long = 0L,
        autoPlay: Boolean = true,
    ) {
        releasePlayer()
        currentUri = uri.toString()
        currentTitle = title.ifBlank { "Audionia" }
        currentAuthor = author
        lastKnownPositionMs = max(0L, startPositionMs)
        isPrepared = false

        try {
            val player = MediaPlayer().apply {
                setAudioAttributes(
                    AudioAttributes.Builder()
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .build(),
                )
                setDataSource(this@AudioniaAudioService, uri)
                setOnPreparedListener { mp ->
                    isPrepared = true
                    if (startPositionMs > 0L) {
                        runCatching { mp.seekTo(startPositionMs.toInt()) }
                    }
                    applyPlaybackSpeed(mp, currentSpeed)
                    val durationMs = runCatching { mp.duration.toLong() }.getOrDefault(0L)
                    updateSessionMetadata(durationMs)
                    if (autoPlay) {
                        startPlayback()
                    } else {
                        updateMediaSessionState(false, startPositionMs)
                        notifyState()
                    }
                }
                setOnCompletionListener {
                    val dur = runCatching { duration.toLong() }.getOrDefault(0L)
                    lastKnownPositionMs = dur
                    updateMediaSessionState(false, dur)
                    unregisterNoisyReceiver()
                    abandonAudioFocus()
                    persistPlaybackState()
                    notifyState()
                    stopForegroundSafely(removeNotification = false)
                }
                setOnErrorListener { _, what, extra ->
                    Log.e(TAG, "MediaPlayer error what=$what extra=$extra uri=$uri")
                    isPrepared = false
                    unregisterNoisyReceiver()
                    abandonAudioFocus()
                    persistPlaybackState()
                    notifyState()
                    stopForegroundSafely(removeNotification = false)
                    true
                }
                prepareAsync()
            }
            mediaPlayer = player
        } catch (err: Exception) {
            Log.e(TAG, "Failed to prepare media URI: $uri", err)
            releasePlayer()
            unregisterNoisyReceiver()
            abandonAudioFocus()
            notifyState()
            stopForegroundSafely(removeNotification = false)
        }
    }

    fun startPlayback() {
        val player = mediaPlayer ?: return
        if (!isPrepared) return
        if (!requestAudioFocus()) return

        registerNoisyReceiver()
        applyPlaybackSpeed(player, currentSpeed)
        val started = runCatching {
            player.start()
            true
        }.onFailure { err ->
            Log.e(TAG, "MediaPlayer.start() failed", err)
            abandonAudioFocus()
            unregisterNoisyReceiver()
            notifyState()
            stopForegroundSafely(removeNotification = false)
        }.getOrDefault(false)
        if (!started) return

        val pos = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
        lastKnownPositionMs = pos
        startForeground(NOTIFICATION_ID, buildNotification(isPlaying = true))
        updateMediaSessionState(true, pos)
        mainHandler.removeCallbacks(progressTickRunnable)
        mainHandler.post(progressTickRunnable)
    }

    fun pausePlayback(keepForeground: Boolean = false) {
        mainHandler.removeCallbacks(progressTickRunnable)
        mediaPlayer?.let { player ->
            if (isPrepared && runCatching { player.isPlaying }.getOrDefault(false)) {
                runCatching { player.pause() }.onFailure { err ->
                    Log.e(TAG, "MediaPlayer.pause() failed", err)
                }
            }
            val pos = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
            lastKnownPositionMs = pos
            updateMediaSessionState(false, pos)
        }
        persistPlaybackState()
        unregisterNoisyReceiver()
        if (!keepForeground) {
            abandonAudioFocus()
            stopForegroundSafely(removeNotification = false)
        }
        runCatching {
            val manager = getSystemService(NotificationManager::class.java)
            manager.notify(NOTIFICATION_ID, buildNotification(isPlaying = false))
        }
        notifyState()
    }

    fun stopPlayback() {
        cancelSleepTimer()
        mainHandler.removeCallbacks(progressTickRunnable)
        mediaPlayer?.let { player ->
            if (isPrepared) {
                lastKnownPositionMs = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
            }
        }
        persistPlaybackState()
        unregisterNoisyReceiver()
        abandonAudioFocus()
        releasePlayer()
        updateMediaSessionState(false, 0L)
        stopForegroundSafely(removeNotification = true)
        stopSelf()
    }

    fun seekTo(positionMs: Long) {
        val player = mediaPlayer ?: return
        if (!isPrepared) return
        val dur = runCatching { player.duration.toLong() }.getOrDefault(0L)
        val clamped = if (dur > 0L) max(0L, min(positionMs, dur)) else max(0L, positionMs)
        runCatching {
            player.seekTo(clamped.toInt())
            lastKnownPositionMs = clamped
            updateMediaSessionState(runCatching { player.isPlaying }.getOrDefault(false), clamped)
        }.onFailure { err ->
            Log.e(TAG, "MediaPlayer.seekTo($clamped) failed", err)
        }
        notifyState()
    }

    fun seekRelative(deltaMs: Long) {
        val player = mediaPlayer ?: return
        if (!isPrepared) return
        val current = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
        seekTo(current + deltaMs)
    }

    fun setPlaybackSpeed(speed: Float) {
        currentSpeed = speed.coerceIn(0.5f, 3.0f)
        mediaPlayer?.let { player ->
            if (isPrepared) {
                applyPlaybackSpeed(player, currentSpeed)
            }
        }
        persistPlaybackState()
        notifyState()
    }

    fun setSleepTimer(delayMs: Long) {
        cancelSleepTimer()
        if (delayMs > 0L) {
            mainHandler.postDelayed(sleepTimerRunnable, delayMs)
        }
    }

    fun cancelSleepTimer() {
        mainHandler.removeCallbacks(sleepTimerRunnable)
    }

    fun isPlaying(): Boolean =
        isPrepared && runCatching { mediaPlayer?.isPlaying == true }.getOrDefault(false)

    private fun applyPlaybackSpeed(player: MediaPlayer, speed: Float) {
        val clamped = speed.coerceIn(0.5f, 3.0f)
        runCatching {
            val params = PlaybackParams().setSpeed(clamped)
            player.playbackParams = params
        }
    }

    private fun requestAudioFocus(): Boolean {
        val req = audioFocusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .build(),
            )
            .setAcceptsDelayedFocusGain(false)
            .setOnAudioFocusChangeListener(audioFocusListener)
            .build()
            .also { audioFocusRequest = it }
        return audioManager.requestAudioFocus(req) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
    }

    private fun abandonAudioFocus() {
        audioFocusRequest?.let { req ->
            audioManager.abandonAudioFocusRequest(req)
        }
    }

    private fun registerNoisyReceiver() {
        if (!noisyReceiverRegistered) {
            val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                registerReceiver(becomingNoisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
            } else {
                registerReceiver(becomingNoisyReceiver, filter)
            }
            noisyReceiverRegistered = true
        }
    }

    private fun unregisterNoisyReceiver() {
        if (noisyReceiverRegistered) {
            runCatching { unregisterReceiver(becomingNoisyReceiver) }
            noisyReceiverRegistered = false
        }
    }

    private fun releasePlayer() {
        isPrepared = false
        mediaPlayer?.let { player ->
            runCatching { player.stop() }
            runCatching { player.reset() }
            runCatching { player.release() }
        }
        mediaPlayer = null
    }

    private fun updateSessionMetadata(durationMs: Long) {
        val metadata = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, currentTitle)
            .putString(MediaMetadata.METADATA_KEY_AUTHOR, currentAuthor)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs)
            .build()
        mediaSession.setMetadata(metadata)
    }

    private fun updateMediaSessionState(playing: Boolean, positionMs: Long) {
        val state = if (playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED
        val actions = PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_STOP or
            PlaybackState.ACTION_SEEK_TO or
            PlaybackState.ACTION_REWIND or
            PlaybackState.ACTION_FAST_FORWARD
        val playbackState = PlaybackState.Builder()
            .setActions(actions)
            .setState(state, positionMs, if (playing) currentSpeed else 0f)
            .build()
        mediaSession.setPlaybackState(playbackState)
    }

    private fun notifyState() {
        val player = mediaPlayer
        val playing = player != null && isPrepared && runCatching { player.isPlaying }.getOrDefault(false)
        val pos = if (player != null && isPrepared) runCatching { player.currentPosition.toLong() }.getOrDefault(0L) else 0L
        val dur = if (player != null && isPrepared) runCatching { player.duration.toLong() }.getOrDefault(0L) else 0L
        if (AudioniaBridge.ensureLoaded()) {
            runCatching {
                AudioniaBridge.nativeOnPlaybackStateChanged(playing, pos, dur, currentSpeed)
            }
        }
    }

    private fun ensureNotificationChannel() {
        val manager = getSystemService(NotificationManager::class.java)
        val existing = manager.getNotificationChannel(CHANNEL_ID)
        if (existing == null) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                getString(R.string.playback_channel_name),
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = getString(R.string.playback_channel_description)
                setShowBadge(false)
            }
            manager.createNotificationChannel(channel)
        }
    }

    private fun parseMediaUri(raw: String): Uri {
        val trimmed = raw.trim()
        return if (trimmed.startsWith("/")) {
            Uri.fromFile(File(trimmed))
        } else {
            Uri.parse(trimmed)
        }
    }

    private fun titleFromUri(raw: String): String {
        val parsed = parseMediaUri(raw)
        return parsed.lastPathSegment?.substringAfterLast('/')?.ifBlank { "Audionia" } ?: "Audionia"
    }

    private fun stopForegroundSafely(removeNotification: Boolean) {
        runCatching {
            val flag = if (removeNotification) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH
            stopForeground(flag)
        }
    }

    private fun persistPlaybackState() {
        val prefs = getSharedPreferences(PLAYBACK_PREFS, Context.MODE_PRIVATE)
        prefs.edit()
            .putString(PREF_URI, currentUri)
            .putString(PREF_TITLE, currentTitle)
            .putString(PREF_AUTHOR, currentAuthor)
            .putLong(PREF_POSITION_MS, max(0L, lastKnownPositionMs))
            .putFloat(PREF_SPEED, currentSpeed.coerceIn(0.5f, 3.0f))
            .apply()
    }

    private fun restorePlaybackState() {
        val prefs = getSharedPreferences(PLAYBACK_PREFS, Context.MODE_PRIVATE)
        currentUri = prefs.getString(PREF_URI, "") ?: ""
        currentTitle = prefs.getString(PREF_TITLE, "Audionia")?.ifBlank { "Audionia" } ?: "Audionia"
        currentAuthor = prefs.getString(PREF_AUTHOR, "") ?: ""
        lastKnownPositionMs = max(0L, prefs.getLong(PREF_POSITION_MS, 0L))
        currentSpeed = prefs.getFloat(PREF_SPEED, 1.0f).coerceIn(0.5f, 3.0f)
    }

    private fun buildNotificationAction(
        iconRes: Int,
        title: String,
        intent: PendingIntent,
    ): Notification.Action = Notification.Action.Builder(
        Icon.createWithResource(this, iconRes),
        title,
        intent,
    ).build()

    private fun buildNotification(isPlaying: Boolean): Notification {
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, AudioniaActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val rewindIntent = servicePendingIntent(ACTION_REWIND, 1)
        val toggleIntent = servicePendingIntent(if (isPlaying) ACTION_PAUSE else ACTION_PLAY, 2)
        val forwardIntent = servicePendingIntent(ACTION_FORWARD, 3)

        val toggleLabel = if (isPlaying) getString(R.string.action_pause) else getString(R.string.action_play)
        val toggleIcon = if (isPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play

        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle(currentTitle)
            .setContentText(currentAuthor.ifBlank { getString(R.string.app_name) })
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentIntent(contentIntent)
            .setOngoing(isPlaying)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(buildNotificationAction(android.R.drawable.ic_media_rew, getString(R.string.action_rewind), rewindIntent))
            .addAction(buildNotificationAction(toggleIcon, toggleLabel, toggleIntent))
            .addAction(buildNotificationAction(android.R.drawable.ic_media_ff, getString(R.string.action_forward), forwardIntent))
            .setStyle(
                Notification.MediaStyle()
                    .setMediaSession(mediaSession.sessionToken)
                    .setShowActionsInCompactView(0, 1, 2),
            )
            .build()
    }

    private fun servicePendingIntent(action: String, requestCode: Int): PendingIntent {
        val intent = Intent(this, AudioniaAudioService::class.java).apply {
            this.action = action
        }
        return PendingIntent.getService(
            this,
            requestCode,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    override fun onDestroy() {
        cancelSleepTimer()
        mainHandler.removeCallbacks(progressTickRunnable)
        mediaPlayer?.let { player ->
            if (isPrepared) {
                lastKnownPositionMs = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
            }
        }
        persistPlaybackState()
        unregisterNoisyReceiver()
        abandonAudioFocus()
        releasePlayer()
        mediaSession.isActive = false
        mediaSession.release()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "AudioniaAudioService"
        private const val CHANNEL_ID = "audionia_playback"
        private const val NOTIFICATION_ID = 1001
        private const val PROGRESS_TICK_MS = 1000L

        const val PLAYBACK_PREFS = "audionia_playback_prefs"
        const val PREF_URI = "uri"
        const val PREF_TITLE = "title"
        const val PREF_AUTHOR = "author"
        const val PREF_POSITION_MS = "position_ms"
        const val PREF_SPEED = "speed"

        const val ACTION_LOAD_URI = "com.audionia.app.action.LOAD_URI"
        const val ACTION_PLAY = "com.audionia.app.action.PLAY"
        const val ACTION_PAUSE = "com.audionia.app.action.PAUSE"
        const val ACTION_TOGGLE = "com.audionia.app.action.TOGGLE"
        const val ACTION_REWIND = "com.audionia.app.action.REWIND"
        const val ACTION_FORWARD = "com.audionia.app.action.FORWARD"
        const val ACTION_SEEK = "com.audionia.app.action.SEEK"
        const val ACTION_SEEK_RELATIVE = "com.audionia.app.action.SEEK_RELATIVE"
        const val ACTION_SET_SPEED = "com.audionia.app.action.SET_SPEED"
        const val ACTION_SET_SLEEP_TIMER = "com.audionia.app.action.SET_SLEEP_TIMER"
        const val ACTION_STOP = "com.audionia.app.action.STOP"

        const val EXTRA_MEDIA_URI = "media_uri"
        const val EXTRA_TITLE = "title"
        const val EXTRA_AUTHOR = "author"
        const val EXTRA_POSITION_MS = "position_ms"
        const val EXTRA_SEEK_DELTA_MS = "seek_delta_ms"
        const val EXTRA_AUTO_PLAY = "auto_play"
        const val EXTRA_SPEED = "speed"
        const val EXTRA_SLEEP_DELAY_MS = "sleep_delay_ms"
    }
}
