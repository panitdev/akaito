package dev.akaito

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CreateIssue(room: Room, initial: Department, close: () -> Unit) {
    var dept by remember { mutableStateOf(initial) }
    var menu by remember { mutableStateOf(false) }
    val subject = "new-title:" + dept.id
    val message = "new-body:" + dept.id
    val title = room.drafts[subject].orEmpty()
    val body = room.drafts[message].orEmpty()
    ModalBottomSheet(close, containerColor = colors.surface) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(16.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("New issue", "새 이슈"), style = MaterialTheme.typography.titleLarge)
            Box {
                TextButton({ menu = true }, enabled = !room.busy) { Text(dept.name + " ▾") }
                DropdownMenu(menu, { menu = false }) {
                    room.index?.departments?.forEach { entry ->
                        DropdownMenuItem(
                            { Text(entry.name) },
                            {
                                dept = entry
                                menu = false
                            },
                        )
                    }
                }
            }
            OutlinedTextField(
                title,
                { room.drafts[subject] = it },
                Modifier.fillMaxWidth(),
                enabled = !room.busy,
                label = { Text(t("Title", "제목")) },
                singleLine = true,
                shape = shape,
            )
            OutlinedTextField(
                body,
                { room.drafts[message] = it },
                Modifier.fillMaxWidth(),
                enabled = !room.busy,
                label = { Text(t("Description", "설명")) },
                minLines = 3,
                maxLines = 7,
                shape = shape,
            )
            room.writeError?.let { Failure(it) }
            Button(
                {
                    room.act(
                        payload(
                            "action" to "create_issue",
                            "department_id" to dept.id,
                            "title" to title,
                            "body" to body,
                        )
                    ) { receipt ->
                        room.drafts.remove(subject)
                        room.drafts.remove(message)
                        close()
                        receipt.issue_id?.let {
                            room.navigate(Route(Screen.Issue, receipt.department_id, it))
                        }
                    }
                },
                enabled = title.isNotBlank() && !room.busy,
            ) {
                Text(t("Create issue", "이슈 만들기"))
            }
        }
    }
}
