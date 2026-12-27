package dev.akaito.ui

import androidx.compose.animation.core.*
import androidx.compose.runtime.*
import androidx.compose.ui.MotionDurationScale
import kotlin.coroutines.coroutineContext

// Pages and sheets hand the spring their last displayed position and velocity.
// Animatable.snapTo clears velocity and animateTo spends the next frame at t=0.
internal class Kinetic(initial: Float) {
    var value by mutableFloatStateOf(initial)
        private set

    var velocity = 0f
        private set

    var running by mutableStateOf(false)
        private set

    fun hold(value: Float, velocity: Float = 0f) {
        this.value = value
        this.velocity = velocity
        running = false
    }

    suspend fun animateTo(target: Float) {
        val scale = coroutineContext[MotionDurationScale]
        val animation =
            TargetBasedAnimation(
                Motion.travel(.0005f),
                Float.VectorConverter,
                value,
                target,
                velocity,
            )
        running = true
        var start: Long? = null
        while ((scale?.scaleFactor ?: 1f) > 0f) {
            val finished = withFrameNanos { frame ->
                // Count one 60 Hz interval on hand-off. Never charge a cold
                // composition or measure to the first visible step.
                val origin = start ?: (frame - 16_000_000L).also { start = it }
                val elapsed = ((frame - origin) / (scale?.scaleFactor ?: 1f)).toLong()
                value = animation.getValueFromNanos(elapsed).coerceIn(0f, 1f)
                velocity = animation.getVelocityVectorFromNanos(elapsed).value
                animation.isFinishedFromNanos(elapsed) ||
                    value == target ||
                    (kotlin.math.abs(value - target) < .0015f && kotlin.math.abs(velocity) < .1f)
            }
            if (finished) break
        }
        hold(target)
    }
}
