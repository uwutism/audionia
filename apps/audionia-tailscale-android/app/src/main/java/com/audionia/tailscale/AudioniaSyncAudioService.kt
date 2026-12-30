package com.audionia.tailscale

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
import kotlin.math.max
import kotlin.math.min

/**
 * Foreground HTTP audio streaming service for Audionia Sync.
 * Supports Bearer Authorization headers and ?token= query URLs, start-position seeking
 * on prepare, PlaybackParams speed control, MediaSession, audio focus, and noisy pausing.
 */
class AudioniaSyncAudioService : Service() {
    inner class LocalBinder : Binder() {
        fun getService(): AudioniaSyncAudioService = this@AudioniaSyncAudioService
    }

    private val binder = LocalBinder()
    private val mainHandler = Handler(Looper.getMainLooper())

    private lateinit var audioManager: AudioManager
    private lateinit var mediaSession: MediaSession
    private var mediaPlayer: MediaPlayer? = null
    private var audioFocusRequest: AudioFocusRequest? = null

    private var currentUrl: String = ""
    private var currentToken: String = ""
    private var currentTitle: String = "Audionia Sync"
    private var currentAuthor: String = ""
    private var currentSpeed: Float = 1.0f
    private var lastKnownPositionMs: Long = 0L
    private var isPrepared: Boolean = false
    private var noisyReceiverRegistered: Boolean = false
    private var resumeOnFocusGain: Boolean = false

