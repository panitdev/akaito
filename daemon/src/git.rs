//! Only local registration accepts a path. Every checkout for a run is derived
//! from the authenticated journal and a UUID under this machine's private data.

mod command;
mod receipt;
mod repository;

use std::path::{Path, PathBuf};

use akaito_protocol::{Checkout, Client, Role, Runtime, Start};
use uuid::Uuid;

use crate::{Error, Result, Store};
use command::git;
use receipt::Mode;
use repository::{Repository, absent, is_oid, path_str, resolve};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub repository_id: Uuid,
    pub name: String,
    pub default_branch: Option<String>,
}

pub async fn register(store: &Store, path: &Path) -> Result<Registration> {
    let workspace: String = sqlx::query_scalar("SELECT workspace_id FROM machine")
        .fetch_optional(store.pool())
        .await?
        .ok_or(Error::InvalidData)?;
    path_str(path)?;
    let root = path.canonicalize().map_err(|_| Error::Repository)?;
    let repo = Repository::inspect(&root, store.dir(), None, false)
        .await
        .map_err(|_| Error::Repository)?;
    resolve(&root, &repo.head).await?;
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Repository)?;
    let default_branch = repo.head.strip_prefix("refs/heads/");
    let repository_id = Uuid::new_v4();
    Client::Register {
        repository_id,
        name: name.to_owned(),
        default_branch: default_branch.map(str::to_owned),
    }
    .validate()
    .map_err(|_| Error::Repository)?;

    let proof = receipt::identities(&[&root, &repo.common])?;
    let dir = receipt::directory(store.dir(), "registrations", true)?;
    let _lock = receipt::lock_registrations(&dir).await?;
    let existing: Option<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, root, common_dir, name, default_branch FROM repository
         WHERE workspace_id=? AND (root=? OR common_dir=?)",
    )
    .bind(&workspace)
    .bind(path_str(&root)?)
    .bind(path_str(&repo.common)?)
    .fetch_optional(store.pool())
    .await?;
    if receipt::identities(&[&root, &repo.common])? != proof {
        return Err(Error::Repository);
    }
    if let Some((id, registered_root, common, name, default_branch)) = existing {
        let repository_id: Uuid = id.parse()?;
        if root != Path::new(&registered_root) || repo.common != Path::new(&common) {
            return Err(Error::Repository);
        }
        receipt::verify_registration(&dir, repository_id, &proof)?;
        return Ok(Registration {
            repository_id,
            name,
            default_branch,
        });
    }
    // The receipt must be durable before the database admits the repository.
    // A crash here can leave an unused receipt, never an unverified binding.
    let mut file = receipt::open(&dir, &repository_id.to_string(), Mode::Create)?;
    receipt::confirm(&mut file, &dir, &proof, true)?;
    sqlx::query(
        "INSERT INTO repository (workspace_id,id,root,common_dir,base_ref,name,default_branch)
         VALUES (?,?,?,?,?,?,?)",
    )
    .bind(workspace)
    .bind(repository_id.to_string())
    .bind(path_str(&root)?)
    .bind(path_str(&repo.common)?)
    .bind(&repo.head)
    .bind(name)
    .bind(default_branch)
    .execute(store.pool())
    .await?;
    Ok(Registration {
        repository_id,
        name: name.to_owned(),
        default_branch: default_branch.map(str::to_owned),
    })
}

#[derive(sqlx::FromRow)]
struct Reservation {
    workspace_id: String,
    root: String,
    common_dir: String,
    base_ref: String,
    base_revision: Option<String>,
    branch: Option<String>,
    state: String,
    add_claimed: bool,
}

