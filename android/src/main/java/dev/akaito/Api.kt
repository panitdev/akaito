package dev.akaito

import java.io.IOException
import java.net.URI
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.*
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.*
import okhttp3.*
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody.Companion.toRequestBody

private val wire = Json { ignoreUnknownKeys = true }
private val http =
    OkHttpClient.Builder()
        .followRedirects(false)
        .followSslRedirects(false)
        .retryOnConnectionFailure(false)
        .callTimeout(20, TimeUnit.SECONDS)
        .build()

class Rejected(val status: Int) : IOException()

class SessionEnded : IOException()

private fun id(value: String): String {
    require(UUID.fromString(value).toString() == value)
    return value
}

fun origin(value: String): String {
    val uri = URI.create(value)
    require(
        uri.host != null &&
            uri.rawUserInfo == null &&
            uri.rawPath in setOf("", "/") &&
            uri.rawQuery == null &&
            uri.rawFragment == null
    )
    val parsed = value.toHttpUrl()
    require(parsed.isHttps || parsed.host in setOf("127.0.0.1", "localhost", "::1"))
    return parsed.toString().removeSuffix("/")
}

@Serializable private data class Flow(val flow_id: String, val csrf_token: String)

fun payload(vararg fields: Pair<String, String>) = buildJsonObject {
    fields.forEach { put(it.first, it.second) }
}

// Each client owns one origin. No shared CookieJar or redirects.
class Api(server: String, private val calls: Call.Factory = http) {
    private val base = origin(server)
    @Volatile
    var ticket: Ticket? = null
        private set

    private var identity: String? = null
    private var active: Workspace? = null
    private var account: Account? = null
    private val writes = mutableMapOf<JsonObject, String>()
    private val decisions = mutableMapOf<String, String>()

    private suspend fun request(
        path: String,
        data: JsonObject? = null,
        key: String? = null,
        login: Boolean = false,
    ): String {
        val builder = Request.Builder().url(base + path).header("Accept", "application/json")
        ticket?.let {
            if (it.expired) throw SessionEnded()
            builder.header("Cookie", "pyratite_session=" + it.value)
        }
        if (data != null) {
            builder
                .header("Origin", base)
                .header("X-Pyratite-CSRF", "1")
                .post(data.toString().toRequestBody("application/json".toMediaType()))
            if (path.startsWith("/api/"))
                builder.header("X-Akaito-Expected-Identity", checkNotNull(identity))
            key?.let { builder.header("Idempotency-Key", it) }
        }
        val call = calls.newCall(builder.build())
        return suspendCancellableCoroutine { continuation ->
            continuation.invokeOnCancellation { call.cancel() }
            call.enqueue(
                object : Callback {
                    override fun onFailure(call: Call, e: IOException) =
                        continuation.resumeWithException(e)

                    override fun onResponse(call: Call, response: Response) {
                        val answer = runCatching {
                            response.use {
                                if (it.code == 401 || it.code == 412) {
                                    if (path.startsWith("/api/")) throw SessionEnded()
                                }
                                if (!it.isSuccessful) throw Rejected(it.code)
                                if (login) {
                                    val session =
                                        Cookie.parseAll(it.request.url, it.headers).singleOrNull { c
                                            ->
                                            c.name == "pyratite_session" &&
                                                c.hostOnly &&
                                                c.path == "/" &&
                                                c.value.isNotEmpty()
                                        } ?: throw Rejected(401)
                                    ticket =
                                        Ticket(
                                            base,
                                            session.value,
                                            if (session.persistent) session.expiresAt
                                            else Long.MAX_VALUE,
                                        )
                                }
                                val source = it.body?.source() ?: throw IOException()
                                if (source.request(16L * 1024 * 1024 + 1)) throw IOException()
                                source.readUtf8()
                            }
                        }
                        continuation.resumeWith(answer)
                    }
                }
            )
        }
    }

    suspend fun login(user: String, password: String): Account {
        check(ticket == null)
        val flow = wire.decodeFromString<Flow>(request("/auth/v1/login"))
        require(flow.flow_id.matches(Regex("[a-zA-Z0-9_-]+")))
        val prefix = "/auth/v1/flows/" + flow.flow_id
        request("$prefix/identify", payload("identifier" to user, "csrf_token" to flow.csrf_token))
        request(
            "$prefix/password",
            payload("password" to password, "csrf_token" to flow.csrf_token),
            login = true,
        )
        return confirm()
    }

    suspend fun restore(saved: Ticket): Account {
        require(saved.server == base && ticket == null)
        ticket = saved
        return confirm()
    }