    private val progressTickRunnable = object : Runnable {
        override fun run() {
            val player = mediaPlayer
            if (player != null && isPrepared) {
                val playing = runCatching { player.isPlaying }.getOrDefault(false)
                val pos = runCatching { player.currentPosition.toLong() }.getOrDefault(0L)
                val dur = runCatching { player.duration.toLong() }.getOrDefault(0L)
                lastKnownPositionMs = pos
                updateMediaSessionState(playing, pos)
                if (AudioniaSyncBridge.ensureLoaded()) {
                    runCatching {
                        AudioniaSyncBridge.nativeOnPlaybackStateChanged(
                            playing,
                            pos,
                            dur,
                            currentSpeed,
                        )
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

        mediaSession = MediaSession(this, "AudioniaSyncMediaSession").apply {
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
            ACTION_LOAD_REMOTE -> {
                val url = intent.getStringExtra(EXTRA_MEDIA_URL)
                if (url.isNullOrBlank()) {
                    Log.w(TAG, "ACTION_LOAD_REMOTE called without media_url")
                    stopForegroundSafely(removeNotification = true)
                    return START_NOT_STICKY
                }
                val token = intent.getStringExtra(EXTRA_AUTH_TOKEN) ?: ""
                val title = intent.getStringExtra(EXTRA_TITLE) ?: "Audionia Sync"
                val author = intent.getStringExtra(EXTRA_AUTHOR) ?: ""
                val startPosMs = intent.getLongExtra(EXTRA_POSITION_MS, 0L)
                val autoPlay = intent.getBooleanExtra(EXTRA_AUTO_PLAY, true)
                startForeground(NOTIFICATION_ID, buildNotification(isPlaying = false))
                loadAndPrepareRemote(url, token, title, author, startPosMs, autoPlay)
            }
            ACTION_PLAY -> {
                startForeground(NOTIFICATION_ID, buildNotification(isPlaying = false))
                if (mediaPlayer != null && isPrepared) {
                    startPlayback()
                } else if (currentUrl.isNotBlank()) {
                    loadAndPrepareRemote(
                        currentUrl,
                        currentToken,
                        currentTitle,
                        currentAuthor,
                        lastKnownPositionMs,
                        autoPlay = true,
                    )
                } else {
                    notifyState()
                    stopForegroundSafely(removeNotification = false)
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
            ACTION_STOP -> stopPlayback()
        }
        return START_NOT_STICKY
    }

    private fun loadAndPrepareRemote(
        url: String,
        token: String,
        title: String,
        author: String,
        startPositionMs: Long,
        autoPlay: Boolean,
    ) {
        releasePlayer()
        currentUrl = url.trim()
        currentToken = token.trim()
        currentTitle = title.ifBlank { "Audionia Sync" }
        currentAuthor = author
        lastKnownPositionMs = max(0L, startPositionMs)
        isPrepared = false

        val headers = if (currentToken.isNotEmpty()) {
            mapOf("Authorization" to "Bearer $currentToken")
        } else {
            emptyMap()
        }

        try {
            val uri = Uri.parse(currentUrl)
            val player = MediaPlayer().apply {
                setAudioAttributes(
                    AudioAttributes.Builder()
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .build(),
                )
                setDataSource(this@AudioniaSyncAudioService, uri, headers)
                setOnPreparedListener { mp ->
                    isPrepared = true
                    if (lastKnownPositionMs > 0L) {
                        runCatching { mp.seekTo(lastKnownPositionMs.toInt()) }
                    }
                    applyPlaybackSpeed(mp, currentSpeed)
                    val durationMs = runCatching { mp.duration.toLong() }.getOrDefault(0L)
                    updateSessionMetadata(durationMs)
                    if (autoPlay) {
                        startPlayback()
                    } else {
                        updateMediaSessionState(false, lastKnownPositionMs)
                        notifyState()
                    }
                }
                setOnCompletionListener {
                    val dur = runCatching { duration.toLong() }.getOrDefault(0L)
                    lastKnownPositionMs = dur
                    updateMediaSessionState(false, dur)
                    unregisterNoisyReceiver()
                    abandonAudioFocus()
                    notifyState()
                    stopForegroundSafely(removeNotification = false)
                }
                setOnErrorListener { _, what, extra ->
                    Log.e(TAG, "MediaPlayer error what=$what extra=$extra")
                    isPrepared = false
                    unregisterNoisyReceiver()
                    abandonAudioFocus()
                    notifyState()
                    stopForegroundSafely(removeNotification = false)
                    true
                }
                prepareAsync()
            }
            mediaPlayer = player
        } catch (err: Exception) {
            Log.e(TAG, "Failed to prepare remote media stream", err)
            releasePlayer()
            unregisterNoisyReceiver()
            abandonAudioFocus()
            notifyState()
            stopForegroundSafely(removeNotification = false)
        }
    }

    private fun startPlayback() {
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

    private fun pausePlayback(keepForeground: Boolean = false) {
        mainHandler.removeCallbacks(progressTickRunnable)
        mediaPlayer?.let { player ->
            if (isPrepared && runCatching { player.isPlaying }.getOrDefault(false)) {
                runCatching { player.pause() }
            }
            val pos = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
            lastKnownPositionMs = pos
            updateMediaSessionState(false, pos)
        }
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

    private fun stopPlayback() {
        mainHandler.removeCallbacks(progressTickRunnable)
        unregisterNoisyReceiver()
        abandonAudioFocus()
        releasePlayer()
        updateMediaSessionState(false, 0L)
        stopForegroundSafely(removeNotification = true)
        stopSelf()
    }

    private fun seekTo(positionMs: Long) {
        val player = mediaPlayer ?: return
        if (!isPrepared) return
        val dur = runCatching { player.duration.toLong() }.getOrDefault(0L)
        val clamped = if (dur > 0L) max(0L, min(positionMs, dur)) else max(0L, positionMs)
        runCatching {
            player.seekTo(clamped.toInt())
            lastKnownPositionMs = clamped
            updateMediaSessionState(runCatching { player.isPlaying }.getOrDefault(false), clamped)
        }
        notifyState()
    }

    private fun seekRelative(deltaMs: Long) {
        val player = mediaPlayer ?: return
        if (!isPrepared) return
        val current = runCatching { player.currentPosition.toLong() }.getOrDefault(lastKnownPositionMs)
        seekTo(current + deltaMs)
    }

    private fun setPlaybackSpeed(speed: Float) {
        currentSpeed = speed.coerceIn(0.5f, 3.0f)
        mediaPlayer?.let { player ->
            if (isPrepared) {
                applyPlaybackSpeed(player, currentSpeed)
            }
        }
        notifyState()
    }

    private fun isPlaying(): Boolean =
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
        val pos = if (player != null && isPrepared) {
            runCatching { player.currentPosition.toLong() }.getOrDefault(0L)
        } else {
            lastKnownPositionMs
        }
        val dur = if (player != null && isPrepared) {
            runCatching { player.duration.toLong() }.getOrDefault(0L)
        } else {
            0L
        }
        if (AudioniaSyncBridge.ensureLoaded()) {
            runCatching {
                AudioniaSyncBridge.nativeOnPlaybackStateChanged(playing, pos, dur, currentSpeed)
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

    private fun stopForegroundSafely(removeNotification: Boolean) {
        runCatching {
            val flag = if (removeNotification) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH
            stopForeground(flag)
        }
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
            Intent(this, AudioniaSyncActivity::class.java),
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
        val intent = Intent(this, AudioniaSyncAudioService::class.java).apply {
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
        mainHandler.removeCallbacks(progressTickRunnable)
        unregisterNoisyReceiver()
        abandonAudioFocus()
        releasePlayer()
        mediaSession.isActive = false
        mediaSession.release()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "AudioniaSyncAudio"
        private const val CHANNEL_ID = "audionia_sync_playback"
        private const val NOTIFICATION_ID = 2001
        private const val PROGRESS_TICK_MS = 1000L

        const val ACTION_LOAD_REMOTE = "com.audionia.tailscale.action.LOAD_REMOTE"
        const val ACTION_PLAY = "com.audionia.tailscale.action.PLAY"
        const val ACTION_PAUSE = "com.audionia.tailscale.action.PAUSE"
        const val ACTION_TOGGLE = "com.audionia.tailscale.action.TOGGLE"
        const val ACTION_REWIND = "com.audionia.tailscale.action.REWIND"
        const val ACTION_FORWARD = "com.audionia.tailscale.action.FORWARD"
        const val ACTION_SEEK = "com.audionia.tailscale.action.SEEK"
        const val ACTION_SEEK_RELATIVE = "com.audionia.tailscale.action.SEEK_RELATIVE"
        const val ACTION_SET_SPEED = "com.audionia.tailscale.action.SET_SPEED"
        const val ACTION_STOP = "com.audionia.tailscale.action.STOP"

        const val EXTRA_MEDIA_URL = "media_url"
        const val EXTRA_AUTH_TOKEN = "auth_token"
        const val EXTRA_TITLE = "title"
        const val EXTRA_AUTHOR = "author"
        const val EXTRA_POSITION_MS = "position_ms"
        const val EXTRA_SEEK_DELTA_MS = "seek_delta_ms"
        const val EXTRA_AUTO_PLAY = "auto_play"
        const val EXTRA_SPEED = "speed"
    }
}
