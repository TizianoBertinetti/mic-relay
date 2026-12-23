package com.micrelay

import kotlin.math.pow

/** Calibración del sensor: matrices de XYZ al color del sensor (por filas) para dos luces de referencia. */
class SensorColor(val matrix1: FloatArray, val light1: Int, val matrix2: FloatArray, val light2: Int)

/** Balance de blancos a mano, en kelvin y tinte. */
internal object ManualColor {
    val KELVIN = 2000..10000

    /** Kelvin de las luces de referencia de Camera2 (mismos números que EXIF). Lo que no se conoce, luz de día. */
    private fun kelvinOf(light: Int): Float = when (light) {
        3, 17 -> 2856f
        2, 14 -> 4000f
        18 -> 4874f
        19 -> 6774f
        20 -> 5503f
        22 -> 7504f
        23 -> 5003f
        24 -> 3200f
        else -> 6504f
    }

    /** Coordenadas x, y de una luz de esa temperatura (aproximación de Kim et al. a la curva de Planck). */
    internal fun chromaticity(kelvin: Int): Pair<Double, Double> {
        val t = kelvin.coerceIn(KELVIN).toDouble()
        val x = if (t <= 4000) {
            -0.2661239e9 / t.pow(3) - 0.2343589e6 / t.pow(2) + 0.8776956e3 / t + 0.179910
        } else {
            -3.0258469e9 / t.pow(3) + 2.1070379e6 / t.pow(2) + 0.2226347e3 / t + 0.240390
        }
        val y = when {
            t <= 2222 -> -1.1063814 * x.pow(3) - 1.34811020 * x.pow(2) + 2.18555832 * x - 0.20219683
            t <= 4000 -> -0.9549476 * x.pow(3) - 1.37418593 * x.pow(2) + 2.09137015 * x - 0.16748867
            else -> 3.0817580 * x.pow(3) - 5.87338670 * x.pow(2) + 3.75112997 * x - 0.37001483
        }
        return x to y
    }

    /**
     * Ganancias de rojo, verde y azul para que esa luz se vea blanca. Entre las dos calibraciones se mezcla por la
     * inversa de la temperatura, como hace DNG. [tint] de -100 (verde) a 100 (magenta). Null si dan algo imposible.
     */
    fun gains(sensor: SensorColor, kelvin: Int, tint: Int): FloatArray? {
        val (k1, k2) = kelvinOf(sensor.light1) to kelvinOf(sensor.light2)
        val part = if (k1 == k2) 0f else ((1f / kelvin - 1f / k1) / (1f / k2 - 1f / k1)).coerceIn(0f, 1f)
        val (x, y) = chromaticity(kelvin)
        val xyz = doubleArrayOf(x / y, 1.0, (1 - x - y) / y)
        val seen = FloatArray(3) { row ->
            (0..2).sumOf { c ->
                val i = row * 3 + c
                (sensor.matrix1[i] + (sensor.matrix2[i] - sensor.matrix1[i]) * part) * xyz[c]
            }.toFloat()
        }
        if (seen.any { it <= 0.02f }) return null
        val green = 2f.pow(-tint.coerceIn(-100, 100) / 100f * 0.4f)
        val raw = floatArrayOf(seen[1] / seen[0], green, seen[1] / seen[2])
        // Las cámaras piden ganancias de 1 para arriba: se escala por la menor
        val least = raw.min()
        return FloatArray(3) { (raw[it] / least).coerceAtMost(8f) }
    }
}
