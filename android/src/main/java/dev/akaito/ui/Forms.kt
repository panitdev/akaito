package dev.akaito.ui

import androidx.compose.animation.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import dev.akaito.colors
import dev.akaito.muted
import dev.akaito.t
import kotlinx.coroutines.delay

val appColors
    @Composable get() = MaterialTheme.colorScheme

@Composable
fun AppTheme(dark: Boolean, content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = remember(dark) { palette(dark) }) {
        ProvideTextStyle(Type.body, content)
    }
}

@Composable
fun Loading() {
    var show by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(150)
        show = true
    }
    if (!show) return
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Gap.s),
        ) {
            Symbol(Glyph.Starting, muted)
            Ink(t("Loading…", "불러오는 중…"), color = muted)
        }
    }
}

@Composable
fun Form(centered: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    Box(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()),
        contentAlignment = if (centered) Alignment.Center else Alignment.TopCenter,
    ) {
        Column(
            Modifier.widthIn(max = 440.dp).fillMaxWidth().padding(Gap.xl),
            verticalArrangement = Arrangement.spacedBy(Gap.l),
            content = content,
        )
    }
}

@Composable
fun FormError(message: String?) {
    AnimatedContent(
        message,
        transitionSpec = {
            (fadeIn(Motion.settle()) togetherWith fadeOut(Motion.settle())).using(
                SizeTransform { _, _ -> Motion.settle() }
            )
        },
        label = "field message",
    ) {
        if (it != null)
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                Notice(it, error = true)
            }
    }
}

@Composable
fun FormInput(
    value: String,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    enabled: Boolean = true,
    secret: Boolean = false,
    problem: String? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    minLines: Int = 1,
    maxLines: Int = 1,
    onChange: (String) -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    val outline by
        animateColorAsState(
            when {
                problem != null -> colors.error
                focused -> colors.primary
                else -> colors.outlineVariant
            },
            Motion.press(),
            label = "field outline",
        )
    val reveal = remember { BringIntoViewRequester() }
    LaunchedEffect(focused, problem) { if (focused) reveal.bringIntoView() }
    Column(Modifier.fillMaxWidth().bringIntoViewRequester(reveal)) {
        Ink(label, Modifier.padding(bottom = Gap.xs).clearAndSetSemantics {}, Type.label, muted)
        Field(
            value,
            label,
            modifier
                .fillMaxWidth()
                .onFocusChanged { focused = it.isFocused }
                .background(colors.surfaceContainerLow, Curve.small)
                .border(if (focused) 2.dp else 1.dp, outline, Curve.small)
                .padding(horizontal = Gap.m)
                .semantics { if (problem != null) error(problem) },
            placeholder = placeholder,
            singleLine = maxLines == 1,
            minLines = minLines,
            maxLines = maxLines,
            enabled = enabled,
            secret = secret,
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions,
            onChange = onChange,
        )
        FormError(problem)
    }
}
