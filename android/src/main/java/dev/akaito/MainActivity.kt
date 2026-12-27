package dev.akaito

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.*
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.akaito.ui.*

class MainActivity : ComponentActivity() {
    private val session by viewModels<Session>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            AkaitoTheme {
                Surface(Modifier.fillMaxSize()) {
                    Box(Modifier.safeDrawingPadding().imePadding()) {
                        val room = session.room
                        val account = session.account
                        when {
                            room != null ->
                                key(room) {
                                    LifecycleResumeEffect(room) {
                                        room.resume(true)
                                        onPauseOrDispose { room.resume(false) }
                                    }
                                    WorkspaceScreen(room, session::leave, { session.logout() })
                                }
                            account != null -> Picker(session, account)
                            else -> SignIn(session)
                        }
                    }
                }
            }
        }
    }
}

val easing = CubicBezierEasing(.2f, 0f, 0f, 1f)

fun <T> change() = Motion.settle<T>()

val light = palette(false)
val dark = palette(true)
val colors
    @Composable get() = MaterialTheme.colorScheme
val muted
    @Composable get() = colors.onSurfaceVariant
val small
    @Composable get() = Type.meta
val shape = Curve.medium

@Composable
fun AkaitoTheme(night: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (night) dark else light) {
        ProvideTextStyle(MaterialTheme.typography.bodyMedium, content)
    }
}

@Composable
fun t(en: String, ko: String) =
    if (LocalConfiguration.current.locales[0].language == "ko") ko else en

@Composable
fun Problem.text() =
    when (this) {
        Problem.Offline -> t("Offline. Check your connection.", "오프라인입니다. 연결을 확인하세요.")
        Problem.Login -> t("Check your username and password.", "사용자 이름과 비밀번호를 확인하세요.")
        Problem.InvalidOrigin ->
            t("Enter the HTTPS server address without a path.", "경로를 제외한 HTTPS 서버 주소를 입력하세요.")
        Problem.Expired -> t("Access ended. Sign in again.", "접근 권한이 만료되었습니다. 다시 로그인하세요.")
        Problem.Missing -> t("This item is no longer available.", "이 항목을 더 이상 사용할 수 없습니다.")
        Problem.Invalid -> t("Check the length and content of your input.", "입력한 내용과 길이를 확인하세요.")
        Problem.Conflict ->
            t("This has changed. Check its current status.", "변경 사항이 있습니다. 현재 상태를 확인하세요.")
        Problem.Unexpected ->
            t("Couldn’t confirm the request. Try again.", "요청을 확인할 수 없습니다. 다시 시도하세요.")
    }

@Composable
fun Failure(problem: Problem, retry: (() -> Unit)? = null) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("!  " + problem.text(), Modifier.weight(1f), color = colors.error)
        if (retry != null) TextButton(onClick = retry) { Text(t("Retry", "다시 시도")) }
    }
}

@Composable
fun Loading() {
    var show by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        kotlinx.coroutines.delay(150)
        show = true
    }
    if (!show) return
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(t("Loading…", "불러오는 중…"), color = muted)
    }
}

@Composable
fun SignIn(session: Session) {
    var url by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val ready = url.isNotBlank() && user.isNotBlank() && password.isNotEmpty() && !session.busy
    fun submit() {
        if (ready) {
            session.login(url.trim(), user.trim(), password)
            password = ""
        }
    }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "Akaito",
            style = MaterialTheme.typography.headlineMedium,
            fontWeight = FontWeight.SemiBold,
        )
        val field = Modifier.widthIn(max = 440.dp).fillMaxWidth()
        OutlinedTextField(
            url,
            { url = it },
            field,
            singleLine = true,
            label = { Text(t("Server", "서버")) },
            placeholder = { Text("https://akaito.example") },
            keyboardOptions =
                KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
            shape = shape,
        )
        OutlinedTextField(
            user,
            { user = it },
            field,
            singleLine = true,
            label = { Text(t("Username", "사용자 이름")) },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next),
            shape = shape,
        )
        OutlinedTextField(
            password,
            { password = it },
            field,
            singleLine = true,
            label = { Text(t("Password", "비밀번호")) },
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions =
                KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { submit() }),
            shape = shape,
        )
        session.error?.let { Failure(it) }
        Button(onClick = ::submit, enabled = ready, modifier = field.heightIn(min = 48.dp)) {
            Text(if (session.busy) t("Signing in…", "로그인 중…") else t("Sign in", "로그인"))
        }
    }
}

@Composable
fun Picker(session: Session, account: Account) {
    BackHandler { session.logout() }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(account.name, style = MaterialTheme.typography.headlineSmall)
        Text(t("Choose a workspace", "작업 공간 선택"), color = muted)
        for (workspace in account.workspaces) {
            OutlinedButton(
                onClick = { session.open(workspace) },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(workspace.name)
            }
        }
        if (account.workspaces.isEmpty())
            Text(
                t(
                    "Create a workspace in the web app, then sign in again.",
                    "웹 앱에서 작업 공간을 만든 후 다시 로그인하세요.",
                )
            )
        TextButton(onClick = { session.logout() }) { Text(t("Sign out", "로그아웃")) }
    }
}
