use std::num::NonZeroU8;

use serde::{Deserialize, Deserializer, Serialize, de};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Runtime {
    Fake,
    Codex,
    #[serde(rename = "opencode")]
    #[sqlx(rename = "opencode")]
    OpenCode,
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct DepartmentSettings {
        #[serde(deserialize_with = "department_name")]
        pub name: String,
        #[serde(default, deserialize_with = "coordinator_name")]
        pub coordinator_name: Option<String>,
        pub repository_id: Uuid,
        #[serde(deserialize_with = "super::string_enum")]
        pub runtime: Runtime,
        #[serde(default = "default_run_limit")]
        pub run_limit: NonZeroU8,
    }
}

// A rename must explicitly preserve or clear the coordinator override and
// must not silently reset concurrency. Require both keys on replacement.
pub(super) fn replacement<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<DepartmentSettings, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Input {
        Object {
            #[serde(deserialize_with = "department_name")]
            name: String,
            #[serde(deserialize_with = "coordinator_name")]
            coordinator_name: Option<String>,
            repository_id: Uuid,
            #[serde(deserialize_with = "super::string_enum")]
            runtime: Runtime,
            run_limit: NonZeroU8,
        },
    }
    let Input::Object {
        name,
        coordinator_name,
        repository_id,
        runtime,
        run_limit,
    } = Input::deserialize(input)?;
    Ok(DepartmentSettings {
        name,
        coordinator_name,
        repository_id,
        runtime,
        run_limit,
    })
}

fn default_run_limit() -> NonZeroU8 {
    NonZeroU8::new(2).unwrap()
}

fn checked_name<E: de::Error>(value: &str) -> Result<String, E> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 120 || name.contains(char::is_control) {
        return Err(E::custom("invalid_name"));
    }
    Ok(name.to_owned())
}

fn department_name<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    checked_name(&String::deserialize(input)?)
}

fn coordinator_name<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(input)?
        .filter(|name| !name.trim().is_empty())
        .map(|name| checked_name(&name))
        .transpose()
}
