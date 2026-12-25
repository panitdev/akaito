use std::{
    fs::{Metadata, OpenOptions},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use super::command::git;
use crate::{Error, Result};

const MAX_PATH: u64 = 4096;

pub(super) fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| s.len() <= MAX_PATH as usize && !s.contains(char::is_control))
        .ok_or(Error::Repository)
}

pub(super) fn check_dir(path: &Path) -> Result<Metadata> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || path.canonicalize()? != path {
        return Err(Error::Repository);
    }
    Ok(meta)
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => Err(Error::Repository),
        #[cfg(unix)]
        Ok(meta) if meta.is_file() && std::os::unix::fs::MetadataExt::nlink(&meta) != 1 => {
            Err(Error::Repository)
        }
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn absent(path: &Path) -> Result<()> {
    metadata(path)?
        .is_none()
        .then_some(())
        .ok_or(Error::Repository)
}

fn require_file(path: &Path) -> Result<()> {
    if !metadata(path)?.is_some_and(|m| m.is_file()) {
        return Err(Error::Repository);
    }
    Ok(())
}

fn line(path: &Path) -> Result<String> {
    require_file(path)?;
    let mut value = String::new();
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let limit = MAX_PATH + 16;
    options
        .read(true)
        .open(path)?
        .take(limit)
        .read_to_string(&mut value)?;
    if value.len() >= limit as usize {
        return Err(Error::Repository);
    }
    if value.ends_with('\n') {
        value.pop();
    }
    if value.is_empty() || value.contains(char::is_control) {
        return Err(Error::Repository);
    }
    Ok(value)
}

/// Resolve a Git pointer only after checking the marker itself. Accept relative
/// links, but no symlink in either half of the administrative link.
fn pointer(base: &Path, text: &str) -> Result<PathBuf> {
    let path = base.join(text);
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if part.symlink_metadata()?.is_symlink() {
            return Err(Error::Repository);
        }
    }
    Ok(path.canonicalize()?)
}

async fn config(path: &Path) -> Result<()> {
    let Some(meta) = metadata(path)? else {
        return Ok(());
    };
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err(Error::Repository);
    }
    // Run outside the repository, with no discovery of local config. Never
    // request a value, follow an include, or surface a subsection name.
    let keys = git(
        Path::new("/"),
        &[
            "config",
            "--file",
            path_str(path)?,
            "--no-includes",
            "--name-only",
            "--null",
            "--list",
        ],
    )
    .await?;
    for key in keys.split_terminator('\0') {
        let key = key.to_ascii_lowercase();
        if matches!(
            key.split('.').next(),
            Some("include" | "includeif" | "filter" | "hook" | "fsmonitor")
        ) || matches!(
            key.as_str(),
            "core.worktree"
                | "core.alternaterefscommand"
                | "core.prefersymlinkrefs"
                | "core.sparsecheckout"
                | "core.gitproxy"
                | "core.sshcommand"
                | "core.unsetenvvars"
                | "extensions.partialclone"
                | "gc.recentobjectshook"
        ) || key.starts_with("remote.") && key.ends_with(".promisor")
        {
            return Err(Error::Repository);
        }
    }
    Ok(())
}

pub(super) fn is_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// show-ref --verify requires this exact local ref. Never fall back to a tag,
/// remote or a newly selected HEAD when the registered branch disappears.
pub(super) async fn resolve(root: &Path, reference: &str) -> Result<String> {
    let oid = if reference.starts_with("refs/heads/") {
        let hash = git(root, &["show-ref", "--verify", "--hash", "--", reference]).await?;
        hash.strip_suffix('\n').ok_or(Error::Repository)?.to_owned()
    } else {
        reference.to_owned()
    };
    if !is_oid(&oid)
        || git(
            root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{oid}^{{commit}}"),
            ],
        )
        .await?
            != format!("{oid}\n")
    {
        return Err(Error::Repository);
    }
    Ok(oid)
}

pub(super) struct Repository {
    pub common: PathBuf,
    pub head: String,
}

