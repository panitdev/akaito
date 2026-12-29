use akaito_protocol::{ErrorCode, MAX_TEXT_CHARS, MAX_TITLE_CHARS, MAX_TOOL_BYTES, Role};
use serde::Deserialize;
use serde_json::{Map, Value, json, value::RawValue};
use uuid::Uuid;

use super::Session;

struct Tool {
    name: &'static str,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
}

const READ: Tool = Tool {
    name: "read_issue",
    description: "Read an issue and its thread. 이슈와 대화 내역을 읽습니다.",
    required: &["issue_id"],
    optional: &[
        "stream",
        "messages_before",
        "attempts_before",
        "activity_before",
    ],
};
const COMMENT: Tool = Tool {
    name: "comment",
    description: "Post an issue comment. 이슈에 댓글을 답니다.",
    required: &["issue_id", "body"],
    optional: &[],
};
const COORDINATOR: &[Tool] = &[
    Tool {
        name: "list_issues",
        description: "List this department’s issues. 이 부서의 이슈 목록을 봅니다.",
        required: &[],
        optional: &["before"],
    },
    READ,
    Tool {
        name: "create_issue",
        description: "Open an issue in this department. 이 부서에 이슈를 만듭니다.",
        required: &["title", "body"],
        optional: &[],
    },
    Tool {
        name: "start_issue",
        description: "Start work on an issue. 이슈 작업을 시작합니다.",
        required: &["issue_id"],
        optional: &[],
    },
    Tool {
        name: "message_worker",
        description: "Send an issue worker input and start it if idle. 이슈 담당자에게 메시지를 보내고 대기 중이면 작업을 시작합니다.",
        required: &["issue_id", "body"],
        optional: &[],
    },
    COMMENT,
    Tool {
        name: "set_status",
        description: "Change the issue status. 이슈 상태를 변경합니다.",
        required: &["issue_id", "status"],
        optional: &[],
    },
    Tool {
        name: "stop_run",
        description: "Request a stop for a run. 실행 중지를 요청합니다.",
        required: &["target_run_id"],
        optional: &[],
    },
];
const WORKER: &[Tool] = &[
    READ,
    COMMENT,
    Tool {
        name: "ask_coordinator",
        description: "Ask your coordinator, then end your turn. 코디네이터에게 질문한 뒤 이번 턴을 마칩니다.",
        required: &["body"],
        optional: &[],
    },
    Tool {
        name: "request_review",
        description: "Request review of the assigned issue. 담당 이슈의 검토를 요청합니다.",
        required: &["issue_id"],
        optional: &[],
    },
];
const STREAMS: &[&str] = &["comments", "log"];
const STATUSES: &[&str] = &["open", "in_progress", "in_review", "done", "canceled"];

fn definitions(role: Role) -> &'static [Tool] {
    match role {
        Role::Coordinator => COORDINATOR,
        Role::Worker => WORKER,
    }
}

pub(in crate::runtime) fn tool_names(role: Role) -> impl ExactSizeIterator<Item = &'static str> {
    definitions(role).iter().map(|tool| tool.name)
}

pub(super) fn list(session: &Session) -> Value {
    let tools = definitions(session.role).iter().map(|tool| {
        let mut properties = Map::new();
        for &key in tool.required {
            let schema = match key {
                "title" => json!({"type":"string","minLength":1,"maxLength":MAX_TITLE_CHARS}),
                "body" => json!({"type":"string","minLength":usize::from(tool.name != "create_issue"),"maxLength":MAX_TEXT_CHARS}),
                "status" => json!({"type":"string","enum":STATUSES}),
                "issue_id" if session.role == Role::Worker => json!({"type":"string","format":"uuid","enum":[session.issue_id]}),
                _ => json!({"type":"string","format":"uuid"}),
            };
            properties.insert(key.into(), schema);
        }
        for &key in tool.optional {
            let schema = match key {
                "stream" => json!({"type":"string","enum":STREAMS}),
                _ => json!({"type":["string","null"],"format":"uuid"}),
            };
            properties.insert(key.into(), schema);
        }
        json!({
            "name":tool.name,
            "description":tool.description,
            "inputSchema":{
                "type":"object", "properties":properties,
                "required":tool.required, "additionalProperties":false
            }
        })
    }).collect::<Vec<_>>();
    json!({"tools":tools})
}

pub(in crate::runtime) fn validate_arguments<'a>(
    role: Role,
    issue_id: Option<Uuid>,
    name: &str,
    arguments: &'a Value,
) -> Result<&'a Map<String, Value>, ErrorCode> {
    let tool = definitions(role)
        .iter()
        .find(|tool| tool.name == name)
        .ok_or(ErrorCode::Forbidden)?;
    // The entire frame has already passed duplicate-key validation. Only
    // strings and nullable cursors can enter the product tool decoder.
    let fields = arguments.as_object().ok_or(ErrorCode::InvalidInput)?;
    if tool.required.iter().any(|key| !fields.contains_key(*key)) {
        return Err(ErrorCode::InvalidInput);
    }
    for (key, value) in fields {
        let key = key.as_str();
        if !tool.required.contains(&key) && !tool.optional.contains(&key) {
            return Err(ErrorCode::InvalidInput);
        }
        if value.is_null() && key != "stream" && tool.optional.contains(&key) {
            continue;
        }
        let text = value.as_str().ok_or(ErrorCode::InvalidInput)?;
        let valid = match key {
            "body" => {
                (name == "create_issue" || !text.trim().is_empty())
                    && text.chars().count() <= MAX_TEXT_CHARS
                    && !text.contains(|c: char| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
            }
            "title" => {
                !text.contains(char::is_control)
                    && !text.contains(['\u{2028}', '\u{2029}'])
                    && (1..=MAX_TITLE_CHARS).contains(&text.trim().chars().count())
            }
            "status" => STATUSES.contains(&text),
            "stream" => STREAMS.contains(&text),
            _ => {
                let id = text.parse::<Uuid>().map_err(|_| ErrorCode::InvalidInput)?;
                if key == "issue_id" && role == Role::Worker && issue_id != Some(id) {
                    return Err(ErrorCode::NotFound);
                }
                true
            }
        };
        if !valid {
            return Err(ErrorCode::InvalidInput);
        }
    }
    Ok(fields)
}

pub(super) fn payload(session: &Session, params: &Value, line: &[u8]) -> Result<String, ErrorCode> {
    let name = params["name"].as_str().ok_or(ErrorCode::InvalidInput)?;
    let empty = json!({});
    let arguments = params.get("arguments").unwrap_or(&empty);
    let fields = validate_arguments(session.role, session.issue_id, name, arguments)?;
    // Name came from the allowlist. Add only its discriminator, preserving
    // the original argument keys and values for server-side authorization.
    #[derive(Deserialize)]
    struct Call<'a> {
        #[serde(borrow)]
        params: Params<'a>,
    }
    #[derive(Deserialize)]
    struct Params<'a> {
        #[serde(borrow)]
        arguments: Option<&'a RawValue>,
    }
    let raw: Call = serde_json::from_slice(line).map_err(|_| ErrorCode::InvalidInput)?;
    let arguments = raw.params.arguments.map_or("{}", RawValue::get);
    let rest = arguments.strip_prefix('{').ok_or(ErrorCode::InvalidInput)?;
    let comma = if fields.is_empty() { "" } else { "," };
    let payload = format!(r#"{{"tool":"{name}"{comma}{rest}"#);
    if payload.len() > MAX_TOOL_BYTES {
        return Err(ErrorCode::TooLarge);
    }
    Ok(payload)
}
