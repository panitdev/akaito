use std::num::NonZeroU8;

use serde::{Deserialize, Deserializer, Serialize, de};
use sqlx::Row;
use uuid::Uuid;

use super::{ErrorCode, Receipt, scope::Scope, views::ActorKind};
use crate::workspace::name_key;

mod mentions;
mod workers;

pub use mentions::store_result_mentions;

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
    pub struct Coordinator {
        #[serde(deserialize_with="super::string_enum")]
        pub provider: akaito_agent::Provider,
        #[serde(deserialize_with="super::title")]
        pub model: String,
    }
}

fn selection<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<Coordinator>>, D::Error> {
    Option::<Coordinator>::deserialize(d).map(Some)
}

object_input! {
    #[serde(deny_unknown_fields)]
    pub struct DepartmentSettings {
        #[serde(deserialize_with = "department_name")]
        pub name: String,
        #[serde(default, deserialize_with = "coordinator_name")]
        pub coordinator_name: Option<String>,
        #[serde(default,deserialize_with="selection",skip_serializing_if="Option::is_none")]
        pub coordinator: Option<Option<Coordinator>>,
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
            #[serde(default, deserialize_with = "selection")]
            coordinator: Option<Option<Coordinator>>,
            repository_id: Uuid,
            #[serde(deserialize_with = "super::string_enum")]
            runtime: Runtime,
            run_limit: NonZeroU8,
        },
    }
    let Input::Object {
        name,
        coordinator_name,
        coordinator,
        repository_id,
        runtime,
        run_limit,
    } = Input::deserialize(input)?;
    Ok(DepartmentSettings {
        name,
        coordinator_name,
        coordinator,
        repository_id,
        runtime,
        run_limit,
    })
}

fn default_run_limit() -> NonZeroU8 {
    NonZeroU8::new(2).unwrap()
}

fn checked_name<E: de::Error>(value: &str) -> Result<String, E> {
    valid_name(value)
        .map(str::to_owned)
        .ok_or_else(|| E::custom("invalid_name"))
}

