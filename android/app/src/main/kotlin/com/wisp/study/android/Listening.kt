package com.wisp.study.android

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.RenderersFactory
import androidx.media3.exoplayer.audio.MediaCodecAudioRenderer
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.extractor.ExtractorsFactory
import androidx.media3.extractor.wav.WavExtractor
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import com.wisp.study.remote.Peer
import com.wisp.study.remote.cacheScope
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Podcast
import com.wisp.study.remote.PodcastCache
import com.wisp.study.remote.Podcasts
import com.wisp.study.remote.Sound
import com.wisp.study.remote.final
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File

/**
 * 播客 as the phone plays it: one sound at a time, in a player that outlives the screens (they come and go, it plays
 * on with the screen off and the app in the background, [PodcastService] holding the media notification). The sound is
 * played while it comes from the computer ([Sound]): playback starts with the first part, waits when it catches up
 * with what came, and goes on by itself. A whole sound is kept in [cache] and plays again with no request. Where each
 * podcast was left is kept on the phone, never told to the computer.
 */
@OptIn(UnstableApi::class)
class Listening(private val context: Context, private val scope: CoroutineScope) {
    val cache = PodcastCache(File(context.cacheDir, "podcast"))
    private val prefs = context.getSharedPreferences("podcasts", Context.MODE_PRIVATE)

    /** The podcast in the player, playing or not; null when none was chosen since the app started, or it was stopped. */
    var now by mutableStateOf<Podcast?>(null); private set
    var playing by mutableStateOf(false); private set
    /** Meant to play: playing, or waiting for sound to play (the button shows pause). */
    var going by mutableStateOf(false); private set
    /** The player waits for sound: before the first part, or having caught up with what came. */
    var waiting by mutableStateOf(false); private set
    /** The second heard. */
    var position by mutableDoubleStateOf(0.0); private set
    /** The bytes of the sound here, and whether all of it is. */
    var held by mutableLongStateOf(0L); private set
    var whole by mutableStateOf(false); private set
    /** Why the sound does not come now: while it is tried again, and once it was given up ([givenUp]). */
    var problem by mutableStateOf<PeerError?>(null); private set
    var givenUp by mutableStateOf(false); private set
    /** Heard to its end. */
    var ended by mutableStateOf(false); private set
    var speed by mutableFloatStateOf(prefs.getFloat(SPEED, 1f).takeIf { it in SPEEDS } ?: 1f); private set
    /** The notification was tapped: the shell opens the player. */
    var toOpen by mutableStateOf(false)

    private var made: ExoPlayer? = null
    private var sound: Sound? = null
    private var peer: Peer? = null
    private var fetching: Job? = null
    private var ticking: Job? = null
    private var controller: ListenableFuture<MediaController>? = null
    private var savedAt = 0L

    /** The player, made on first use on the main thread; [PodcastService] gives it to the media session. */
    fun player(): ExoPlayer = made ?: make().also { made = it }

