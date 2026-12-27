package dev.akaito

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import dev.akaito.ui.*
import kotlinx.coroutines.delay

@Composable
fun RunCard(room: Room, run: Run, target: Route, department: String?) {
    val progress = room.progress[run.id]
    val expanded = room.expanded[run.id] ?: run.active
    Column(Modifier.fillMaxWidth()) {
        By(run.actor, run.initiated_by, department = department, time = run.created_at)
        Spacer(Modifier.height(Gap.s))
        RunSteps(
            status = if (run.status == "canceled") "stopped" else run.status,
            expanded = expanded,
            toggle = {
                room.expanded[run.id] = !expanded
                if (!expanded) room.refresh()
            },
            notice = {
                if (progress?.lost == true)
                    Notice(
                        t(
                            "History was unavailable. Check the recent messages used to resume.",
                            "이전 기록을 복원하지 못했습니다. 재개에 사용한 최근 메시지를 확인하세요.",
                        )
                    )
                when (run.status) {
                    "queued" -> Notice(t("Waiting for a free worker slot.", "작업 순서를 기다리고 있습니다."))
                    "canceling" ->
                        Notice(
                            t("Waiting for the machine to confirm the stop.", "머신에서 중지를 확인하고 있습니다.")
                        )
                    "canceled",
                    "stopped" ->
                        Notice(
                            t("Work stopped. Review the last step.", "작업을 중지했습니다. 마지막 단계를 확인하세요.")
                        )
                    "failed" ->
                        Notice(
                            t(
                                "Work failed. Check the steps before retrying.",
                                "작업에 실패했습니다. 단계를 확인하고 다시 시도하세요.",
                            ),
                            error = true,
                        )
                    "interrupted" ->
                        Notice(
                            t(
                                "Work was interrupted. Check the machine before continuing.",
                                "작업이 중단되었습니다. 계속하기 전에 머신을 확인하세요.",
                            )
                        )
                    "unknown" ->
                        Notice(
                            t(
                                "The machine hasn’t confirmed a stop. Check it before restarting.",
                                "머신이 중지를 확인하지 않았습니다. 다시 시작하기 전에 확인하세요.",
                            ),
                            error = true,
                        )
                }
            },
        ) {
            if (progress == null) {
                Box(Modifier.fillMaxWidth().height(Gap.xxl)) { Loading() }
            } else {
                if (progress.events.firstOrNull()?.seq?.let { it > 1 } == true)
                    Ink(t("Recent steps only", "최근 단계만 표시"), style = Type.meta, color = muted)
                val steps =
                    progress.events.filter {
                        it.event.type.startsWith("tool_") && it.event.summary != null
                    }
                steps.forEachIndexed { i, record ->
                    RunStep(record.event.summary.orEmpty(), i == steps.lastIndex)
                }
                val stream = progress.events.joinToString("") { it.event.text.orEmpty() }
                if (stream.isNotBlank()) StreamText(stream)
                else if (steps.isEmpty() && !run.active)
                    Ink(t("No steps recorded.", "기록된 단계가 없습니다."), style = Type.meta, color = muted)
            }
        }
        progress
            ?.approvals
            ?.filter { it.matches(run, target.department.orEmpty(), target.issue) }
            ?.forEach { request ->
                key(request.id) {
                    Arrival(room, request.id, tail = true) {
                        Box(Modifier.padding(top = Gap.s)) {
                            ApprovalCard(room, request, run.status == "waiting_approval", run.actor)
                        }
                    }
                }
            }
    }
}

@Composable
fun ApprovalCard(room: Room, approval: Approval, waiting: Boolean, requester: Actor? = null) {
    if (requester != null && requester.id != approval.actor_id) {
        Notice(t("Couldn’t verify the requester.", "요청자를 확인하지 못했습니다."), error = true)
        return
    }
    val decision = approval.decision
    var remaining by
        remember(approval.id, approval.expires_at) {
            mutableLongStateOf(approval.expires_at - System.currentTimeMillis())
        }
    LaunchedEffect(approval.id, approval.expires_at, decision) {
        while (decision == null && remaining > 0) {
            delay(minOf(remaining, 1000L))
            remaining = approval.expires_at - System.currentTimeMillis()
        }
    }
    val pending = decision == null && remaining > 0 && waiting
    val title =
        if (requester == null) {
            if (approval.kind == "command") t("Command request", "명령 실행 요청")
            else t("Approval request", "승인 요청")
        } else
            when (approval.kind) {
                "command" ->
                    t(
                        "${requester.name} requests permission to run a command",
                        "${requester.name} 님의 명령 실행 요청",
                    )
                "file" ->
                    t(
                        "${requester.name} requests permission to change files",
                        "${requester.name} 님의 파일 변경 요청",
                    )
                else -> t("${requester.name} requests approval", "${requester.name} 님의 승인 요청")
            }
    fun enabled(choice: String) = pending && !room.busy && room.client.mayDecide(approval, choice)
    var selected by remember(approval.id, approval.summary) { mutableStateOf("allow_once") }
    var confirming by remember(approval.id, approval.summary, pending) { mutableStateOf(false) }
    ApprovalPanel(
        title,
        approval.summary,
        pending,
        ((remaining.coerceAtLeast(0) + 999) / 1000).toInt(),
        enabled("allow_once"),
        enabled("deny"),
        choose = {
            selected = it
            confirming = true
        },
        result = {
            val actor =
                when (approval.decided_by) {
                    room.workspace.actor_id -> room.owner + " · " + label("human")
                    null -> label("system")
                    else -> approval.decided_by + " · " + label("human")
                }
            val text =
                when {
                    decision == null && remaining > 0 -> t("Checking decision…", "결정 확인 중…")
                    decision == "allow_once" && approval.allowed == false ->
                        t("Allowed once, but not applied", "한 번 허용했지만 적용되지 않음")
                    decision == "allow_once" && approval.responded_at == null ->
                        t("Allowed once · waiting for machine", "한 번 허용 · 머신 응답 대기 중")
                    else -> label(decision ?: "expired")
                }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Gap.s),
            ) {
                Symbol(
                    when {
                        decision == null && remaining > 0 -> Glyph.Queued
                        decision == "allow_once" && approval.allowed != false -> Glyph.Check
                        decision == "expired" || decision == null -> Glyph.Queued
                        else -> Glyph.Canceled
                    },
                    muted,
                )
                Ink("$actor · $text", style = Type.meta, color = muted)
            }
        },
    )

    val allow = selected == "allow_once"
    Sheet(
        confirming,
        if (allow) t("Allow once?", "한 번 허용할까요?") else t("Deny request?", "거부할까요?"),
        { confirming = false },
    ) {
        Ink(title, Modifier.padding(bottom = Gap.s), style = Type.label)
        ApprovalText(approval.summary)
        ApprovalActions(
            cancel = { confirming = false },
            confirm = if (allow) t("Confirm allow", "허용 확인") else t("Confirm denial", "거부 확인"),
            enabled = confirming && enabled(selected),
        ) {
            confirming = false
            if (enabled(selected) && System.currentTimeMillis() < approval.expires_at)
                room.decide(approval, selected)
        }
    }
}
