package dev.akaito

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import java.io.IOException
import kotlinx.coroutines.*
import kotlinx.serialization.json.JsonObject

enum class Problem {
    Offline,
    InvalidOrigin,
    Login,
    Expired,
    Missing,
    Invalid,
    Conflict,
    Unexpected,
}

fun Throwable.problem() =
    when (this) {
        is Rejected ->
            when (status) {
                401,
                403 -> Problem.Login
                404 -> Problem.Missing
                409 -> Problem.Conflict
                422 -> Problem.Invalid
                else -> Problem.Unexpected
            }
        is IOException -> Problem.Offline
        else -> Problem.Unexpected
    }

class Session : ViewModel() {
    var account by mutableStateOf<Account?>(null)
    var room by mutableStateOf<Room?>(null)
    var error by mutableStateOf<Problem?>(null)
    var busy by mutableStateOf(false)
    private var api: Api? = null

    fun login(origin: String, user: String, password: String) {
        if (busy) return
        val client =
            try {
                Api(origin)
            } catch (e: IllegalArgumentException) {
                error = Problem.InvalidOrigin
                return
            }
        busy = true
        error = null
        viewModelScope.launch {
            try {
                val owned = client.login(user, password)
                api = client
                account = owned
                owned.workspaces.singleOrNull()?.let { open(it) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.problem()
            } finally {
                busy = false
            }
        }
    }

    fun open(workspace: Workspace) {
        val client = checkNotNull(api)
        client.select(workspace)
        room =
            Room(client, workspace, checkNotNull(account).name, viewModelScope) {
                logout(expired = true)
            }
    }

    fun leave() {
        room?.close()
        room = null
    }

    fun logout(expired: Boolean = false) {
        val previous = api
        leave()
        account = null
        api = null
        error = if (expired) Problem.Expired else null
        if (previous != null) viewModelScope.launch { runCatching { previous.logout() } }
    }
}

enum class Screen {
    Chat,
    Board,
    All,
    Inbox,
    Issue,
}

data class Route(
    val screen: Screen = Screen.Chat,
    val department: String? = null,
    val issue: String? = null,
)

class Room(
    val client: Api,
    val workspace: Workspace,
    val owner: String,
    scope: CoroutineScope,
    private val expire: () -> Unit,
) {
    private val jobs =
        CoroutineScope(scope.coroutineContext + SupervisorJob(scope.coroutineContext[Job]))
    private var polling: Job? = null
    private var foreground = false
    var index by mutableStateOf<Index?>(null)
    var route by mutableStateOf(Route())
    private val previous = mutableStateListOf<Route>()
    val recentDecisions = mutableStateMapOf<String, Approval>()
    var detail by mutableStateOf<Detail?>(null)
    var progress by mutableStateOf<Map<String, Progress>>(emptyMap())
    var error by mutableStateOf<Problem?>(null)
    var writeError by mutableStateOf<Problem?>(null)
    var busy by mutableStateOf(false)
    var depth by mutableIntStateOf(1)
    val drafts = mutableStateMapOf<String, String>()
    val expanded = mutableStateMapOf<String, Boolean>()
    val positions = mutableMapOf<Route, LazyListState>()
    val arrivals = mutableStateMapOf<String, Long>()
    private val seen = mutableSetOf<String>()
    private var lastThread: String? = null
    private val details = mutableStateMapOf<Route, Detail>()
    private val depths = mutableMapOf<Route, Int>()

    fun cached(target: Route) = if (target == route) detail else details[target]

    val backTarget
        get() = previous.lastOrNull()

    val canGoBack
        get() = previous.isNotEmpty()

    fun close() {
        jobs.cancel()
    }

    fun resume(value: Boolean) {
        foreground = value
        refresh()
    }

    fun navigate(to: Route, reset: Boolean = false) {
        if (reset) previous.clear()
        else if (to != route) {
            if (previous.size >= 64) previous.removeAt(0)
            previous.add(route)
        }
        switch(to)
    }

    fun back() {
        if (previous.isNotEmpty()) switch(previous.removeAt(previous.lastIndex))
    }

    private fun switch(to: Route) {
        lastThread = null
        depths[route] = depth
        detail = details[to]
        route = to
        depth = depths[to] ?: 1
        error = null
        writeError = null
        refresh()
    }

    fun refresh() {
        polling?.cancel()
        if (!foreground) return
        polling =
            jobs.launch {
                while (isActive) {
                    try {
                        val snapshot = withContext(Dispatchers.Default) { client.index() }
                        index = snapshot
                        if (route.department == null && route.screen == Screen.Chat)
                            route = Route(department = snapshot.departments.firstOrNull()?.id)
                        val dept = route.department
                        if (dept != null && route.screen in setOf(Screen.Chat, Screen.Issue)) {
                            val target = route
                            val pages = depth
                            val next =
                                withContext(Dispatchers.Default) {
                                    client.detail(dept, target.issue, pages)
                                }
                            track(target.issue ?: dept, next, snapshot)
                            detail = next
                            if (details.size >= 8 && target !in details)
                                details.remove(details.keys.first())
                            details[target] = next
                            val attempts = next.thread.attempts.items
                            val monitored =
                                attempts.filter {
                                    it.active ||
                                        expanded[it.id] == true ||
                                        progress[it.id]?.more == true ||
                                        it.id == attempts.lastOrNull()?.id
                                }
                            val state = progress.toMutableMap()
                            for (run in monitored) {
                                val before = state.remove(run.id) ?: Progress()
                                state[run.id] =
                                    withContext(Dispatchers.Default) {
                                        client.progress(run.id, before)
                                    }
                            }
                            progress = state.entries.toList().takeLast(32).associate { it.toPair() }
                            error = null
                            if (monitored.any { it.active || state[it.id]?.more == true }) {
                                delay(450)
                                for (run in
                                    monitored.filter {
                                        it.active || progress[it.id]?.more == true
                                    }) {
                                    val before = progress[run.id] ?: Progress()
                                    val update =
                                        withContext(Dispatchers.Default) {
                                            client.progress(run.id, before)
                                        }
                                    progress = progress + (run.id to update)
                                }
                                delay(450)
                                continue
                            }
                        }
                        error = null
                        delay(1100)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: SessionEnded) {
                        expire()
                        return@launch
                    } catch (e: Exception) {
                        error = e.problem()
                        delay(4000)
                    }
                }
            }
    }

    private fun track(key: String, next: Detail, snapshot: Index) {
        val initial = lastThread != key || depth > (depths[route] ?: 1)
        lastThread = key
        depths[route] = depth
        val now = System.nanoTime()
        arrivals.entries.removeAll { now - it.value > 160_000_000L }
        val ids =
            next.thread.messages.items.map { it.id } +
                next.thread.attempts.items.map { it.id } +
                next.thread.activity.items.map { it.id } +
                snapshot.approvals
                    .filter { it.issue_id == route.issue && it.department_id == route.department }
                    .map { it.id }
        for (id in ids) if (seen.add(id) && !initial) arrivals[id] = now
        // A newly fetched older page is history, even if its IDs were evicted.
        while (seen.size > 8192) seen.remove(seen.first())
    }

    private fun write(block: suspend () -> Unit) {
        if (busy || !jobs.isActive) return
        busy = true
        writeError = null
        val target = route
        jobs.launch {
            try {
                block()
                refresh()
            } catch (e: CancellationException) {
                throw e
            } catch (e: SessionEnded) {
                expire()
            } catch (e: Exception) {
                if (target == route) writeError = e.problem()
            } finally {
                busy = false
            }
        }
    }

    fun act(data: JsonObject, done: (Receipt) -> Unit = {}) {
        val target = route
        write {
            val result = client.act(data)
            if (route == target) done(result)
        }
    }

    fun send(key: String, body: String, issue: Boolean) {
        val action =
            if (issue) payload("action" to "comment", "issue_id" to key, "body" to body)
            else payload("action" to "chat", "department_id" to key, "body" to body)
        write {
            client.act(action)
            if (drafts[key] == body) drafts.remove(key)
        }
    }

    fun decide(approval: Approval, choice: String) = write {
        val receipt = client.decide(approval, choice)
        if (route.screen == Screen.Inbox) {
            recentDecisions[receipt.id] = receipt
            jobs.launch {
                delay(4000)
                recentDecisions.remove(receipt.id)
            }
        }
        progress[receipt.run_id]?.let { run ->
            progress =
                progress +
                    (receipt.run_id to
                        run.copy(
                            approvals =
                                run.approvals.map { if (it.id == receipt.id) receipt else it }
                        ))
        }
    }
}