impl Repository {
    /// Check both directions of a linked checkout before allowing repository
    /// discovery. A forged .git file must not redirect Git to another checkout.
    pub async fn inspect(
        root: &Path,
        data: &Path,
        expected_common: Option<&Path>,
        retained: bool,
    ) -> Result<Self> {
        check_dir(root)?;
        if !retained && (root.starts_with(data) || data.starts_with(root)) {
            return Err(Error::Repository);
        }
        let marker = root.join(".git");
        let (admin, common) = if metadata(&marker)?.is_some_and(|meta| meta.is_dir()) {
            if retained {
                return Err(Error::Repository);
            }
            absent(&marker.join("commondir"))?;
            (marker.clone(), marker)
        } else {
            let link = line(&marker)?;
            let link = link.strip_prefix("gitdir: ").ok_or(Error::Repository)?;
            if retained {
                let expected = expected_common
                    .ok_or(Error::Repository)?
                    .join("worktrees")
                    .join(root.file_name().ok_or(Error::Repository)?);
                if Path::new(link) != expected {
                    return Err(Error::Repository);
                }
            }
            let admin = pointer(root, link)?;
            let parent = admin.parent().ok_or(Error::Repository)?;
            let common = parent.parent().ok_or(Error::Repository)?.to_owned();
            if parent.file_name().is_none_or(|name| name != "worktrees")
                || expected_common.is_some_and(|expected| expected != common)
            {
                return Err(Error::Repository);
            }
            let common_link = line(&admin.join("commondir"))?;
            let backlink = line(&admin.join("gitdir"))?;
            if (retained && (common_link != "../.." || Path::new(&backlink) != marker))
                || pointer(&admin, &common_link)? != common
                || pointer(&admin, &backlink)? != marker
            {
                return Err(Error::Repository);
            }
            (admin, common)
        };
        if expected_common.is_some_and(|expected| expected != common)
            || common.starts_with(data)
            || data.starts_with(&common)
            || (common.file_name().is_some_and(|name| name == ".git")
                && common
                    .parent()
                    .is_some_and(|primary| data.starts_with(primary)))
        {
            return Err(Error::Repository);
        }
        check_dir(&admin)?;
        check_dir(&common)?;
        // Git writes linked administration, branch refs and reflogs. Validate
        // the path components before letting it traverse or create them.
        for part in [
            "worktrees",
            "refs",
            "refs/heads",
            "refs/heads/akaito",
            "logs",
            "logs/refs",
            "logs/refs/heads",
            "logs/refs/heads/akaito",
            "objects",
            "objects/info",
            "info",
        ] {
            if metadata(&common.join(part))?.is_some_and(|meta| !meta.is_dir()) {
                return Err(Error::Repository);
            }
        }
        for part in [
            "objects/info/alternates",
            "objects/info/http-alternates",
            "info/grafts",
        ] {
            absent(&common.join(part))?;
        }
        require_file(&common.join("config"))?;
        config(&common.join("config")).await?;
        config(&common.join("config.worktree")).await?;
        if admin != common {
            config(&admin.join("config.worktree")).await?;
        }
        if retained {
            for prefix in ["refs/heads/akaito", "logs/refs/heads/akaito"] {
                let path = common
                    .join(prefix)
                    .join(root.file_name().ok_or(Error::Repository)?);
                if metadata(&path)?.is_some_and(|m| !m.is_file()) {
                    return Err(Error::Repository);
                }
            }
            require_file(&admin.join("index"))?;
            require_file(&admin.join("locked"))?;
        }
        let head = line(&admin.join("HEAD"))?;
        let layout = git(
            root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--absolute-git-dir",
                "--git-common-dir",
                "--is-inside-work-tree",
                "--is-bare-repository",
            ],
        )
        .await?;
        if layout
            != format!(
                "{}\n{}\n{}\ntrue\nfalse\n",
                path_str(root)?,
                path_str(&admin)?,
                path_str(&common)?
            )
        {
            return Err(Error::Repository);
        }
        let head = if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
            let reference = format!("refs/heads/{branch}");
            if git(root, &["symbolic-ref", "HEAD"]).await? != format!("{reference}\n") {
                return Err(Error::Repository);
            }
            reference
        } else if is_oid(&head) {
            head
        } else {
            return Err(Error::Repository);
        };
        Ok(Self { common, head })
    }
}
