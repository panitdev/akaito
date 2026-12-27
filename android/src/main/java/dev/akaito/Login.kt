package dev.akaito

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalAutofillManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import dev.akaito.ui.*

@Composable
fun Restoring(session: Session) {
    if (!session.unavailable) {
        Loading()
        return
    }
    Form(centered = true) {
        Notice(t("Can’t reach the server.", "서버에 연결할 수 없습니다."), error = true)
        Action(t("Try again", "다시 시도"), solid = true, onClick = session::retry)
        Action(t("Sign out", "로그아웃"), icon = Glyph.Logout) { session.logout() }
    }
}

@Composable
fun SignIn(session: Session) {
    val context = LocalContext.current
    val preferences =
        remember(context) { context.getSharedPreferences("connection", Context.MODE_PRIVATE) }
    var url by remember {
        mutableStateOf(
            preferences
                .getString("server", null)
                ?.let { runCatching { origin(it) }.getOrNull() }
                .orEmpty()
        )
    }
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var submitted by remember { mutableStateOf<String?>(null) }
    val autofill = LocalAutofillManager.current
    val ready = url.isNotBlank() && user.isNotBlank() && password.isNotEmpty() && !session.busy
    fun submit() {
        if (!ready) return
        submitted = runCatching { origin(url.trim()) }.getOrNull()
        session.login(url.trim(), user.trim(), password)
    }
    // Keep the fields available to Android's password manager until successful
    // navigation. Only the normalized origin belongs to the app's preferences.
    DisposableEffect(session) {
        onDispose {
            if (session.account != null) {
                submitted?.let { preferences.edit().putString("server", it).apply() }
                autofill?.commit()
            }
        }
    }
    val problem = session.error
    LaunchedEffect(problem) { if (problem != null) password = "" }
    val addressError = problem == Problem.InvalidOrigin || problem == Problem.Offline
    val next = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next)
    Form(centered = true) {
        Ink("Akaito", Modifier.semantics { heading() }, Type.title)
        FormInput(
            url,
            t("Server", "서버"),
            placeholder = "https://akaito.example",
            enabled = !session.busy,
            problem = if (addressError) problem?.text() else null,
            keyboardOptions = next.copy(keyboardType = KeyboardType.Uri),
        ) {
            url = it
            session.error = null
        }
        FormInput(
            user,
            t("Username", "사용자 이름"),
            Modifier.semantics { contentType = ContentType.Username },
            enabled = !session.busy,
            keyboardOptions = next,
        ) {
            user = it
            if (!addressError) session.error = null
        }
        FormInput(
            password,
            t("Password", "비밀번호"),
            Modifier.semantics { contentType = ContentType.Password },
            enabled = !session.busy,
            secret = true,
            problem = if (!addressError) problem?.text() else null,
            keyboardOptions =
                KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { submit() }),
        ) {
            password = it
            if (!addressError) session.error = null
        }
        Action(
            if (session.busy) t("Signing in…", "로그인 중…") else t("Sign in", "로그인"),
            enabled = ready,
            solid = true,
            onClick = ::submit,
        )
    }
}

@Composable
fun Picker(session: Session, account: Account, select: (Workspace) -> Unit = session::open) {
    BackHandler { session.logout() }
    Form {
        Column(verticalArrangement = Arrangement.spacedBy(Gap.xs)) {
            Ink(t("Choose a workspace", "작업 공간 선택"), Modifier.semantics { heading() }, Type.title)
            Ink(account.name, style = Type.label, color = muted)
        }
        Column {
            for (workspace in account.workspaces) {
                Choice(workspace.name, false, icon = Glyph.Workspace) { select(workspace) }
            }
            if (account.workspaces.isEmpty())
                Notice(
                    t(
                        "Create a workspace on the web, then sign in again.",
                        "웹에서 작업 공간을 만든 후 다시 로그인하세요.",
                    )
                )
        }
        Action(t("Sign out", "로그아웃"), icon = Glyph.Logout) { session.logout() }
    }
}