async fn reservation(store: &Store, start: &Start, checkout: &str) -> Result<Reservation> {
    let role = match start.role {
        Role::Coordinator => "coordinator",
        Role::Worker => "worker",
    };
    let runtime = match start.runtime {
        Runtime::Fake => "fake",
        Runtime::Codex => "codex",
        Runtime::OpenCode => "opencode",
    };
    sqlx::query_as(
        "SELECT m.workspace_id,p.root,p.common_dir,p.base_ref,c.base_revision,c.branch,c.state,c.add_claimed
         FROM machine m
         JOIN repository p ON p.workspace_id=m.workspace_id
         JOIN checkout c ON c.workspace_id=p.workspace_id AND c.repository_id=p.id
         JOIN runtime_session s ON s.workspace_id=c.workspace_id AND s.checkout_id=c.id
             AND s.repository_id=p.id AND s.issue_id IS c.issue_id
         JOIN run r ON r.workspace_id=s.workspace_id AND r.session_id=s.id AND r.checkout_id=c.id
         JOIN command k ON k.workspace_id=r.workspace_id AND k.run_id=r.id
         WHERE p.id=? AND c.id=? AND c.issue_id IS ? AND s.id=? AND s.actor_id=?
             AND s.department_id=? AND s.role=? AND s.runtime=? AND r.id=?
             AND r.phase='launched' AND r.stopping=0 AND k.kind='start' AND k.id=? AND k.launch=1",
    )
    .bind(start.repository_id.to_string())
    .bind(checkout)
    .bind(start.issue.as_ref().map(|i| i.id.to_string()))
    .bind(start.session_id.to_string())
    .bind(start.actor_id.to_string())
    .bind(start.department_id.to_string())
    .bind(role)
    .bind(runtime)
    .bind(start.run_id.to_string())
    .bind(start.command_id.to_string())
    .fetch_optional(store.pool())
    .await?
    .ok_or(Error::InvalidData)
}

