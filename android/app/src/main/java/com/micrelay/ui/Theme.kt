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

/** Paleta de Mic Relay: la misma de la app de la PC (papel crema + sello bermellón / laca negra). */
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
    paper = c(0xF2EEE6), panel = c(0xFCFAF6), panelHead = c(0xF5F1E9), field = c(0xFFFEFB),
    line = c(0xDED7CA), lineStrong = c(0xC3BAA9), rule = c(0x2B2925),
    ink = c(0x23211D), ink2 = c(0x5F594F), ink3 = c(0x8F8779),
    shu = c(0xC8402B), shuEdge = c(0x842819), onShu = c(0xFFF9F2), ai = c(0x2D4C74),
    okInk = c(0x2E6B45), okBg = c(0xE1EDE2), okDot = c(0x3E8C58),
    warnInk = c(0x86590D), warnBg = c(0xF6EACB), warnDot = c(0xD29A20),
    errInk = c(0xA1291E), errBg = c(0xF7E0DB), errDot = c(0xCC3B2C),
    idleInk = c(0x6A6358), idleBg = c(0xECE7DE), idleDot = c(0xA9A091),
    dark = false,
)

val DarkColors = MicColors(
    paper = c(0x1B1A18), panel = c(0x232220), panelHead = c(0x1F1E1C), field = c(0x181715),
    line = c(0x35322D), lineStrong = c(0x4A463F), rule = c(0xE7E0D3),
    ink = c(0xECE6DA), ink2 = c(0xABA395), ink3 = c(0x7E776C),
    shu = c(0xC9452E), shuEdge = c(0x7E2A1B), onShu = c(0xFFF6EE), ai = c(0x8EA8CB),
    okInk = c(0x8DC29C), okBg = c(0x1E2B22), okDot = c(0x5DAA74),
    warnInk = c(0xDDB35F), warnBg = c(0x30281A), warnDot = c(0xD7A030),
    errInk = c(0xEC8D7C), errBg = c(0x3A211C), errDot = c(0xDD5840),
    idleInk = c(0xABA395), idleBg = c(0x2A2825), idleDot = c(0x6E675D),
    dark = true,
)

val LocalMicColors = staticCompositionLocalOf { LightColors }

object Mic {
    val colors: MicColors
        @Composable @ReadOnlyComposable get() = LocalMicColors.current
}

@Composable
fun MicTheme(content: @Composable () -> Unit) {
    val colors = if (isSystemInDarkTheme()) DarkColors else LightColors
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
