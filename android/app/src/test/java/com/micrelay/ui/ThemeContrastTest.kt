package com.micrelay.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeContrastTest {
    private fun ratio(a: Color, b: Color): Float {
        val (light, dark) = listOf(a.luminance(), b.luminance()).sortedDescending()
        return (light + 0.05f) / (dark + 0.05f)
    }

    @Test
    fun textPairsMeetWcagAa() {
        listOf(LightColors, DarkColors).forEach { c ->
            val pairs = mapOf(
                "ink/paper" to (c.ink to c.paper),
                "ink2/panel" to (c.ink2 to c.panel),
                "ink3/panel" to (c.ink3 to c.panel),
                "ink3/paper" to (c.ink3 to c.paper),
                "ink3/field" to (c.ink3 to c.field),
                "onShu/shu" to (c.onShu to c.shu),
                "shuText/panel" to (c.shuText to c.panel),
                "ok" to (c.okInk to c.okBg),
                "warn" to (c.warnInk to c.warnBg),
                "err" to (c.errInk to c.errBg),
                "idle" to (c.idleInk to c.idleBg),
            )
            pairs.forEach { (name, pair) ->
                val value = ratio(pair.first, pair.second)
                assertTrue("$name dark=${c.dark}: $value", value >= 4.5f)
            }
        }
    }
}
