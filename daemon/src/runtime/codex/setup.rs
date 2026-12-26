use std::collections::HashSet;

use akaito_protocol::{PAGE_SIZE, Role};
use serde_json::{Map, Value, json};

use super::{Error, LOST, Session, mcp, uuid};

pub(super) fn policy() -> Value {
    json!({
        "type":"workspaceWrite",
        "writableRoots":[],
        "networkAccess":false,
        "excludeTmpdirEnvVar":true,
        "excludeSlashTmp":true,
    })
}

impl Session {
    pub(super) async fn open(&mut self, resume: Option<&str>) -> Result<(), Error> {
        let init = self
            .call(
                "initialize",
                json!({
                    "clientInfo":{"name":"akaito", "version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":false, "explicitGatewayOauth":true},
                }),
            )
            .await?;
        if !init["userAgent"].is_string() || init["platformFamily"] != "unix" {
            return Err(Error::Unavailable);
        }
        self.pipe.write(json!({"method":"initialized"})).await?;

        // Thread config is merged with the installed config. Discover only
        // names, suppress unrelated tool inventories and explicitly disable
        // each inherited entry, without reading or editing the user's files.
        let names = self
            .call(
                "mcpServerStatus/list",
                json!({
                    "limit":PAGE_SIZE + 1, "connectorId":"akaito-none", "detail":"toolsAndAuthOnly",
                }),
            )
            .await?;
        let mut servers = Map::new();
        for entry in inventory(&names, PAGE_SIZE)? {
            let name = entry["name"].as_str().ok_or(Error::Unavailable)?;
            if name == "akaito"
                || name.is_empty()
                || name.len() > 128
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
                || servers
                    .insert(name.into(), json!({"enabled":false}))
                    .is_some()
            {
                return Err(Error::Unavailable);
            }
        }
        let relay = self.context.mcp();
        servers.insert(
            "akaito".into(),
            json!({
                "command":relay.executable, "args":["mcp"], "required":true,
                "env":{ (mcp::SOCKET_ENV):relay.socket, (mcp::SECRET_ENV):mcp::secret_hex(relay) },
            }),
        );
        let mut params = json!({
            "cwd":self.context.cwd(),
            "sandbox":"workspace-write", "approvalPolicy":"on-request", "approvalsReviewer":"user",
            "config":{
                "web_search":"disabled",
                "sandbox_workspace_write":{
                    "writable_roots":[], "network_access":false,
                    "exclude_slash_tmp":true, "exclude_tmpdir_env_var":true,
                },
                "mcp_servers":servers,
            },
        });
        let method = if let Some(id) = resume {
            params["threadId"] = id.into();
            params["excludeTurns"] = true.into();
            "thread/resume"
        } else {
            "thread/start"
        };
        let result = self.call(method, params).await?;
        self.check_policy(&result, "sandbox")?;
        self.bind(&result["thread"])?;
        if resume.is_some() && self.thread.as_deref() != resume {
            return Err(Error::InvalidContext);
        }

        let status = self
            .call(
                "mcpServerStatus/list",
                json!({
                    "threadId":self.thread, "limit":PAGE_SIZE + 2,
                }),
            )
            .await?;
        check_tools(&status, &servers, self.context.start().role)
    }

    pub(super) fn check_policy(&self, settings: &Value, sandbox: &str) -> Result<(), Error> {
        if settings["cwd"].as_str() != self.context.cwd().to_str()
            || settings["approvalPolicy"] != "on-request"
            || settings["approvalsReviewer"] != "user"
            || settings[sandbox] != policy()
        {
            return Err(LOST);
        }
        Ok(())
    }

    pub(super) fn bind(&mut self, thread: &Value) -> Result<(), Error> {
        let id = thread["id"].as_str().filter(|id| uuid(id)).ok_or(LOST)?;
        if self
            .thread
            .as_deref()
            .is_some_and(|previous| previous != id)
            || thread["cwd"].as_str() != self.context.cwd().to_str()
            || thread["status"]["type"] != "idle"
            || thread["ephemeral"] != false
            || !thread["parentThreadId"].is_null()
            || self.turn.is_some()
        {
            return Err(LOST);
        }
        self.thread = Some(id.into());
        Ok(())
    }
}

fn inventory(status: &Value, limit: usize) -> Result<&[Value], Error> {
    status["data"]
        .as_array()
        .filter(|entries| entries.len() <= limit && status["nextCursor"].is_null())
        .map(Vec::as_slice)
        .ok_or(Error::Unavailable)
}

fn check_tools(status: &Value, servers: &Map<String, Value>, role: Role) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for entry in inventory(status, PAGE_SIZE + 1)? {
        let name = entry["name"].as_str().ok_or(Error::Unavailable)?;
        let tools = entry["tools"].as_object().ok_or(Error::Unavailable)?;
        if !servers.contains_key(name)
            || !seen.insert(name)
            || ["resources", "resourceTemplates"].iter().any(|field| {
                entry
                    .get(*field)
                    .is_some_and(|value| value.as_array().is_none_or(|items| !items.is_empty()))
            })
        {
            return Err(Error::Unavailable);
        }
        if name == "akaito" {
            let mut expected = mcp::tool_names(role);
            if entry["runtimeStatus"] != "connected"
                || !entry["toolsError"].is_null()
                || !entry["httpUrl"].is_null()
                || !entry["httpOrigin"].is_null()
                || !entry["pluginId"].is_null()
                || tools.len() != expected.len()
                || !expected.all(|tool| tools.get(tool).is_some_and(|data| data["name"] == tool))
            {
                return Err(Error::Unavailable);
            }
        } else if entry["runtimeStatus"] != "disabled" || !tools.is_empty() {
            return Err(Error::Unavailable);
        }
    }
    if seen.len() != servers.len() {
        return Err(Error::Unavailable);
    }
    Ok(())
}