fn valid_name(value: &str) -> Option<&str> {
    let name = value.trim();
    (!name.is_empty() && name.chars().count() <= 120 && !name.contains(char::is_control))
        .then_some(name)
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

fn department_receipt(department_id: String) -> Receipt {
    Receipt {
        department_id,
        issue_id: None,
        message_id: None,
        run_id: None,
        delivery: None,
    }
}

impl Scope {
    // The writer lock is already held. Check the normalized keys before any
    // writes to distinguish a workspace collision from a retired worker.
    async fn check_settings(
        &mut self,
        id: Option<&str>,
        settings: &mut DepartmentSettings,
    ) -> Result<(String, String), ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        settings.name = valid_name(&settings.name)
            .ok_or(ErrorCode::InvalidInput)?
            .to_owned();
        settings.coordinator_name = settings
            .coordinator_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                valid_name(s)
                    .map(str::to_owned)
                    .ok_or(ErrorCode::InvalidInput)
            })
            .transpose()?;
        let department = name_key(&settings.name);
        let coordinator = name_key(
            settings
                .coordinator_name
                .as_deref()
                .unwrap_or(&settings.name),
        );
        if department.is_empty() || coordinator.is_empty() {
            return Err(ErrorCode::InvalidInput);
        }
        let (duplicate, occupied): (bool, bool) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM department
                           WHERE workspace_id = ?1 AND name_key = ?4 AND id IS NOT ?3),
                    EXISTS(SELECT 1 FROM actor WHERE workspace_id = ?1 AND department_id = ?3
                           AND kind = 'worker' AND name_key IN (?4, ?5))
             FROM repository WHERE workspace_id = ?1 AND id = ?2
               AND (?3 IS NULL OR EXISTS(SELECT 1 FROM department WHERE workspace_id = ?1 AND id = ?3))",
        )
        .bind(&self.workspace_id)
        .bind(settings.repository_id.to_string())
        .bind(id)
        .bind(&department)
        .bind(&coordinator)
        .fetch_one(&mut *self.tx)
        .await?;
        if duplicate {
            return Err(ErrorCode::DepartmentNameTaken);
        }
        if occupied {
            return Err(ErrorCode::ActorNameTaken);
        }
        Ok((department, coordinator))
    }

    async fn configure(
        &mut self,
        id: &str,
        settings: &DepartmentSettings,
    ) -> Result<(), ErrorCode> {
        let Some(config) = &settings.coordinator else {
            return Ok(());
        };
        let value = config.as_ref().map(|v| serde_json::json!(v).to_string());
        let old: Option<String> = sqlx::query_scalar(
            "SELECT coordinator_config FROM department WHERE workspace_id=? AND id=?",
        )
        .bind(&self.workspace_id)
        .bind(id)
        .fetch_one(&mut *self.tx)
        .await?;
        if old == value {
            return Ok(());
        }
        if let Some(config) = config {
            sqlx::query("SELECT 1 FROM provider_key WHERE workspace_id=? AND provider=?")
                .bind(&self.workspace_id)
                .bind(config.provider.name())
                .fetch_one(&mut *self.tx)
                .await?;
        } else {
            self.end_wakeup(id, "switched", None).await?;
        }
        sqlx::query("UPDATE department SET coordinator_config=? WHERE workspace_id=? AND id=?")
            .bind(&value)
            .bind(&self.workspace_id)
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        self.activity(
            id,
            None,
            "coordinator_configured",
            old.as_deref(),
            value.as_deref(),
        )
        .await
    }

    pub async fn create_department(
        &mut self,
        mut settings: DepartmentSettings,
    ) -> Result<Receipt, ErrorCode> {
        let (department_key, coordinator_key) = self.check_settings(None, &mut settings).await?;
        let id = Uuid::new_v4().to_string();
        let coordinator_id = Uuid::new_v4().to_string();
        let home_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO department (workspace_id, id, name, name_key, coordinator_id, home_id,
                                     repository_id, runtime, run_limit, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(&id)
        .bind(&settings.name)
        .bind(department_key)
        .bind(&coordinator_id)
        .bind(&home_id)
        .bind(settings.repository_id.to_string())
        .bind(settings.runtime)
        .bind(settings.run_limit.get())
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO actor (workspace_id, id, kind, department_id, name, name_key, name_overridden)
             VALUES (?, ?, 'coordinator', ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(&coordinator_id)
        .bind(&id)
        .bind(settings.coordinator_name.as_ref().unwrap_or(&settings.name))
        .bind(coordinator_key)
        .bind(settings.coordinator_name.is_some())
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO conversation (workspace_id, id, department_id, kind) VALUES (?, ?, ?, 'home')",
        )
        .bind(&self.workspace_id)
        .bind(home_id)
        .bind(&id)
        .execute(&mut *self.tx)
        .await?;
        self.activity(&id, None, "department_created", None, Some(&settings.name))
            .await?;
        self.configure(&id, &settings).await?;
        Ok(department_receipt(id))
    }

    pub async fn update_department(
        &mut self,
        department_id: Uuid,
        mut settings: DepartmentSettings,
    ) -> Result<Receipt, ErrorCode> {
        let id = department_id.to_string();
        let (department_key, coordinator_key) =
            self.check_settings(Some(&id), &mut settings).await?;
        let old = sqlx::query(
            "SELECT d.name, a.name AS coordinator, a.name_overridden, d.repository_id, d.runtime, d.run_limit
             FROM department d JOIN actor a ON a.workspace_id = d.workspace_id AND a.id = d.coordinator_id
             WHERE d.workspace_id = ? AND d.id = ?",
        )
        .bind(&self.workspace_id)
        .bind(&id)
        .fetch_one(&mut *self.tx)
        .await?;
        let coordinator = settings.coordinator_name.as_ref().unwrap_or(&settings.name);
        let overridden = settings.coordinator_name.is_some();
        // A different default repository applies to future worktrees only.
        sqlx::query(
            "UPDATE department SET name = ?, name_key = ?, repository_id = ?, runtime = ?, run_limit = ?
             WHERE workspace_id = ? AND id = ?",
        )
        .bind(&settings.name)
        .bind(department_key)
        .bind(settings.repository_id.to_string())
        .bind(settings.runtime)
        .bind(settings.run_limit.get())
        .bind(&self.workspace_id)
        .bind(&id)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "UPDATE actor SET name = ?, name_key = ?, name_overridden = ?
             WHERE workspace_id = ? AND department_id = ? AND kind = 'coordinator'",
        )
        .bind(coordinator)
        .bind(coordinator_key)
        .bind(overridden)
        .bind(&self.workspace_id)
        .bind(&id)
        .execute(&mut *self.tx)
        .await?;

        for (action, before, after) in [
            (
                "department_renamed",
                old.try_get::<&str, _>("name")?,
                &settings.name,
            ),
            (
                "coordinator_renamed",
                old.try_get::<&str, _>("coordinator")?,
                coordinator,
            ),
        ] {
            if before != after {
                self.activity(&id, None, action, Some(before), Some(after))
                    .await?;
            }
        }
        let before = serde_json::json!({
            "repository_id": old.try_get::<&str,_>("repository_id")?,
            "runtime": old.try_get::<Runtime,_>("runtime")?,
            "run_limit": old.try_get::<u8,_>("run_limit")?,
            "name_overridden": old.try_get::<bool,_>("name_overridden")?,
        });
        let after = serde_json::json!({
            "repository_id": settings.repository_id,
            "runtime": settings.runtime,
            "run_limit": settings.run_limit,
            "name_overridden": overridden,
        });
        if before != after {
            self.activity(
                &id,
                None,
                "department_updated",
                Some(&before.to_string()),
                Some(&after.to_string()),
            )
            .await?;
        }
        self.configure(&id, &settings).await?;
        Ok(department_receipt(id))
    }
}
