package dev.akaito.ui

import androidx.compose.animation.core.*
import androidx.compose.foundation.background
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import androidx.compose.ui.zIndex

object Gap {
    val xs = 4.dp
    val s = 8.dp
    val m = 12.dp
    val l = 16.dp
    val xl = 20.dp
    val xxl = 24.dp
}

object Curve {
    val small = RoundedCornerShape(10.dp)
    val medium = RoundedCornerShape(16.dp)
    val large = RoundedCornerShape(28.dp)
}

object Type {
    val title =
        TextStyle(
            fontSize = 25.sp,
            lineHeight = 31.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-.5).sp,
        )
    val heading =
        TextStyle(
            fontSize = 20.sp,
            lineHeight = 26.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-.3).sp,
        )
    val body = TextStyle(fontSize = 16.sp, lineHeight = 23.sp)
    val label = TextStyle(fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium)
    val meta = TextStyle(fontSize = 13.sp, lineHeight = 18.sp)
}

fun palette(dark: Boolean): ColorScheme {
    fun tone(day: Long, night: Long) = Color(if (dark) night else day)
    val paper = tone(0xfffffdfc, 0xff151313)
    val ink = tone(0xff211e1d, 0xfff5f1ef)
    val soft = tone(0xfff3f1ef, 0xff272524)
    val raised = tone(0xffffffff, 0xff242221)
    val secondary = tone(0xff615e5c, 0xffbab5b2)
    val line = tone(0xffe4e1de, 0xff403c39)
    val amber = tone(0xff895502, 0xffffcd76)
    val alert = tone(0xff98274e, 0xffffb1c9)
    val blue = tone(0xffe5efff, 0xff202f4a)
    val navy = tone(0xff18253a, 0xffe5efff)
    return lightColorScheme(
        primary = ink,
        onPrimary = paper,
        primaryContainer = tone(0xffeeebe8, 0xff484442),
        onPrimaryContainer = ink,
        inversePrimary = paper,
        secondary = secondary,
        onSecondary = paper,
        secondaryContainer = blue,
        onSecondaryContainer = navy,
        tertiary = amber,
        onTertiary = paper,
        tertiaryContainer = tone(0xfffff2d8, 0xff44301a),
        onTertiaryContainer = amber,
        background = paper,
        onBackground = ink,
        surface = paper,
        onSurface = ink,
        surfaceVariant = soft,
        onSurfaceVariant = secondary,
        surfaceTint = paper,
        inverseSurface = ink,
        inverseOnSurface = paper,
        error = alert,
        onError = paper,
        errorContainer = tone(0xffffe4ed, 0xff431529),
        onErrorContainer = alert,
        outline = tone(0xff837a79, 0xff978e8e),
        outlineVariant = line,
        scrim = Color.Black,
        surfaceBright = raised,
        surfaceDim = soft,
        surfaceContainerLowest = paper,
        surfaceContainerLow = raised,
        surfaceContainer = soft,
        surfaceContainerHigh = raised,
        surfaceContainerHighest = line,
    )
}

/** The thread in the logo, the one red in the app. */
fun logoThread(dark: Boolean) = Color(if (dark) 0xfffb5f64 else 0xffd7253a)

object Motion {
    fun <T> press() = spring<T>(1f, 1800f)

    fun <T> travel(threshold: T? = null) = spring<T>(.94f, 540f, threshold)

    fun <T> settle() = spring<T>(1f, 850f)
}

@Composable
fun Modifier.reorder(scope: LazyItemScope, inFront: Boolean = false): Modifier {
    val moving = with(scope) { animateItem(Motion.settle(), Motion.travel(), Motion.settle()) }
    return if (inFront) moving.zIndex(1f).background(MaterialTheme.colorScheme.surface) else moving
}
