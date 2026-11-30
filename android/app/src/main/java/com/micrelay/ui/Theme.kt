package com.micrelay.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Paleta moderna de Mic Relay (claro cálido / estudio oscuro con acento bermellón). */
data class MicColors(
    val paper: Color, val panel: Color, val panelHead: Color, val field: Color,
    val line: Color, val lineStrong: Color, val rule: Color,
    val ink: Color, val ink2: Color, val ink3: Color,
    val shu: Color, val shuEdge: Color, val onShu: Color, val ai: Color,
    val okInk: Color, val okBg: Color, val okDot: Color,
    val warnInk: Color, val warnBg: Color, val warnDot: Color,
    val errInk: Color, val errBg: Color, val errDot: Color,
    val idleInk: Color, val idleBg: Color, val idleDot: Color,
    val dark: Boolean,
)

private fun c(hex: Long) = Color(0xFF000000 or hex)

val LightColors = MicColors(
    paper = c(0xF5F3EF), panel = c(0xFFFFFF), panelHead = c(0xF8F6F2), field = c(0xF2EFEA),
    line = c(0xE6E1D8), lineStrong = c(0xCFC8BC), rule = c(0x23211D),
    ink = c(0x181715), ink2 = c(0x5A554D), ink3 = c(0x8C857B),
    shu = c(0xD9482B), shuEdge = c(0xA6331C), onShu = c(0xFFFFFF), ai = c(0x2B5797),
    okInk = c(0x1E6B42), okBg = c(0xE4F5EB), okDot = c(0x26A65B),
    warnInk = c(0x8A5A0A), warnBg = c(0xFDF1D6), warnDot = c(0xE5A01D),
    errInk = c(0xA8281D), errBg = c(0xFCE5E2), errDot = c(0xDC3E2E),
    idleInk = c(0x666057), idleBg = c(0xEEEAE3), idleDot = c(0xA59E92),
    dark = false,
)

val DarkColors = MicColors(
    paper = c(0x101012), panel = c(0x19191D), panelHead = c(0x1E1E23), field = c(0x131316),
    line = c(0x292930), lineStrong = c(0x3C3C46), rule = c(0xECE8E1),
    ink = c(0xF3F1EC), ink2 = c(0xA3A09A), ink3 = c(0x706D68),
    shu = c(0xE04F33), shuEdge = c(0xB33720), onShu = c(0xFFFFFF), ai = c(0x7AA7E8),
    okInk = c(0x6EE7B7), okBg = c(0x132A21), okDot = c(0x34D399),
    warnInk = c(0xFCD34D), warnBg = c(0x2B2312), warnDot = c(0xF59E0B),
    errInk = c(0xFCA5A5), errBg = c(0x2F1616), errDot = c(0xEF4444),
    idleInk = c(0x9E9B95), idleBg = c(0x232329), idleDot = c(0x686560),
    dark = true,
)

val LocalMicColors = staticCompositionLocalOf { DarkColors }

object Mic {
    val colors: MicColors
        @Composable @ReadOnlyComposable get() = LocalMicColors.current
}

@Composable
fun MicTheme(darkTheme: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val colors = if (darkTheme) DarkColors else LightColors
    val scheme = if (colors.dark) {
        darkColorScheme(
            primary = colors.shu, onPrimary = colors.onShu, background = colors.paper, onBackground = colors.ink,
            surface = colors.panel, onSurface = colors.ink, outline = colors.lineStrong,
        )
    } else {
        lightColorScheme(
            primary = colors.shu, onPrimary = colors.onShu, background = colors.paper, onBackground = colors.ink,
            surface = colors.panel, onSurface = colors.ink, outline = colors.lineStrong,
        )
    }
    CompositionLocalProvider(LocalMicColors provides colors) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}
