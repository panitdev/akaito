package dev.akaito

import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalConfiguration
import dev.akaito.ui.*
import java.util.Locale

class SpecimenActivity : ComponentActivity() {
    // Debug preview only. All labels are compiled into the app.
    @android.annotation.SuppressLint("AppBundleLocaleChanges")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars =
            SystemBarStyle.auto(0, 0) { resources ->
                intent.getBooleanExtra(
                    "dark",
                    resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
                        Configuration.UI_MODE_NIGHT_YES,
                )
            }
        enableEdgeToEdge(bars, bars)
        setContent {
            val configuration = LocalConfiguration.current
            val local = Configuration(configuration)
            intent.getStringExtra("language")?.let { local.setLocale(Locale.forLanguageTag(it)) }
            CompositionLocalProvider(LocalConfiguration provides local) {
                AkaitoTheme(intent.getBooleanExtra("dark", isSystemInDarkTheme())) {
                    Box(
                        Modifier.fillMaxSize()
                            .background(colors.surface)
                            .safeDrawingPadding()
                            .imePadding()
                    ) {
                        Specimen(intent.getIntExtra("rows", -1).coerceIn(-1, 500), ::finish)
                    }
                }
            }
        }
    }
}

private val statuses =
    listOf(
        "open",
        "in_progress",
        "in_review",
        "done",
        "canceled",
        "queued",
        "starting",
        "running",
        "waiting_approval",
        "canceling",
        "succeeded",
        "failed",
        "stopped",
        "interrupted",
        "unknown",
    )

@Composable
private fun Specimen(rows: Int, close: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    var sheet by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf("open") }
    var value by remember { mutableStateOf("") }
    var tab by remember { mutableStateOf(Screen.Board) }
    val title = t("Components", "구성 요소")
    val sample = t("Resume work after reconnecting", "다시 연결하면 작업 재개")
    val statusTitle = t("Status", "상태")
    BackHandler(menu) { menu = false }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.padding(bottom = barHeight)) {
            TopBar(title, close) { Tool(Glyph.Add, t("New issue", "새 이슈")) { sheet = true } }
            LazyColumn {
                if (rows < 0) {
                    item {
                        Column(
                            Modifier.padding(horizontal = Gap.l),
                            verticalArrangement = Arrangement.spacedBy(Gap.s),
                        ) {
                            Ink(sample, style = Type.title)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(Gap.s)) {
                                Action(statusTitle, solid = true) { sheet = true }
                                Action(t("Start", "시작"), icon = Glyph.Play) { status = "running" }
                                Action(t("Stop", "중지"), enabled = false) {}
                                Tool(Glyph.Refresh, t("Start fresh", "새로 시작"), enabled = false) {}
                            }
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(Gap.xs)) {
                                Chip(label(status), status = status) { sheet = true }
                                Chip("Juniper", Glyph.Worker)
                                Chip("orders-api", Glyph.Repo)
                            }
                            Entry {
                                Tool(Glyph.Mention, t("Mention someone", "멘션 추가")) {
                                    value += "@Juniper "
                                }
                                Field(value, t("Comment", "댓글"), Modifier.weight(1f)) { value = it }
                                Tool(
                                    Glyph.Send,
                                    t("Send", "보내기"),
                                    value.isNotBlank(),
                                    solid = true,
                                ) {
                                    value = ""
                                }
                            }
                            Notice(t("No issues yet.", "아직 이슈가 없습니다."))
                            Notice(Problem.Offline.text(), true) { status = "queued" }
                            TimelineItem(false) { By(Actor("lead", "coordinator", "Studio", "a")) }
                            TimelineItem(false) { By(Actor("worker", "worker", "Juniper", "a")) }
                            TimelineItem(true) { By(Actor("owner", "human", "Mina")) }
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(Gap.m),
                                verticalArrangement = Arrangement.spacedBy(Gap.m),
                            ) {
                                Glyph.entries.forEach { Symbol(it) }
                            }
                            Ink(statusTitle, style = Type.heading)
                        }
                    }
                }
                if (rows == 0)
                    item {
                        Box(Modifier.padding(Gap.xl)) {
                            Notice(t("No issues yet.", "아직 이슈가 없습니다."))
                        }
                    }
                items(if (rows < 0) statuses.size else rows, key = { it }) { i ->
                    val state = statuses[i % statuses.size]
                    IssueRow(
                        if (i % 8 == 0) listOf(sample, sample, sample).joinToString(" · ")
                        else sample,
                        state,
                        if (i % 2 == 0) "Juniper" else t("No worker", "작업자 없음"),
                        "#${i+1}",
                    ) {
                        status = state
                        sheet = true
                    }
                }
            }
        }
        ExpandedMenu(menu, { menu = false }) {
            Ink(t("Departments", "부서"), style = Type.heading)
            Choice("Studio", true) { menu = false }
            Choice("Backend", false) { menu = false }
        }
        Box(Modifier.align(Alignment.BottomCenter)) {
            BottomBar(
                tab,
                if (tab == Screen.Chat) 0 else 3,
                menu,
                {
                    tab = it
                    menu = false
                },
            ) {
                menu = !menu
            }
        }
    }
    Sheet(sheet, statusTitle, { sheet = false }) {
        statuses.forEach { state ->
            Choice(label(state), state == status, state) {
                status = state
                sheet = false
            }
        }
    }
}
