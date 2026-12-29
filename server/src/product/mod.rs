use axum::http::StatusCode;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, IntoDeserializer},
};
use uuid::Uuid;

// Serde accepts positional arrays for both structs and internally tagged
// enums. Feed its generated decoder a map, preserving duplicate keys.
macro_rules! object_input {
    ($(#[$attr:meta])* pub $kind:ident $name:ident $fields:tt) => {
        #[derive(Debug, PartialEq, Eq, serde::Serialize)]
        $(#[$attr])*
        pub $kind $name $fields

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
                type Target = $name;
                #[derive(serde::Deserialize)]
                #[serde(remote = "Target")]
                $(#[$attr])*
                $kind Fields $fields

                struct Object;
                impl<'de> Visitor<'de> for Object {
                    type Value = Target;

                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str("an object")
                    }

                    fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Target, M::Error> {
                        Fields::deserialize(MapAccessDeserializer::new(map))
                    }
                }
                input.deserialize_map(Object)
            }
        }
    }
}

pub(crate) use object_input;

pub(crate) mod api;
pub(crate) mod builtin;
pub mod departments;
pub mod dispatch;
pub mod issues;
pub mod runs;
pub mod scope;
pub mod views;

use departments::DepartmentSettings;
use issues::{IssueStatus, MessageStream};
use runs::Delivery;

// Unit variants would otherwise also accept {"done": null}.
pub(crate) fn string_enum<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(input)?.into_deserializer())
}

fn stream<'de, D: Deserializer<'de>>(input: D) -> Result<Option<MessageStream>, D::Error> {
    string_enum(input).map(Some)
}

fn title<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let value = String::deserialize(input)?;
    if value.contains(char::is_control) || value.contains(['\u{2028}', '\u{2029}']) {
        return Err(de::Error::custom("invalid_title"));
    }
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 240 {
        return Err(de::Error::custom("invalid_title"));
    }
    Ok(value.to_owned())
}

fn issue_body<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let value = String::deserialize(input)?;
    if value.chars().count() > 16_384
        || value.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(de::Error::custom("invalid_body"));
    }
    Ok(value)
}

fn optional_title<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    title(input).map(Some)
}

fn optional_body<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    issue_body(input).map(Some)
}

fn message_body<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let body = issue_body(input)?;
    if body.trim().is_empty() {
        return Err(de::Error::custom("empty_message"));
    }
    Ok(body)
}

object_input! {
    #[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
    pub enum HumanAction {
        CreateDepartment {
            settings: DepartmentSettings,
        },
        UpdateDepartment {
            department_id: Uuid,
            #[serde(deserialize_with = "departments::replacement")]
            settings: DepartmentSettings,
        },
        SaveDepartment {
            department_id: Uuid,
            #[serde(deserialize_with = "departments::replacement")]
            expected_settings: DepartmentSettings,
            #[serde(deserialize_with = "departments::replacement")]
            settings: DepartmentSettings,
        },
        CancelWakeup {
            department_id: Uuid,
            request_id: Uuid,
        },
        Chat {
            department_id: Uuid,
            #[serde(deserialize_with = "message_body")]
            body: String,
        },
        CreateIssue {
            department_id: Uuid,
            #[serde(deserialize_with = "title")]
            title: String,
            #[serde(deserialize_with = "issue_body")]
            body: String,
            origin_message_id: Option<Uuid>,
        },
        AddRelation {issue_id:Uuid,related_id:Uuid},
        RemoveRelation {issue_id:Uuid,related_id:Uuid},
        SetPriority {
            issue_id: Uuid,
            #[serde(deserialize_with = "string_enum")]
            priority: issues::Priority,
        },
        AddLabel { issue_id: Uuid, label: String },
        RemoveLabel { issue_id: Uuid, label: String },
        UpdateIssue {
            issue_id: Uuid,
            #[serde(default, deserialize_with = "optional_title", skip_serializing_if = "Option::is_none")]
            title: Option<String>,
            #[serde(default, deserialize_with = "optional_body", skip_serializing_if = "Option::is_none")]
            body: Option<String>,
        },
        Comment {
            issue_id: Uuid,
            #[serde(deserialize_with = "message_body")]
            body: String,
            #[serde(default, deserialize_with = "stream", skip_serializing_if = "Option::is_none")]
            stream: Option<MessageStream>,
        },
        ThreadComment {
            issue_id: Uuid,
            #[serde(deserialize_with = "message_body")]
            body: String,
            #[serde(default, deserialize_with = "stream", skip_serializing_if = "Option::is_none")]
            stream: Option<MessageStream>,
        },
        StartIssue {
            issue_id: Uuid,
            #[serde(default)]
            fresh: bool,
        },
        StartFresh {
            issue_id: Uuid,
            expected_worker_id: Uuid,
        },
        MarkDone {
            issue_id: Uuid,
            #[serde(deserialize_with = "Deserialize::deserialize")]
            reviewed_run_id: Option<Uuid>,
        },
        SetStatus {
            issue_id: Uuid,
            #[serde(deserialize_with = "string_enum")]
            status: IssueStatus,
        },
        StopRun {
            target_run_id: Uuid,
        },
    }
}