    private fun make(): ExoPlayer {
        // Only an audio renderer: the sound is PCM, and nothing else is ever played.
        val renderers = RenderersFactory { handler, _, audio, _, _ -> arrayOf(MediaCodecAudioRenderer(context, MediaCodecSelector.DEFAULT, handler, audio)) }
        val player = ExoPlayer.Builder(context, renderers)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_SPEECH).build(), true)
            .setHandleAudioBecomingNoisy(true)
            // The sound comes over the network while it plays with the screen off.
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .setSeekBackIncrementMs(STEP_MS)
            .setSeekForwardIncrementMs(STEP_MS)
            .build()
        player.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
                if (!isPlaying) saveLeft()
                tick()
            }

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                going = playWhenReady
            }

            override fun onPlaybackStateChanged(state: Int) {
                waiting = state == Player.STATE_BUFFERING
                if (state == Player.STATE_ENDED) {
                    ended = true
                    now?.let { saveLeft(it, it.seconds) }
                }
                tick()
            }

            // A seek from the notification or a headset while paused, when nothing ticks.
            override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
                if (now != null) position = newPosition.positionMs / 1000.0
            }

            override fun onPlayerError(error: PlaybackException) {
                playing = false
                waiting = false
                if (problem == null) problem = PeerError(PeerError.Code.FAILED, error.message)
                givenUp = true
            }
        })
        player.setPlaybackSpeed(speed)
        return player
    }

    /**
     * Plays [podcast]: at once when it is the one in the player, else in its place from where it was left. Its sound
     * comes from [peer] unless it is kept whole.
     */
    fun play(podcast: Podcast, peer: Peer) {
        val player = player()
        if (now?.key == podcast.key && this.peer === peer && !givenUp) {
            if (ended || player.playbackState == Player.STATE_ENDED) seek(0.0)
            player.play()
            return
        }
        stop()
        now = podcast
        this.peer = peer
        ended = false
        val sound = cache.open(podcast.sound, peer.cacheScope, podcast.bytes)
        this.sound = sound
        held = sound.held
        whole = sound.whole
        fetch(podcast, sound, peer)
        val start = Podcasts.resumeAt(left(podcast), podcast.seconds)
        position = start
        val item = MediaItem.Builder()
            .setMediaId(podcast.key)
            .setUri(Uri.parse("wisp-podcast://sound/${podcast.sound}"))
            .setMediaMetadata(
                MediaMetadata.Builder().setTitle(podcast.title.ifEmpty { context.getString(R.string.podcast) })
                    .setArtist(podcast.authors.ifEmpty { context.getString(R.string.podcast) })
                    .setAlbumTitle(podcast.libraryName.ifEmpty { null })
                    .setMediaType(MediaMetadata.MEDIA_TYPE_PODCAST_EPISODE)
                    .build()
            )
            .build()
        val source = ProgressiveMediaSource.Factory({ SoundSource(sound) }, ExtractorsFactory { arrayOf(WavExtractor()) }).createMediaSource(item)
        player.setMediaSource(source, (start * 1000).toLong())
        player.prepare()
        player.play()
        // Already meant to play (another sound played before), the player tells of no change: said here.
        going = true
        connect()
        tick()
    }

    fun pause() { made?.pause() }

    fun resume() {
        val player = made ?: return
        if (givenUp) return retry()
        if (player.playbackState == Player.STATE_ENDED) seek(0.0)
        ended = false
        player.play()
    }

    /** To [seconds] in the sound; a place whose bytes have not come is waited at until they do. */
    fun seek(seconds: Double) {
        val player = made ?: return
        val total = now?.seconds ?: return
        val to = seconds.coerceIn(0.0, maxOf(0.0, total - 0.1))
        ended = false
        player.seekTo((to * 1000).toLong())
        position = to
    }

    fun skip(by: Double) = seek(position + by)

    fun speed(to: Float) {
        speed = to
        prefs.edit().putFloat(SPEED, to).apply()
        made?.setPlaybackSpeed(to)
    }

    /** The sound gave up coming (or the player failed): taken up again where it is, from the bytes kept. */
    fun retry() {
        val podcast = now ?: return
        val sound = sound ?: return
        val peer = peer ?: return
        givenUp = false
        problem = null
        sound.resumed()
        fetch(podcast, sound, peer)
        made?.let { it.prepare(); it.play() }
    }

    /** Nothing plays: the player is emptied, the transfer stopped (what came is kept), the notification goes. */
    fun stop() {
        saveLeft()
        fetching?.cancel()
        fetching = null
        made?.let { it.stop(); it.clearMediaItems() }
        now = null
        sound = null
        peer = null
        playing = false
        going = false
        waiting = false
        problem = null
        givenUp = false
        held = 0
        whole = false
        controller?.let { MediaController.releaseFuture(it) }
        controller = null
    }

    /** The files of the sound in use, which clearing the cache leaves. */
    fun inUse(): Set<File> = setOfNotNull(sound?.file)

    /** Where [podcast] was left, in seconds; null when it was never played on this phone. */
    fun left(podcast: Podcast): Double? = prefs.getFloat(LEFT + podcast.key, -1f).takeIf { it >= 0 }?.toDouble()

    private fun saveLeft(podcast: Podcast? = now, at: Double? = null) {
        val podcast = podcast ?: return
        val player = made
        val seconds = at ?: (player?.currentPosition?.div(1000.0) ?: return)
        if (seconds <= 0 && left(podcast) == null) return
        prefs.edit().putFloat(LEFT + podcast.key, seconds.toFloat()).apply()
    }

    /** Takes the sound's rest from the computer, trying again after a break, a little later each time. */
    private fun fetch(podcast: Podcast, sound: Sound, peer: Peer) {
        fetching?.cancel()
        if (sound.whole) return
        fetching = scope.launch {
            var tries = 0
            while (isActive && !sound.whole) {
                try {
                    cache.fetch(sound, podcast.library, podcast.paper, podcast.sound, peer)
                    problem = null
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val error = e as? PeerError ?: PeerError(PeerError.Code.FAILED, e.message)
                    problem = error
                    tries++
                    if (error.final() || tries >= TRIES) {
                        givenUp = true
                        sound.failed(error)
                        return@launch
                    }
                    delay(minOf(30_000L, 1_000L shl tries))
                }
            }
            tick()
        }
    }

    /** Reads how the player stands, four times a second while it plays or waits, and keeps where it is now and then. */
    private fun tick() {
        if (ticking?.isActive == true) return
        ticking = scope.launch {
            while (isActive) {
                val player = made ?: break
                if (now != null) {
                    position = player.currentPosition / 1000.0
                    going = player.playWhenReady
                    sound?.let { held = it.held; whole = it.whole }
                }
                val busy = now != null && (player.isPlaying || player.playbackState == Player.STATE_BUFFERING || fetching?.isActive == true)
                if (player.isPlaying && System.currentTimeMillis() - savedAt > 5_000) {
                    savedAt = System.currentTimeMillis()
                    saveLeft()
                }
                if (!busy) break
                delay(250)
            }
        }
    }

    /** A controller of the session: it starts [PodcastService], which shows the notification while it plays. */
    private fun connect() {
        val was = controller
        // Kept while it is connecting or connected; one the service let go of (it was stopped) is made again.
        if (was != null && (!was.isDone || runCatching { was.get().isConnected }.getOrDefault(false))) return
        was?.let { MediaController.releaseFuture(it) }
        controller = MediaController.Builder(context, SessionToken(context, ComponentName(context, PodcastService::class.java))).buildAsync()
    }

    companion object {
        const val STEP_MS = 15_000L
        val SPEEDS = listOf(1f, 1.25f, 1.5f, 2f)
        private const val SPEED = "speed"
        private const val LEFT = "left/"
        /** How many breaks in a row before the sound is given up (a tap tries again). */
        private const val TRIES = 6
    }
}

