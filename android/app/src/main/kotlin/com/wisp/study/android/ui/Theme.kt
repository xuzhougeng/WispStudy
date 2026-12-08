package com.wisp.study.android.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * Material 3 kept quiet (docs/dev/design.md, 五条理念): one accent, the library's violet, on neutral grounds; no
 * colour from the wallpaper, no tinted surfaces, layers told apart by a lighter or darker ground and thin lines.
 */
@Immutable
data class Wisp(
    val accent: Color,
    val ink: Color,
    val muted: Color,
    val line: Color,
    /** The grey of a question's bubble and of a quiet card. */
    val bubble: Color,
    val ground: Color,
    val sheet: Color,
    val here: Color,
    val away: Color,
    val gone: Color,
    val warn: Color,
    val dark: Boolean,
)

private val Light = Wisp(
    accent = Color(0xFF5B4BC4), ink = Color(0xFF1F1D1A), muted = Color(0xFF6B665F), line = Color(0xFFE6E2DC),
    bubble = Color(0xFFEFECE8), ground = Color(0xFFFBFAF8), sheet = Color(0xFFFFFFFF),
    here = Color(0xFF2E9E5B), away = Color(0xFFD9822B), gone = Color(0xFFC8453B), warn = Color(0xFFB4541A), dark = false,
)

private val Dark = Wisp(
    accent = Color(0xFFA78BFA), ink = Color(0xFFECE8E1), muted = Color(0xFFA39D94), line = Color(0xFF34322F),
    bubble = Color(0xFF2B2926), ground = Color(0xFF161514), sheet = Color(0xFF1E1D1B),
    here = Color(0xFF4CC27E), away = Color(0xFFE8A050), gone = Color(0xFFE5675C), warn = Color(0xFFE8A050), dark = true,
)

val LocalWisp = staticCompositionLocalOf { Light }

@Composable
fun WispTheme(content: @Composable () -> Unit) {
    val wisp = if (isSystemInDarkTheme()) Dark else Light
    val scheme = if (wisp.dark) darkColorScheme(
        primary = wisp.accent, onPrimary = Color(0xFF1A1530), secondary = wisp.accent, onSecondary = Color(0xFF1A1530),
        background = wisp.ground, onBackground = wisp.ink, surface = wisp.ground, onSurface = wisp.ink,
        surfaceVariant = wisp.bubble, onSurfaceVariant = wisp.muted, outline = wisp.line, outlineVariant = wisp.line,
        surfaceContainer = wisp.sheet, surfaceContainerLow = wisp.sheet, surfaceContainerHigh = wisp.sheet, surfaceContainerHighest = wisp.bubble,
        surfaceContainerLowest = wisp.ground, surfaceTint = Color.Transparent, error = wisp.gone, primaryContainer = wisp.bubble, onPrimaryContainer = wisp.ink,
        secondaryContainer = wisp.bubble, onSecondaryContainer = wisp.ink,
    ) else lightColorScheme(
        primary = wisp.accent, onPrimary = Color.White, secondary = wisp.accent, onSecondary = Color.White,
        background = wisp.ground, onBackground = wisp.ink, surface = wisp.ground, onSurface = wisp.ink,
        surfaceVariant = wisp.bubble, onSurfaceVariant = wisp.muted, outline = wisp.line, outlineVariant = wisp.line,
        surfaceContainer = wisp.sheet, surfaceContainerLow = wisp.sheet, surfaceContainerHigh = wisp.sheet, surfaceContainerHighest = wisp.bubble,
        surfaceContainerLowest = wisp.ground, surfaceTint = Color.Transparent, error = wisp.gone, primaryContainer = wisp.bubble, onPrimaryContainer = wisp.ink,
        secondaryContainer = wisp.bubble, onSecondaryContainer = wisp.ink,
    )
    androidx.compose.runtime.CompositionLocalProvider(LocalWisp provides wisp, androidx.compose.material3.LocalContentColor provides wisp.ink) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}

val wisp: Wisp @Composable get() = LocalWisp.current
