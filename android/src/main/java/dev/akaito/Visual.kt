package dev.akaito

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import java.text.DateFormat
import java.util.Date

@Composable
fun label(status: String): String =
    when (status) {
        "open" -> t("Open", "열림")
        "in_progress" -> t("In progress", "진행 중")
        "in_review" -> t("In review", "검토 중")
        "done" -> t("Done", "완료")
        "canceled" -> t("Canceled", "취소됨")
        "queued" -> t("Queued", "대기 중")
        "starting" -> t("Starting", "시작 중")
        "running" -> t("Running", "실행 중")
        "waiting_approval" -> t("Needs approval", "승인 필요")
        "canceling" -> t("Stopping", "중지 중")
        "succeeded" -> t("Succeeded", "성공")
        "failed" -> t("Failed", "실패")
        "stopped" -> t("Stopped", "중지됨")
        "interrupted" -> t("Interrupted", "중단됨")
        "expired" -> t("Expired · automatically denied", "만료되어 자동 거부됨")
        "allow_once" -> t("Allowed once", "한 번 허용됨")
        "deny" -> t("Denied", "거부됨")
        "human" -> t("Person", "사람")
        "coordinator" -> t("Coordinator", "코디네이터")
        "worker" -> t("Worker", "작업자")
        "system" -> t("System", "시스템")
        "queued_message" -> t("Queued for delivery", "전달 대기 중")
        "steer",
        "prompt" -> t("Awaiting delivery", "전달 확인 중")
        "included" -> t("Passed on with the next run", "다음 작업에 함께 전달됨")
        "missed" ->
            t("Not delivered. Continue the work to pass it on.", "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다.")
        "delivered" -> t("Delivered", "전달됨")
        else -> t("Unknown", "상태 불명")
    }

@Composable
fun localTime(time: Long): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(time, locale) {
        DateFormat.getTimeInstance(DateFormat.SHORT, locale)
            .format(Date(time))
            .replace(' ', '\u00a0')
    }
}
