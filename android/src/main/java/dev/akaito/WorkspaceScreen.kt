package dev.akaito

import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.*

@Composable
fun WorkspaceScreen(room: Room, leave: () -> Unit, logout: () -> Unit) {
    val nav = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current
    BackHandler(nav.isOpen || room.canGoBack) {
        if (nav.isOpen) scope.launch { nav.close() } else room.back()
    }
    val index = room.index
    ModalNavigationDrawer(
        drawerState = nav,
        drawerContent = {
            ModalDrawerSheet(
                modifier = Modifier.widthIn(max = 310.dp),
                drawerContainerColor = colors.surface,
            ) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(room.workspace.name, style = MaterialTheme.typography.titleLarge)
                    Text(room.owner, color = muted)
                    fun go(target: Route) {
                        room.navigate(target, reset = target.screen == Screen.Chat)
                        scope.launch { nav.close() }
                    }
                    NavigationDrawerItem(
                        { Text(t("Needs you", "내 확인 필요")) },
                        room.route.screen == Screen.Inbox,
                        { go(Route(Screen.Inbox)) },
                        badge = {
                            Text(
                                ((index?.approvals?.size ?: 0) +
                                        (index?.issues?.count { it.status == "in_review" } ?: 0))
                                    .toString(),
                                color = colors.onTertiaryContainer,
                            )
                        },
                    )
                    NavigationDrawerItem(
                        { Text(t("All issues", "모든 이슈")) },
                        room.route.screen == Screen.All,
                        { go(Route(Screen.All)) },
                    )
                    HorizontalDivider()
                    Text(t("Departments", "부서"), color = muted, style = small)
                    index?.departments?.forEach { dept ->
                        NavigationDrawerItem(
                            { Text(dept.name) },
                            room.route.department == dept.id,
                            { go(Route(department = dept.id)) },
                            icon = { Mark(dept.coordinator) },
                            badge = { if (dept.active_runs > 0) Text(dept.active_runs.toString()) },
                        )
                    }
                    Text(
                        t(
                            "Departments share access. Agents run as the daemon’s OS user.",
                            "부서는 접근 권한을 공유합니다. 에이전트는 데몬의 OS 사용자 권한으로 실행됩니다.",
                        ),
                        style = small,
                        color = muted,
                    )
                    TextButton(leave) { Text(t("Switch workspace", "작업 공간 전환")) }
                    TextButton(logout) { Text(t("Sign out", "로그아웃")) }
                }
            }
        },
    ) {
        Column(Modifier.fillMaxSize()) {
            val open = {
                keyboard?.hide()
                scope.launch { nav.open() }
                Unit
            }
            room.error?.let { Failure(it, room::refresh) }
            room.writeError?.let {
                Failure(it) {
                    room.writeError = null
                    room.refresh()
                }
            }
            if (index?.partial == true)
                Text(t("Only recent items shown", "최근 항목만 표시됩니다"), style = small)
            if (index == null) {
                Menu(open)
                if (room.error == null) Loading()
                return@Column
            }
            SharedTransitionLayout(Modifier.fillMaxSize()) {
                CompositionLocalProvider(LocalShared provides this) {
                    val distance = with(LocalDensity.current) { 16.dp.roundToPx() }
                    AnimatedContent(
                        room.route,
                        transitionSpec = {
                            val delta =
                                if (targetState.screen.ordinal > initialState.screen.ordinal)
                                    distance
                                else -distance
                            (slideInHorizontally(move()) { delta } + fadeIn(change())) togetherWith
                                (slideOutHorizontally(move()) { -delta } + fadeOut(change()))
                        },
                        label = "navigation",
                    ) { target ->
                        CompositionLocalProvider(LocalScene provides this) {
                            val dept = index.departments.find { it.id == target.department }
                            val detail = room.cached(target)
                            when (target.screen) {
                                Screen.Chat ->
                                    if (dept != null) ThreadScreen(room, target, dept, detail, open)
                                    else
                                        Column {
                                            Menu(open)
                                            Text(
                                                t(
                                                    "Set up a department on the web, then refresh.",
                                                    "웹에서 부서를 설정한 후 새로고침하세요.",
                                                ),
                                                Modifier.padding(20.dp),
                                            )
                                            TextButton(room::refresh) { Text(t("Refresh", "새로고침")) }
                                        }
                                Screen.Issue -> ThreadScreen(room, target, dept, detail, open)
                                else -> Board(room, target, dept, open)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun Menu(open: () -> Unit) {
    val text = t("Open navigation", "탐색 열기")
    IconButton(
        onClick = open,
        modifier = Modifier.size(48.dp).semantics { contentDescription = text },
    ) {
        Text("☰", fontSize = 20.sp)
    }
}

@Composable
fun Back(room: Room) {
    val text = t("Back", "뒤로")
    IconButton(
        room::back,
        modifier = Modifier.size(48.dp).semantics { contentDescription = text },
    ) {
        Text("←", fontSize = 22.sp)
    }
}

@Composable
fun Board(room: Room, target: Route, dept: Department?, open: () -> Unit) {
    val index = room.index ?: return
    var newIssue by remember { mutableStateOf(false) }
    val inbox = target.screen == Screen.Inbox
    var filter by remember { mutableStateOf(dept?.id) }
    val approvals = (room.recentDecisions.values + index.approvals).distinctBy { it.id }
    val shown = index.issues.filter { filter == null || it.department_id == filter }
    val headings = listOf(t("Needs you", "내 확인 필요"), t("Working", "진행 중"), t("Done", "완료"))
    val grouped =
        shown.groupBy {
            if (inbox && approvals.any { request -> request.issue_id == it.id }) 0
            else
                when (it.displayStatus) {
                    "waiting_approval",
                    "in_review" -> 0
                    "done",
                    "canceled" -> 2
                    else -> 1
                }
        }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(end = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (target.screen == Screen.Board) Back(room) else Menu(open)
            Text(
                when (target.screen) {
                    Screen.Inbox -> headings[0]
                    Screen.All -> t("All issues", "모든 이슈")
                    else -> t("Issues", "이슈")
                },
                Modifier.weight(1f),
                style = MaterialTheme.typography.titleMedium,
            )
            if (!inbox && index.departments.isNotEmpty())
                OutlinedButton({ newIssue = true }) { Text(t("+ New issue", "+ 새 이슈")) }
        }
        HorizontalDivider()
        if (target.screen == Screen.All) {
            var menu by remember { mutableStateOf(false) }
            Box {
                TextButton({ menu = true }) {
                    Text(
                        (index.departments.find { it.id == filter }?.name
                            ?: t("All departments", "모든 부서")) + " ▾"
                    )
                }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem(
                        { Text(t("All departments", "모든 부서")) },
                        {
                            menu = false
                            filter = null
                        },
                    )
                    index.departments.forEach { item ->
                        DropdownMenuItem(
                            { Text(item.name) },
                            {
                                menu = false
                                filter = item.id
                            },
                        )
                    }
                }
            }
        }
        val pending = approvals.filter { it.issue_id == null }
        LazyColumn(
            Modifier.fillMaxSize(),
            state = room.positions.getOrPut(target) { LazyListState() },
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (inbox) {
                items(pending, key = { it.id }) { approval ->
                    index.departments
                        .find { it.id == approval.department_id }
                        ?.let { requester ->
                            if (approval.actor_id == requester.coordinator.id) {
                                By(requester.coordinator)
                                ApprovalCard(room, approval, true)
                                TextButton({ room.navigate(Route(department = requester.id)) }) {
                                    Text(t("Open chat", "대화 열기"))
                                }
                            }
                        }
                }
            }
            for (group in (if (inbox) listOf(0) else headings.indices.toList())) {
                val issues = grouped[group] ?: continue
                if (!inbox) item { Text(headings[group], style = small, color = muted) }
                items(issues, key = { it.id }) { issue ->
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        IssueCard(room, issue)
                        if (inbox) {
                            issue.latest_run?.let { run ->
                                approvals
                                    .filter { it.matches(run, issue.department_id, issue.id) }
                                    .forEach { approval ->
                                        By(
                                            run.actor,
                                            run.initiated_by,
                                            department = issue.department_name,
                                        )
                                        ApprovalCard(
                                            room,
                                            approval,
                                            run.status == "waiting_approval",
                                        )
                                    }
                            }
                            if (issue.status == "in_review")
                                OutlinedButton(
                                    { room.status(issue, "done") },
                                    enabled = !room.busy,
                                ) {
                                    Text(t("Mark done", "완료로 표시"))
                                }
                        }
                    }
                }
            }
            if (if (inbox) pending.isEmpty() && grouped[0].isNullOrEmpty() else shown.isEmpty())
                item {
                    Text(
                        if (inbox) t("Nothing needs your attention.", "확인할 항목이 없습니다.")
                        else t("No issues yet.", "아직 이슈가 없습니다."),
                        color = muted,
                    )
                }
        }
    }
    if (newIssue)
        CreateIssue(
            room,
            index.departments.firstOrNull { filter == null || it.id == filter } ?: return,
        ) {
            newIssue = false
        }
}

fun Room.status(issue: Issue, status: String) =
    act(payload("action" to "set_status", "issue_id" to issue.id, "status" to status))

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CreateIssue(room: Room, initial: Department, close: () -> Unit) {
    var dept by remember { mutableStateOf(initial) }
    var menu by remember { mutableStateOf(false) }
    val subject = "new-title:" + dept.id
    val message = "new-body:" + dept.id
    val title = room.drafts[subject].orEmpty()
    val body = room.drafts[message].orEmpty()
    ModalBottomSheet(close, containerColor = colors.surface) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(16.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("New issue", "새 이슈"), style = MaterialTheme.typography.titleLarge)
            Box {
                TextButton({ menu = true }, enabled = !room.busy) { Text(dept.name + " ▾") }
                DropdownMenu(menu, { menu = false }) {
                    room.index?.departments?.forEach { entry ->
                        DropdownMenuItem(
                            { Text(entry.name) },
                            {
                                dept = entry
                                menu = false
                            },
                        )
                    }
                }
            }
            OutlinedTextField(
                title,
                { room.drafts[subject] = it },
                Modifier.fillMaxWidth(),
                enabled = !room.busy,
                label = { Text(t("Title", "제목")) },
                singleLine = true,
                shape = shape,
            )
            OutlinedTextField(
                body,
                { room.drafts[message] = it },
                Modifier.fillMaxWidth(),
                enabled = !room.busy,
                label = { Text(t("Description", "설명")) },
                minLines = 3,
                maxLines = 7,
                shape = shape,
            )
            room.writeError?.let { Failure(it) }
            Button(
                {
                    room.act(
                        payload(
                            "action" to "create_issue",
                            "department_id" to dept.id,
                            "title" to title,
                            "body" to body,
                        )
                    ) { receipt ->
                        room.drafts.remove(subject)
                        room.drafts.remove(message)
                        close()
                        receipt.issue_id?.let {
                            room.navigate(Route(Screen.Issue, receipt.department_id, it))
                        }
                    }
                },
                enabled = title.isNotBlank() && !room.busy,
            ) {
                Text(t("Create issue", "이슈 만들기"))
            }
        }
    }
}