/**
 * The player's reader of a [Sound] as it comes: blocks for bytes that have not come yet, so the player waits
 * (buffering) and goes on by itself. Read on the player's loading thread, which is interrupted when it is let go.
 */
@OptIn(UnstableApi::class)
private class SoundSource(private val sound: Sound) : BaseDataSource(false) {
    private var reader: Sound.Reader? = null
    private var uri: Uri? = null
    private var remaining = C.LENGTH_UNSET.toLong()

    override fun open(dataSpec: DataSpec): Long {
        uri = dataSpec.uri
        transferInitializing(dataSpec)
        reader = sound.reader(dataSpec.position)
        remaining = dataSpec.length
        transferStarted(dataSpec)
        // The length is the header's to say: the WAV extractor reads it.
        return dataSpec.length
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (remaining == 0L) return C.RESULT_END_OF_INPUT
        val want = if (remaining == C.LENGTH_UNSET.toLong()) length else minOf(length.toLong(), remaining).toInt()
        val n = reader?.read(buffer, offset, want) ?: return C.RESULT_END_OF_INPUT
        if (n < 0) return C.RESULT_END_OF_INPUT
        if (remaining != C.LENGTH_UNSET.toLong()) remaining -= n
        bytesTransferred(n)
        return n
    }

    override fun getUri(): Uri? = uri

    override fun close() {
        val was = reader
        reader = null
        uri = null
        if (was != null) {
            was.close()
            transferEnded()
        }
    }
}