/// The journal authorizes launch once. Preparing verifies that authorization
/// before any filesystem work and again before handing the directory back.
pub async fn prepare(store: &Store, start: &Start) -> Result<(PathBuf, Option<Checkout>)> {
    start.validate().map_err(|_| Error::InvalidData)?;
    let id = start
        .issue
        .as_ref()
        .map_or(start.session_id, |i| i.worktree_id)
        .to_string();
    let row = reservation(store, start, &id).await?;
    let root = Path::new(&row.root);
    let common = Path::new(&row.common_dir);
    let branch = start.issue.as_ref().map(|_| format!("akaito/{id}"));
    let pinned = row.base_revision.is_some();
    let fresh = !row.add_claimed && row.state == "creating";
    if pinned && branch != row.branch {
        return Err(Error::Checkout);
    }
    let verify_source = || async {
        let registrations = receipt::directory(store.dir(), "registrations", false)?;
        receipt::verify_registration(
            &registrations,
            start.repository_id,
            &receipt::identities(&[root, common])?,
        )?;
        Repository::inspect(root, store.dir(), Some(common), false)
            .await
            .map_err(|_| Error::Repository)
    };
    verify_source().await?;
    let base = match row.base_revision {
        Some(base) if is_oid(&base) => base,
        Some(_) => return Err(Error::Checkout),
        None => {
            let base = resolve(root, &row.base_ref).await?;
            // A correctable conflict must not consume the one creation attempt.
            preflight(store, root, common, &id, branch.as_deref(), true)
                .await
                .map_err(|_| Error::Checkout)?;
            // Commit the pin before any Git mutation. A retry keeps this exact base.
            let pinned = sqlx::query(
                "UPDATE checkout SET base_revision=?,branch=?
                 WHERE workspace_id=? AND id=? AND state='creating' AND base_revision IS NULL
                   AND EXISTS (SELECT 1 FROM run WHERE workspace_id=checkout.workspace_id
                   AND id=? AND phase='launched' AND stopping=0)",
            )
            .bind(&base)
            .bind(&branch)
            .bind(&row.workspace_id)
            .bind(&id)
            .bind(start.run_id.to_string())
            .execute(store.pool())
            .await?;
            if pinned.rows_affected() != 1 {
                return Err(Error::Checkout);
            }
            base
        }
    };
    // A pin without a creation claim can be resumed by a later authorized
    // launch. Verify all paths again, even if the original pin just committed.
    if fresh {
        verify_source().await?;
        preflight(store, root, common, &id, branch.as_deref(), false)
            .await
            .map_err(|_| Error::Checkout)?;
    }
    let parent =
        receipt::directory(store.dir(), "worktrees", false).map_err(|_| Error::Checkout)?;
    let target = parent.join(&id);
    let mode = match (fresh, pinned) {
        (false, _) => Mode::Verify,
        (true, false) => Mode::Create,
        (true, true) => Mode::ResumePin,
    };
    let mut receipt = receipt::open(&parent, &id, mode).map_err(|_| Error::Checkout)?;
    receipt.try_lock().map_err(|_| Error::Checkout)?;
    if fresh {
        if receipt.metadata()?.len() != 0 {
            return Err(Error::Checkout);
        }
        // Never repeat this claim, even if Git fails or its result disappears.
        let claim = sqlx::query(
            "UPDATE checkout SET add_claimed=1 WHERE workspace_id=? AND id=?
               AND state='creating' AND add_claimed=0 AND base_revision=?
               AND EXISTS (SELECT 1 FROM run WHERE workspace_id=checkout.workspace_id
                 AND id=? AND checkout_id=checkout.id AND phase='launched')",
        )
        .bind(&row.workspace_id)
        .bind(&id)
        .bind(&base)
        .bind(start.run_id.to_string())
        .execute(store.pool())
        .await?;
        if claim.rows_affected() != 1 {
            return Err(Error::Checkout);
        }
        // The claim may have waited on another SQLite writer. Verify the
        // registration and Git configuration again before any mutation.
        verify_source().await?;
        preflight(store, root, common, &id, branch.as_deref(), false)
            .await
            .map_err(|_| Error::Checkout)?;
        let mut args = vec!["worktree", "add", "--quiet", "--lock"];
        if let Some(branch) = branch.as_deref() {
            args.extend(["-b", branch]);
        } else {
            args.push("--detach");
        }
        args.extend(["--", path_str(&target)?, &base]);
        git(root, &args).await.map_err(|_| Error::Checkout)?;
    }
    let admin = common.join("worktrees").join(&id);
    let linked_ids = || receipt::identities(&[&target, &admin]).map_err(|_| Error::Checkout);
    let identities = linked_ids()?;
    let proof = format!("{id} {base}\n{identities}");
    if !fresh {
        receipt::confirm(&mut receipt, &parent, &proof, false).map_err(|_| Error::Checkout)?;
    }
    let linked = Repository::inspect(&target, store.dir(), Some(common), true)
        .await
        .map_err(|_| Error::Checkout)?;
    if linked.head.strip_prefix("refs/heads/") != branch.as_deref() {
        return Err(Error::Checkout);
    }
    let head = resolve(&target, &linked.head)
        .await
        .map_err(|_| Error::Checkout)?;
    if head != base {
        if row.state == "creating" {
            return Err(Error::Checkout);
        }
        git(&target, &["merge-base", "--is-ancestor", &base, &head])
            .await
            .map_err(|_| Error::Checkout)?;
    }

    if fresh {
        receipt::confirm(&mut receipt, &parent, &proof, true).map_err(|_| Error::Checkout)?;
    }
    if row.state == "creating" {
        let ready = sqlx::query(
            "UPDATE checkout SET state='ready' WHERE workspace_id=? AND id=? AND state='creating'",
        )
        .bind(&row.workspace_id)
        .bind(&id)
        .execute(store.pool())
        .await?;
        if ready.rows_affected() != 1 {
            return Err(Error::Checkout);
        }
    }
    reservation(store, start, &id).await?;
    if linked_ids()? != identities {
        return Err(Error::Checkout);
    }
    Ok((
        target,
        branch.map(|branch| Checkout {
            branch,
            base_revision: base,
        }),
    ))
}

async fn preflight(
    store: &Store,
    root: &Path,
    common: &Path,
    id: &str,
    branch: Option<&str>,
    create_parent: bool,
) -> Result<()> {
    if let Some(branch) = branch {
        // Also catch packed refs and namespace conflicts with either a
        // parent or a child of the fixed branch. Other issue branches coexist.
        let conflicts = git(
            root,
            &[
                "branch",
                "--list",
                "--format=%(refname)",
                "--",
                "akaito",
                branch,
                &format!("{branch}/*"),
            ],
        )
        .await?;
        if !conflicts.is_empty() {
            return Err(Error::Checkout);
        }
        for prefix in ["refs/heads", "logs/refs/heads"] {
            let reference = common.join(prefix).join(branch);
            absent(&reference)?;
            absent(&reference.with_extension("lock"))?;
        }
    }
    let parent = receipt::directory(store.dir(), "worktrees", create_parent)?;
    let target = parent.join(id);
    let admin = common.join("worktrees").join(id);
    path_str(&target)?;
    path_str(&admin)?;
    absent(&admin)?;
    absent(&target)?;
    if create_parent {
        absent(&target.with_extension("receipt"))?;
    }
    Ok(())
}
