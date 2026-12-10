package com.wisp.study.android

import android.app.PendingIntent
import android.content.Intent
import android.os.Bundle
import androidx.annotation.OptIn
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionError
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture

/**
 * The media session of 播客 ([Listening]'s player): the notification with play and pause, 15 s back and forward and
 * the place in the sound, the lock screen's and a headset's controls. Media3 keeps it a foreground service of type
 * `mediaPlayback` while the sound plays, so it goes on with the screen off and the app in the background. The media
 * notification needs no permission of the person's (Android 13 exempts media sessions from `POST_NOTIFICATIONS`).
 */
@OptIn(UnstableApi::class)
class PodcastService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val listening = (application as WispApp).state.listening
        // 15 s back and forward in the places of previous and next (there is one sound, nothing before or after it):
        // as commands of the session's own, which the system's media controls show; a player's command they do not.
        val back = CommandButton.Builder(CommandButton.ICON_SKIP_BACK_15).setSessionCommand(BACK)
            .setDisplayName(getString(R.string.back_15)).setSlots(CommandButton.SLOT_BACK).build()
        val forward = CommandButton.Builder(CommandButton.ICON_SKIP_FORWARD_15).setSessionCommand(FORWARD)
            .setDisplayName(getString(R.string.forward_15)).setSlots(CommandButton.SLOT_FORWARD).build()
        // A tap on the notification opens the player.
        val open = Intent(this, MainActivity::class.java).setAction(OPEN).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        session = MediaSession.Builder(this, listening.player())
            .setMediaButtonPreferences(listOf(back, forward))
            .setCallback(Callback)
            .setSessionActivity(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    /** The app swiped away while nothing plays: the service goes with it. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        val player = session?.player
        if (player == null || !player.playWhenReady || player.mediaItemCount == 0 || player.playbackState == Player.STATE_ENDED) stopSelf()
    }

    override fun onDestroy() {
        // The player is the app's ([Listening]); only the session goes.
        session?.release()
        session = null
        super.onDestroy()
    }

    /** What a controller may do: the session's two commands, and the player's but previous and next. */
    private object Callback : MediaSession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult =
            MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon().add(BACK).add(FORWARD).build())
                .setAvailablePlayerCommands(
                    MediaSession.ConnectionResult.DEFAULT_PLAYER_COMMANDS.buildUpon()
                        .removeAll(Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM, Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
                        .build()
                )
                .build()

        override fun onCustomCommand(session: MediaSession, controller: MediaSession.ControllerInfo, customCommand: SessionCommand, args: Bundle): ListenableFuture<SessionResult> {
            when (customCommand.customAction) {
                BACK.customAction -> session.player.seekBack()
                FORWARD.customAction -> session.player.seekForward()
                else -> return Futures.immediateFuture(SessionResult(SessionError.ERROR_NOT_SUPPORTED))
            }
            return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
        }
    }

    companion object {
        /** The intent of the notification tapped. */
        const val OPEN = "com.wisp.study.android.OPEN_PODCAST"
        private val BACK = SessionCommand("com.wisp.study.android.BACK_15", Bundle.EMPTY)
        private val FORWARD = SessionCommand("com.wisp.study.android.FORWARD_15", Bundle.EMPTY)
    }
}
