package dev.akaito

import kotlinx.serialization.Serializable

@Serializable data class Workspace(val id: String, val name: String, val actor_id: String)

@Serializable
data class Account(val identity_id: String, val name: String, val workspaces: List<Workspace>)

@Serializable
data class Actor(
    val id: String,
    val kind: String,
    val name: String,
    val department_id: String? = null,
)

@Serializable data class Machine(val id: String, val name: String, val status: String)

@Serializable
data class Repository(val name: String, val daemon_id: String, val daemon_name: String)

@Serializable
data class Department(
    val id: String,
    val name: String,
    val coordinator: Actor,
    val repository: Repository,
    val runtime: String,
    val active_runs: Int,
)

@Serializable
data class Issue(
    val id: String,
    val department_id: String,
    val department_name: String,
    val number: Int,
    val title: String,
    val status: String,
    val opened_by: Actor,
    val initiated_by: Actor,
    val origin_message_id: String?,
    val worker: Actor?,
    val latest_run: Run?,
) {
    val displayStatus
        get() =
            latest_run
                ?.status
                ?.takeIf { latest_run.active || (status == "in_progress" && it != "succeeded") }
                ?.let { if (it == "canceled") "stopped" else it } ?: status
}

@Serializable
data class Run(
    val id: String,
    val actor: Actor,
    val initiated_by: Actor,
    val status: String,
    val created_at: Long,
) {
    val active
        get() =
            status in
                setOf("queued", "starting", "running", "waiting_approval", "canceling", "unknown")
}

@Serializable data class Mention(val start: Int, val end: Int, val name: String)

@Serializable
data class Message(
    val id: String,
    val actor: Actor,
    val initiated_by: Actor,
    val body: String,
    val linked_issue_id: String?,
    val delivery: String,
    val mentions: List<Mention>,
    val created_at: Long,
    val source_worker_name: String? = null,
    val source_status: String? = null,
) {
    fun text(): String {
        var position = 0
        val size = body.codePointCount(0, body.length)
        return buildString {
            for (m in mentions.take(64)) {
                if (m.start < position || m.end <= m.start + 1 || m.end > size) continue
                val start = body.offsetByCodePoints(0, m.start)
                if (body[start] != '@') continue
                append(body, body.offsetByCodePoints(0, position), start)
                append("@").append(m.name)
                position = m.end
            }
            append(body.substring(body.offsetByCodePoints(0, position)))
        }
    }
}

@Serializable
data class Change(
    val id: String,
    val actor: Actor,
    val initiated_by: Actor,
    val action: String,
    val before: String?,
    val after: String?,
    val created_at: Long,
)

@Serializable data class Page<T>(val items: List<T> = emptyList(), val next_before: String? = null)

@Serializable
data class Timeline(
    val messages: Page<Message>,
    val attempts: Page<Run>,
    val activity: Page<Change>,
) {
    val more
        get() = listOf(messages, attempts, activity).any { it.next_before != null }
}

@Serializable
data class Detail(
    val thread: Timeline,
    val department: Department? = null,
    val issue: Issue? = null,
    val body: String = "",
    val repository: Repository? = null,
    val branch: String? = null,
)

@Serializable
data class Approval(
    val id: String,
    val run_id: String,
    val issue_id: String?,
    val department_id: String,
    val actor_id: String,
    val kind: String,
    val summary: String,
    val expires_at: Long,
    val decision: String?,
    val decided_by: String?,
    val responded_at: Long?,
    val allowed: Boolean?,
) {
    fun matches(run: Run, dept: String, issue: String?) =
        run_id == run.id && actor_id == run.actor.id && department_id == dept && issue_id == issue
}

@Serializable
data class Event(
    val type: String,
    val text: String? = null,
    val summary: String? = null,
    val can_steer: Boolean? = null,
    val history_lost: Boolean = false,
    val outcome: String? = null,
)

@Serializable data class Record(val seq: Long, val event: Event)

@Serializable data class Events(val items: List<Record>, val next_after: Long)

data class Progress(
    val events: List<Record> = emptyList(),
    val approvals: List<Approval> = emptyList(),
    val lost: Boolean = false,
    val canSteer: Boolean? = null,
    val more: Boolean = false,
) {
    fun append(page: Events, history: List<Approval>): Progress {
        val merged = (events + page.items).distinctBy { it.seq }.takeLast(300)
        require((merged.lastOrNull()?.seq ?: 0) == page.next_after)
        return Progress(
            merged,
            history,
            lost || merged.any { it.event.history_lost },
            merged.lastOrNull { it.event.type == "turn_started" }?.event?.can_steer ?: canSteer,
            page.items.size == 50,
        )
    }
}

@Serializable
data class Receipt(
    val department_id: String,
    val issue_id: String?,
    val message_id: String?,
    val run_id: String?,
)

data class Index(
    val departments: List<Department>,
    val issues: List<Issue>,
    val approvals: List<Approval>,
    val machines: List<Machine>,
    val partial: Boolean = false,
)
