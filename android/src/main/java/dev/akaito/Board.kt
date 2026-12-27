package dev.akaito

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import dev.akaito.ui.*
import kotlinx.serialization.json.*

@Composable
fun Board(room: Room, target: Route, dept: Department?, frozen: Boolean = false) {
    val live = room.index ?: return
    var shown by remember { mutableStateOf(live) }
    if (!frozen) SideEffect { shown = live }
    val index = if (frozen) shown else live
    // Keep this set stable while the placement spring runs, including a return from detail.
    val regrouping =
        remember(index.issues) {
            if (index.issues === shown.issues) emptySet()
            else {
                val previous = shown.issues.associate { it.id to it.displayStatus }
                index.issues.mapNotNullTo(mutableSetOf()) { issue ->
                    issue.id.takeIf { it in previous && previous[it] != issue.displayStatus }
                }
            }
        }
    val inbox = target.screen == Screen.Inbox
    var newIssue by remember { mutableStateOf(false) }
    var selected by rememberSaveable { mutableStateOf<String?>(null) }
    val filter =
        when (target.screen) {
            Screen.Board -> dept
            Screen.All -> index.departments.find { it.id == selected }
            else -> null
        }
    val approvals = (room.recentDecisions.values + index.approvals).distinctBy { it.id }
    val pending = approvals.filter { it.issue_id == null }
    val headings = listOf(t("Needs you", "내 확인 필요"), t("Working", "진행 중"), t("Done", "완료"))
    val grouped =
        remember(index.issues, filter, inbox, approvals) {
            val requests = approvals.mapNotNull { it.issue_id }.toSet()
            index.issues
                .filter { filter == null || it.department_id == filter.id }
                .groupBy {
                    if (inbox && it.id in requests) 0
                    else
                        when (it.displayStatus) {
                            "waiting_approval",
                            "in_review" -> 0
                            "done",
                            "canceled" -> 2
                            else -> 1
                        }
                }
        }
    val position = room.positions.getOrPut(target) { LazyListState() }
    Column(Modifier.fillMaxSize()) {
        TopBar(
            when (target.screen) {
                Screen.Inbox -> headings.first()
                Screen.All -> t("All issues", "모든 이슈")
                else -> dept?.name ?: t("Issues", "이슈")
            },
            back = if (target.screen == Screen.Board) room::back else null,
        ) {
            if (!inbox && index.departments.isNotEmpty())
                Tool(Glyph.Add, t("New issue", "새 이슈")) { newIssue = true }
        }
        if (target.screen == Screen.All && index.departments.isNotEmpty()) {
            var menu by remember { mutableStateOf(false) }
            val all = t("All departments", "모든 부서")
            Box(Modifier.padding(horizontal = Gap.xl)) {
                Chip(filter?.name ?: all, icon = Glyph.Down) { menu = true }
            }

            fun select(id: String?) {
                if (filter?.id != id) {
                    selected = id
                    position.requestScrollToItem(0)
                }
                menu = false
            }
            Sheet(menu, t("Departments", "부서"), { menu = false }) {
                Choice(all, filter == null) { select(null) }
                for (item in index.departments) Choice(item.name, filter?.id == item.id) {
                    select(item.id)
                }
            }
        }
        LazyColumn(
            Modifier.fillMaxSize(),
            state = position,
            contentPadding = PaddingValues(bottom = Gap.xl),
        ) {
            if (inbox) {
                items(pending, key = { "approval:${it.id}" }) { approval ->
                    val requester = index.departments.find { it.id == approval.department_id }
                    if (requester != null && approval.actor_id == requester.coordinator.id) {
                        Column(
                            Modifier.reorder(this).padding(horizontal = Gap.xl, vertical = Gap.s),
                            verticalArrangement = Arrangement.spacedBy(Gap.s),
                        ) {
                            By(requester.coordinator)
                            ApprovalCard(room, approval, true, requester.coordinator)
                            Action(t("Open chat", "대화 열기")) {
                                room.navigate(Route(department = requester.id))
                            }
                        }
                    }
                }
            }
            for (group in headings.indices) {
                if (inbox && group != 0) continue
                val issues = grouped[group] ?: continue
                if (!inbox)
                    item(key = "heading:$group") {
                        Ink(
                            headings[group],
                            Modifier.reorder(this)
                                .padding(start = Gap.xl, top = Gap.l, bottom = Gap.xs)
                                .semantics { heading() },
                            style = Type.label,
                            color = muted,
                        )
                    }
                items(issues, key = { it.id }) { issue ->
                    Column(Modifier.reorder(this, issue.id in regrouping)) {
                        IssueCard(room, issue)
                        if (inbox) {
                            issue.latest_run?.let { run ->
                                approvals
                                    .filter { it.matches(run, issue.department_id, issue.id) }
                                    .forEach { approval ->
                                        Column(
                                            Modifier.padding(horizontal = Gap.xl, vertical = Gap.s),
                                            verticalArrangement = Arrangement.spacedBy(Gap.s),
                                        ) {
                                            By(
                                                run.actor,
                                                run.initiated_by,
                                                department = issue.department_name,
                                            )
                                            ApprovalCard(
                                                room,
                                                approval,
                                                run.status == "waiting_approval",
                                                run.actor,
                                            )
                                        }
                                    }
                            }
                            if (issue.status == "in_review")
                                Box(Modifier.padding(horizontal = Gap.xl)) {
                                    Action(t("Mark done", "완료로 표시"), enabled = !room.busy) {
                                        room.status(issue, "done")
                                    }
                                }
                        }
                    }
                }
            }
            if (if (inbox) pending.isEmpty() && grouped[0].isNullOrEmpty() else grouped.isEmpty())
                item {
                    Box(Modifier.padding(Gap.xl)) {
                        Notice(
                            if (inbox) t("Nothing needs your attention.", "확인할 항목이 없습니다.")
                            else t("No issues yet.", "아직 이슈가 없습니다.")
                        )
                    }
                }
        }
    }
    (filter ?: index.departments.firstOrNull())?.let {
        CreateIssue(room, it, newIssue) { newIssue = false }
    }
}

@Composable
fun IssueCard(room: Room, issue: Issue) {
    IssueRow(
        issue.title,
        issue.displayStatus,
        issue.worker?.name ?: t("No worker", "작업자 없음"),
        "#${issue.number}",
        issue.id,
    ) {
        room.navigate(Route(Screen.Issue, issue.department_id, issue.id))
    }
}

fun Room.status(issue: Issue, status: String) = act(statusAction(issue, status))

// Finishing a review names the run on screen, so a newer result is refused.
fun statusAction(issue: Issue, status: String) = buildJsonObject {
    val reviewed = issue.status == "in_review" && status == "done"
    put("action", if (reviewed) "mark_done" else "set_status")
    put("issue_id", issue.id)
    if (reviewed) put("reviewed_run_id", issue.latest_run?.id) else put("status", status)
}