object_input! {
    #[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
    pub enum Tool {
        NotifyWhenOnline {
            #[serde(deserialize_with = "message_body")]
            note: String,
            issue_id: Option<Uuid>,
        },
        ListIssues {
            before: Option<Uuid>,
        },
        ReadIssue {
            issue_id: Uuid,
            #[serde(default, deserialize_with = "stream", skip_serializing_if = "Option::is_none")]
            stream: Option<MessageStream>,
            messages_before: Option<Uuid>,
            attempts_before: Option<Uuid>,
            activity_before: Option<Uuid>,
        },
        CreateIssue {
            #[serde(deserialize_with = "title")]
            title: String,
            #[serde(deserialize_with = "issue_body")]
            body: String,
        },
        StartIssue {
            issue_id: Uuid,
        },
        Comment {
            issue_id: Uuid,
            #[serde(deserialize_with = "message_body")]
            body: String,
        },
        SetStatus {
            issue_id: Uuid,
            #[serde(deserialize_with = "string_enum")]
            status: IssueStatus,
        },
        StopRun {
            target_run_id: Uuid,
        },
        MessageWorker {
            issue_id: Uuid,
            #[serde(deserialize_with = "message_body")]
            body: String,
        },
        AskCoordinator {
            #[serde(deserialize_with = "message_body")]
            body: String,
        },
        RequestReview {
            issue_id: Uuid,
        },
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub department_id: String,
    pub issue_id: Option<String>,
    pub message_id: Option<String>,
    pub run_id: Option<String>,
    pub delivery: Option<Delivery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    Forbidden,
    NotFound,
    InvalidInput,
    DepartmentNameTaken,
    ActorNameTaken,
    IdempotencyConflict,
    RunActive,
    RunUnknown,
    IssueLimitReached,
    LabelLimitReached,
    RelationLimitReached,
    Internal,
}

impl ErrorCode {
    pub fn status(self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
            Self::DepartmentNameTaken
            | Self::ActorNameTaken
            | Self::IdempotencyConflict
            | Self::RunActive
            | Self::RunUnknown
            | Self::IssueLimitReached
            | Self::LabelLimitReached
            | Self::RelationLimitReached => StatusCode::CONFLICT,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
}

impl From<sqlx::Error> for ErrorCode {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::RowNotFound => Self::NotFound,
            _ => Self::Internal,
        }
    }
}

impl axum::response::IntoResponse for ErrorCode {
    fn into_response(self) -> axum::response::Response {
        (self.status(), axum::Json(ErrorBody { code: self })).into_response()
    }
}
