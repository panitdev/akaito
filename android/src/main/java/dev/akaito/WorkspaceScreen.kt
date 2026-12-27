package dev.akaito

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.*
import androidx.compose.ui.platform.*
import dev.akaito.ui.*

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun WorkspaceScreen(room: Room, leave: () -> Unit, logout: () -> Unit) {
    val index = room.index
    val route = room.route
    var expanded by remember(route) { mutableStateOf(false) }
    val keyboard = LocalSoftwareKeyboardController.current
    val ime = WindowInsets.isImeVisible
    var department by remember { mutableStateOf(route.department) }
    LaunchedEffect(route) {
        if (route.department != null && route.screen != Screen.Issue) department = route.department
    }
    val current =
        index?.departments?.find { it.id == department } ?: index?.departments?.firstOrNull()
    val holder = rememberSaveableStateHolder()
    fun go(to: Route) {
        expanded = false
        keyboard?.hide()
        if (to == route) return
        if (to == room.backTarget) room.back()
        else room.navigate(to, reset = to.screen == Screen.Chat)
    }
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.padding(horizontal = Gap.l)) {
            room.error?.let { Notice(it.text(), true, room::refresh) }
            room.writeError?.let {
                Notice(it.text(), true) {
                    room.writeError = null
                    room.refresh()
                }
            }
            if (index?.partial == true) Notice(t("Only recent items shown", "최근 항목만 표시됩니다"))
        }
        Box(Modifier.weight(1f)) {
            if (index == null) {
                if (room.error == null) Loading()
            } else
                Pages(
                    route,
                    room.backTarget,
                    room::back,
                    { id -> index.issues.find { it.id == id }?.title },
                    { id ->
                        index.issues
                            .find { it.id == id }
                            ?.let { Route(Screen.Issue, it.department_id, id) }
                    },
                ) { target, frozen ->
                    holder.SaveableStateProvider(target.toString()) {
                        val dept = index.departments.find { it.id == target.department }
                        Box(
                            Modifier.fillMaxSize()
                                .then(
                                    if (target.screen == Screen.Issue) Modifier
                                    else Modifier.reserveBar()
                                )
                        ) {
                            when (target.screen) {
                                Screen.Chat ->
                                    if (dept != null)
                                        ThreadScreen(room, target, dept, room.cached(target))
                                    else
                                        Box(Modifier.padding(Gap.xl)) {
                                            Notice(
                                                t(
                                                    "Set up a department on the web, then refresh.",
                                                    "웹에서 부서를 설정한 후 새로고침하세요.",
                                                ),
                                                retry = room::refresh,
                                            )
                                        }
                                Screen.Issue -> IssueScreen(room, target, dept, room.cached(target))
                                else -> Board(room, target, dept, frozen)
                            }
                        }
                    }
                }
            // Register on opening so this runs before the page's Back handler.
            if (expanded) BackHandler { expanded = false }
            if (route.screen != Screen.Issue && !ime) {
                ExpandedMenu(expanded, { expanded = false }) {
                    Ink(
                        room.workspace.name,
                        Modifier.padding(horizontal = Gap.m),
                        style = Type.heading,
                    )
                    Ink(room.owner, Modifier.padding(horizontal = Gap.m), color = muted)
                    Choice(
                        t("All issues", "모든 이슈"),
                        route.screen == Screen.All,
                        icon = Glyph.Issues,
                    ) {
                        go(Route(Screen.All))
                    }
                    Ink(
                        t("Departments", "부서"),
                        Modifier.padding(horizontal = Gap.m, vertical = Gap.s),
                        Type.label,
                        muted,
                    )
                    index?.departments?.forEach { dept ->
                        Row(
                            Modifier.fillMaxWidth()
                                .press(fullRow = true) { go(Route(department = dept.id)) }
                                .padding(horizontal = Gap.m),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Gap.m),
                        ) {
                            Box(Modifier.width(Gap.xxl), contentAlignment = Alignment.Center) {
                                Mark(dept.coordinator)
                            }
                            Ink(dept.name, Modifier.weight(1f))
                            if (dept.active_runs > 0)
                                Ink(dept.active_runs.toString(), color = statusTone("running"))
                            if (route.department == dept.id) Symbol(Glyph.Check)
                        }
                    }
                    Ink(
                        t(
                            "Departments share access. Agents run as the daemon’s OS user.",
                            "부서는 접근 권한을 공유합니다. 에이전트는 데몬의 OS 사용자 권한으로 실행됩니다.",
                        ),
                        Modifier.padding(horizontal = Gap.m, vertical = Gap.s),
                        Type.meta,
                        muted,
                    )
                    Choice(
                        t("Switch workspace", "작업 공간 전환"),
                        false,
                        icon = Glyph.Workspace,
                        onClick = leave,
                    )
                    Choice(t("Sign out", "로그아웃"), false, icon = Glyph.Logout, onClick = logout)
                }
            }
            FloatingBar(route.screen != Screen.Issue) {
                BottomBar(
                    if (route.screen == Screen.Issue) room.backTarget?.screen ?: Screen.Board
                    else route.screen,
                    (index?.approvals?.size ?: 0) +
                        (index?.issues?.count { it.status == "in_review" } ?: 0),
                    expanded,
                    { screen ->
                        when (screen) {
                            Screen.Chat -> go(Route(department = current?.id))
                            Screen.Board ->
                                go(
                                    if (current == null || route.screen == Screen.All)
                                        Route(Screen.All)
                                    else Route(Screen.Board, current.id)
                                )
                            else -> go(Route(screen))
                        }
                    },
                ) {
                    expanded = !expanded
                }
            }
        }
    }
}
