package dev.akaito

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.akaito.ui.AppTheme
import dev.akaito.ui.appColors

class MainActivity : ComponentActivity() {
    private val session by viewModels<Session>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            AkaitoTheme {
                Box(
                    Modifier.fillMaxSize()
                        .background(colors.surface)
                        .safeDrawingPadding()
                        .imePadding()
                ) {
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

val colors
    @Composable get() = appColors
val muted
    @Composable get() = colors.onSurfaceVariant

@Composable
fun AkaitoTheme(night: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    AppTheme(night, content)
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
