package dev.akaito

import androidx.compose.animation.core.*
import dev.akaito.ui.Motion
import kotlin.math.abs
import org.junit.Assert.*
import org.junit.Test

class SpringTest {
    @Test
    fun frameBudgetsAndReversal() {
        for ((spec, budget) in
            listOf(
                Motion.press<Float>() to 120,
                Motion.travel<Float>() to 300,
                Motion.settle<Float>() to 300,
            )) {
            fun trajectory(from: Float, to: Float, speed: Float) =
                TargetBasedAnimation(spec, Float.VectorConverter, from, to, speed)
            val spring = trajectory(0f, 1f, 0f)
            var first = 0
            var peak = 0f
            var error = 0f
            for (ms in 16..512 step 16) {
                val time = ms * 1_000_000L
                val x = spring.getValueFromNanos(time)
                val v = spring.getVelocityVectorFromNanos(time).value
                if (x >= .95f && first == 0) first = ms
                peak = maxOf(peak, x)
                if (v < .01f) continue
                val reverse = trajectory(x, 0f, v)
                assertEquals(x, reverse.getValueFromNanos(0), .0001f)
                val next = reverse.getValueFromNanos(16_000_000)
                fun at(speed: Float) = trajectory(x, 0f, speed).getValueFromNanos(16_000_000)
                val measured = (next - at(0f)) / (at(1f) - at(0f))
                error = maxOf(error, abs((measured - v) / v))
                for (step in 1..24) {
                    val y = reverse.getValueFromNanos(step * 16_000_000L)
                    assertTrue("reverse $ms, step $step: $y", y in -.02f..1.02f)
                }
            }
            println(
                "stiffness ${spec.stiffness}, t95 $first ms, peak $peak, max speed error $error"
            )
            assertTrue(first in 1..budget)
            assertTrue(peak <= 1.02f)
            assertTrue(error <= .10f)
        }
    }
}
