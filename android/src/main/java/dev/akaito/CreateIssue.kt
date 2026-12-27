package dev.akaito

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import dev.akaito.ui.*

@Composable
fun CreateIssue(room: Room, initial: Department, open: Boolean, close: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    // The originating board owns the draft even if its destination changes.
    val subject = "new-title:" + initial.id
    val message = "new-body:" + initial.id
    val destination = "new-department:" + initial.id
    val title = room.drafts[subject].orEmpty()
    val body = room.drafts[message].orEmpty()
    val department = room.index?.departments?.find { it.id == room.drafts[destination] } ?: initial
    fun submit() {
        room.act(
            payload(
                "action" to "create_issue",
                "department_id" to department.id,
                "title" to title,
                "body" to body,
            )
        ) { receipt ->
            room.drafts.remove(subject)
            room.drafts.remove(message)
            room.drafts.remove(destination)
            close()
            receipt.issue_id?.let { room.navigate(Route(Screen.Issue, receipt.department_id, it)) }
        }
    }
    val departments = t("Departments", "부서")
    Sheet(
        open,
        t("New issue", "새 이슈"),
        close,
        actions = {
            Action(
                t("Create", "만들기"),
                solid = true,
                enabled = open && title.isNotBlank() && !room.busy,
                onClick = ::submit,
            )
        },
    ) {
        val focus = remember { FocusRequester() }
        val keyboard = LocalSoftwareKeyboardController.current
        LaunchedEffect(open) {
            if (open) {
                focus.requestFocus()
                keyboard?.show()
            } else keyboard?.hide()
        }
        Column(
            Modifier.fillMaxWidth().padding(horizontal = Gap.s),
            verticalArrangement = Arrangement.spacedBy(Gap.m),
        ) {
            FormInput(
                title,
                t("Title", "제목"),
                Modifier.focusRequester(focus),
                enabled = !room.busy,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next),
            ) {
                room.drafts[subject] = it
            }
            FormInput(
                body,
                t("Description", "설명"),
                enabled = !room.busy,
                minLines = 3,
                maxLines = 7,
            ) {
                room.drafts[message] = it
            }
            Chip(
                department.name,
                icon = Glyph.Down,
                onClick =
                    if (room.busy) null
                    else
                        ({
                            keyboard?.hide()
                            menu = true
                        }),
            )
        }
        FormError(room.writeError?.text())
    }
    Sheet(open && menu, departments, { menu = false }) {
        room.index?.departments?.forEach { entry ->
            Choice(entry.name, entry.id == department.id) {
                room.drafts[destination] = entry.id
                menu = false
            }
        }
    }
}
