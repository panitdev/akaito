package dev.akaito.ui

import androidx.compose.animation.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import dev.akaito.*
import kotlinx.coroutines.launch

val chatWidth = 640.dp

// Preserve exactly what was sent, including code delimiters. Links are
// selectable text, so opening an untrusted message never launches another app.
private val spans = Regex("```[\\s\\S]*?```|`[^`\\n]+`|https?://[^\\s<>`]+|(?m)^ {4}[^\\n]+")

@Composable
fun ChatBody(text: String, mine: Boolean) {
    val body =
        remember(text) {
            buildAnnotatedString {
                append(text)
                for (match in spans.findAll(text)) {
                    val style =
                        if (match.value.startsWith("http"))
                            SpanStyle(textDecoration = TextDecoration.Underline)
                        else SpanStyle(fontFamily = FontFamily.Monospace)
                    addStyle(style, match.range.first, match.range.last + 1)
                }
            }
        }
    val background = if (mine) colors.secondaryContainer else colors.surfaceVariant
    val ink = if (mine) colors.onSecondaryContainer else colors.onSurface
    SelectionContainer {
        BasicText(
            body,
            Modifier.padding(start = if (mine) Gap.xxl else 0.dp, end = if (mine) 0.dp else Gap.xxl)
                .background(background, Curve.medium)
                .padding(horizontal = Gap.l, vertical = Gap.s),
            style = Type.body.copy(color = ink),
        )
    }
}

@Composable
fun ChatIssue(issue: Issue, open: () -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .press(fullRow = true, shape = Curve.small, onClick = open)
            .border(1.dp, colors.outlineVariant, Curve.small)
            .padding(horizontal = Gap.m, vertical = Gap.s),
        horizontalArrangement = Arrangement.spacedBy(Gap.s),
    ) {
        Box(Modifier.padding(top = Gap.xs)) { StatusIcon(issue.displayStatus) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Gap.xs)) {
            IssueTitle(issue.id, issue.title, false)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Gap.s)) {
                Ink("#${issue.number}", style = Type.meta, color = muted)
                Crossfade(
                    issue.displayStatus,
                    animationSpec = Motion.settle(),
                    label = "linked issue status",
                ) {
                    Ink(label(it), style = Type.meta, color = statusTone(it))
                }
                Ink(
                    issue.worker?.name ?: t("No worker", "작업자 없음"),
                    style = Type.meta,
                    color = muted,
                )
            }
        }
    }
}

@Composable
fun LatestMessage(position: LazyListState) {
    val scope = rememberCoroutineScope()
    val away by remember(position) { derivedStateOf { position.canScrollBackward } }
    Box(Modifier.clipToBounds()) {
        AnimatedVisibility(
            visible = away,
            enter =
                expandVertically(Motion.settle(), Alignment.Top) +
                    slideInVertically(Motion.settle()) { it / 6 } +
                    fadeIn(Motion.settle()),
            exit =
                shrinkVertically(Motion.settle(), Alignment.Top) +
                    slideOutVertically(Motion.settle()) { it / 6 } +
                    fadeOut(Motion.settle()),
        ) {
            Action(t("Latest message", "최근 메시지"), icon = Glyph.Down) {
                scope.launch { position.animateScrollToItem(0) }
            }
        }
    }
}