    private suspend fun confirm(): Account {
        val result = wire.decodeFromString<Account>(request("/api/session"))
        identity = id(result.identity_id)
        account = result
        return result
    }

    fun select(workspace: Workspace) {
        require(account?.workspaces?.contains(workspace) == true)
        id(workspace.id)
        writes.clear()
        decisions.clear()
        active = workspace
    }

    suspend fun logout() {
        try {
            request("/auth/v1/logout", payload())
        } finally {
            ticket = null
            identity = null
            account = null
            active = null
            writes.clear()
            decisions.clear()
        }
    }

    private val root
        get() = "/api/workspaces/" + checkNotNull(active).id

    private suspend inline fun <reified T> pages(path: String, limit: Int = 20): Page<T> {
        var cursor: String? = null
        val list = mutableListOf<T>()
        repeat(limit) {
            val url =
                root +
                    path +
                    (cursor?.let { (if ('?' in path) "&" else "?") + "before=" + id(it) } ?: "")
            val page =
                try {
                    wire.decodeFromString<Page<T>>(request(url))
                } catch (e: Rejected) {
                    if (e.status == 404 && cursor == null && '?' !in path) throw SessionEnded()
                    throw e
                }
            list.addAll(page.items)
            cursor = page.next_before ?: return Page(list)
        }
        return Page(list, cursor)
    }

    suspend fun index(): Index {
        val departments = pages<Department>("/departments")
        val issues = pages<Issue>("/issues")
        val approvals = pages<Approval>("/approvals")
        val machines = pages<Machine>("/machines", 4)
        return Index(
            departments.items,
            issues.items,
            approvals.items,
            machines.items,
            listOf(departments, issues, approvals, machines).any { it.next_before != null },
        )
    }

    suspend fun detail(dept: String, issue: String? = null, depth: Int = 1): Detail {
        val path = root + if (issue == null) "/departments/" + id(dept) else "/issues/" + id(issue)
        fun parse(raw: String): Detail =
            wire.decodeFromString<Detail>(raw).also {
                if (issue == null) require(it.department?.id == dept && it.issue == null)
                else require(it.issue?.id == issue && it.issue.department_id == dept)
            }
        val latest = parse(request(path))
        var thread = latest.thread
        fun <T> Page<T>.prepend(older: Page<T>) =
            if (next_before == null) this else Page(older.items + items, older.next_before)
        repeat(depth.coerceIn(1, 6) - 1) {
            if (!thread.more) return latest.copy(thread = thread)
            val cursors =
                mapOf(
                        "messages" to thread.messages,
                        "activity" to thread.activity,
                        "attempts" to thread.attempts,
                    )
                    .mapNotNull { (name, page) ->
                        page.next_before?.let { name + "_before=" + id(it) }
                    }
            val older = parse(request(path + "?" + cursors.joinToString("&"))).thread
            thread =
                Timeline(
                    thread.messages.prepend(older.messages),
                    thread.attempts.prepend(older.attempts),
                    thread.activity.prepend(older.activity),
                )
        }
        return latest.copy(thread = thread)
    }

    suspend fun progress(run: String, previous: Progress = Progress()): Progress {
        val after = previous.events.lastOrNull()?.seq ?: 0
        val events =
            wire.decodeFromString<Events>(
                request(root + "/runs/" + id(run) + "/events?after=" + after)
            )
        return previous.append(events, pages<Approval>("/approvals?run_id=" + id(run)).items)
    }

    suspend fun act(action: JsonObject): Receipt {
        val key =
            writes[action]
                ?: UUID.randomUUID().toString().also {
                    check(writes.size < 32)
                    writes[action] = it
                }
        return try {
            wire.decodeFromString<Receipt>(request("$root/actions", action, key)).also {
                writes.remove(action)
            }
        } catch (e: Rejected) {
            if (e.status in 400..499) writes.remove(action)
            throw e
        }
    }

    fun mayDecide(approval: Approval, choice: String) =
        decisions[approval.id]?.let { it == choice } ?: true

    suspend fun decide(approval: Approval, choice: String): Approval {
        require(
            choice in listOf("allow_once", "deny") &&
                mayDecide(approval, choice) &&
                approval.decision == null
        )
        check(decisions.size < 32 || approval.id in decisions)
        decisions[approval.id] = choice
        return wire
            .decodeFromString<Approval>(
                request(
                    root + "/approvals/" + id(approval.id) + "/decision",
                    payload("decision" to choice),
                )
            )
            .also {
                require(it.id == approval.id && it.decision == choice)
                decisions.remove(approval.id)
            }
    }
}
