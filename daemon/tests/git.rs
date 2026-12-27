#![cfg(unix)]

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

use akaito_daemon::{
    Error, Pairing, Store,
    git::{prepare, register},
};
use akaito_protocol::{IssueContext, Role, Runtime, Secret, Start};
use tempfile::TempDir;
use uuid::Uuid;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn init(root: &Path) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(root.join("tracked"), "initial").unwrap();
    git(root, &["add", "tracked"]);
    git(root, &["commit", "-qm", "initial"]);
}

struct Fixture {
    tmp: TempDir,
    store: Store,
    root: PathBuf,
    workspace: String,
}

impl Fixture {
    async fn new() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("test-results");
        fs::create_dir_all(&dir).unwrap();
        let tmp = tempfile::tempdir_in(dir).unwrap();
        let root = tmp.path().join("프로젝트 source");
        init(&root);
        let store = Store::open(&tmp.path().join("private data")).await.unwrap();
        let workspace_id = Uuid::new_v4();
        store
            .save_pairing(&Pairing {
                workspace_id,
                daemon_id: Uuid::new_v4(),
                origin: "https://akaito.example".to_owned(),
                token: Secret([7; 32]),
            })
            .await
            .unwrap();
        Self {
            tmp,
            store,
            root,
            workspace: workspace_id.to_string(),
        }
    }

    async fn start(&self, role: Role) -> Start {
        let repo = register(&self.store, &self.root).await.unwrap();
        let job = Start {
            command_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            repository_id: repo.repository_id,
            department_id: Uuid::new_v4(),
            department_name: "../untrusted".to_owned(),
            actor_id: Uuid::new_v4(),
            actor_name: "--branch=untrusted".to_owned(),
            role,
            runtime: Runtime::Fake,
            issue: (role == Role::Worker).then(|| IssueContext {
                id: Uuid::new_v4(),
                worktree_id: Uuid::new_v4(),
                number: 1,
                title: "/outside".to_owned(),
                body: "../outside".to_owned(),
            }),
            origin_message_id: None,
            prompt: "--git-dir=../outside".to_owned(),
            recent: vec![],
            last_result: None,
        };
        self.launch(&job).await;
        job
    }

    async fn launch(&self, job: &Start) {
        let pool = self.store.pool();
        let tree = checkout_id(job);
        let issue = job.issue.as_ref().map(|i| i.id.to_string());
        sqlx::query(
            "INSERT INTO checkout (workspace_id,id,issue_id,repository_id)
            VALUES (?,?,?,?) ON CONFLICT (workspace_id,id) DO NOTHING",
        )
        .bind(&self.workspace)
        .bind(&tree)
        .bind(&issue)
        .bind(job.repository_id.to_string())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO runtime_session
            (workspace_id,id,actor_id,department_id,role,issue_id,repository_id,checkout_id,runtime)
            VALUES (?,?,?,?,?,?,?,?,'fake') ON CONFLICT (workspace_id,id) DO NOTHING",
        )
        .bind(&self.workspace)
        .bind(job.session_id.to_string())
        .bind(job.actor_id.to_string())
        .bind(job.department_id.to_string())
        .bind(if issue.is_some() {
            "worker"
        } else {
            "coordinator"
        })
        .bind(issue)
        .bind(job.repository_id.to_string())
        .bind(&tree)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO run(workspace_id,id,session_id,checkout_id,secret)
            VALUES (?,?,?,?,randomblob(32))",
        )
        .bind(&self.workspace)
        .bind(job.run_id.to_string())
        .bind(job.session_id.to_string())
        .bind(tree)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO command(workspace_id,id,run_id,kind,payload,acked,launch)
            VALUES (?,?,?,'start',?,1,1)",
        )
        .bind(&self.workspace)
        .bind(job.command_id.to_string())
        .bind(job.run_id.to_string())
        .bind(serde_json::to_string(job).unwrap())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE run SET phase='launched' WHERE id=?")
            .bind(job.run_id.to_string())
            .execute(pool)
            .await
            .unwrap();
    }

    async fn restart(&self, job: &mut Start, fresh: bool) {
        sqlx::query("UPDATE run SET phase='terminal' WHERE id=?")
            .bind(job.run_id.to_string())
            .execute(self.store.pool())
            .await
            .unwrap();
        job.run_id = Uuid::new_v4();
        job.command_id = Uuid::new_v4();
        if fresh {
            job.actor_id = Uuid::new_v4();
            job.session_id = Uuid::new_v4();
        }
        self.launch(job).await;
    }

    fn target(&self, job: &Start) -> PathBuf {
        self.store.dir().join("worktrees").join(checkout_id(job))
    }

    fn admin(&self, job: &Start) -> PathBuf {
        self.root.join(".git/worktrees").join(checkout_id(job))
    }
}

fn checkout_id(job: &Start) -> String {
    job.issue
        .as_ref()
        .map_or(job.session_id, |i| i.worktree_id)
        .to_string()
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{text}").unwrap();
}

#[tokio::test]
async fn canonical_registration_is_private_idempotent_and_uses_the_registered_local_branch() {
    let f = Fixture::new().await;
    let alias = f.tmp.path().join("alias");
    symlink(&f.root, &alias).unwrap();
    let (one, two) = tokio::join!(register(&f.store, &alias), register(&f.store, &f.root));
    let one = one.unwrap();
    assert_eq!(one, two.unwrap());
    assert_eq!(one.name, "프로젝트 source");
    assert_eq!(one.default_branch.as_deref(), Some("main"));
    assert!(!format!("{one:?}").contains(f.tmp.path().to_str().unwrap()));
    let stored: (String, String, String) =
        sqlx::query_as("SELECT root,common_dir,base_ref FROM repository")
            .fetch_one(f.store.pool())
            .await
            .unwrap();
    assert_eq!(Path::new(&stored.0), f.root);
    assert_eq!(Path::new(&stored.1), f.root.join(".git"));
    assert_eq!(stored.2, "refs/heads/main");

    fs::write(f.root.join("tracked"), "next base").unwrap();
    git(&f.root, &["commit", "-qam", "next"]);
    let base = git(&f.root, &["rev-parse", "HEAD"]);
    git(&f.root, &["switch", "-qc", "other"]);
    fs::write(f.root.join("tracked"), "other branch").unwrap();
    git(&f.root, &["commit", "-qam", "other"]);
    assert_eq!(register(&f.store, &f.root).await.unwrap(), one);
    let job = f.start(Role::Worker).await;
    let (target, checkout) = prepare(&f.store, &job).await.unwrap();
    assert_eq!(target, f.target(&job));
    let checkout = checkout.unwrap();
    assert_eq!(checkout.base_revision, base);
    assert_eq!(checkout.branch, format!("akaito/{}", checkout_id(&job)));
    assert_eq!(
        fs::read_to_string(target.join("tracked")).unwrap(),
        "next base"
    );
    assert_eq!(git(&target, &["branch", "--show-current"]), checkout.branch);
    assert!(f.admin(&job).join("locked").is_file());
    assert_eq!(
        target.parent().unwrap().metadata().unwrap().mode() & 0o777,
        0o700
    );
    assert_eq!(
        target.with_extension("receipt").metadata().unwrap().mode() & 0o777,
        0o600
    );
}

#[tokio::test]
async fn replacement_at_the_same_path_cannot_inherit_a_registration() {
    for replace_git_only in [false, true] {
        let f = Fixture::new().await;
        let job = f.start(Role::Worker).await;
        let replacement = f.tmp.path().join("second");
        init(&replacement);
        let (from, to) = if replace_git_only {
            (f.root.join(".git"), replacement.join(".git"))
        } else {
            (f.root.clone(), replacement)
        };
        fs::rename(&from, f.tmp.path().join("kept")).unwrap();
        fs::rename(to, &from).unwrap();
        assert!(register(&f.store, &f.root).await.is_err());
        assert!(prepare(&f.store, &job).await.is_err());
        assert!(!f.target(&job).exists());
        assert!(!f.admin(&job).exists());
    }
}

#[tokio::test]
async fn retained_issues_keep_unmerged_and_dirty_work_even_for_a_fresh_worker() {
    let f = Fixture::new().await;
    let original = git(&f.root, &["rev-parse", "HEAD"]);
    fs::write(f.root.join("tracked"), "staged").unwrap();
    git(&f.root, &["add", "tracked"]);
    fs::write(f.root.join("tracked"), "dirty").unwrap();
    fs::write(f.root.join("untracked"), "user data").unwrap();
    let index = fs::read(f.root.join(".git/index")).unwrap();
    let head = fs::read(f.root.join(".git/HEAD")).unwrap();
    let mut job = f.start(Role::Worker).await;
    let mut home = f.start(Role::Coordinator).await;
    let (worker, coordinator) = tokio::join!(prepare(&f.store, &job), prepare(&f.store, &home));
    let (tree, checkout) = worker.unwrap();
    let (detached, info) = coordinator.unwrap();
    assert!(info.is_none());
    assert_eq!(detached, f.target(&home));
    assert_ne!(tree, detached);
    assert_eq!(git(&detached, &["branch", "--show-current"]), "");
    assert_eq!(git(&detached, &["rev-parse", "HEAD"]), original);
    for dir in [&tree, &detached] {
        assert!(!dir.join("untracked").exists());
        assert_eq!(fs::read_to_string(dir.join("tracked")).unwrap(), "initial");
    }

    fs::write(detached.join("notes"), "remember").unwrap();
    f.restart(&mut home, false).await;
    assert_eq!(
        prepare(&f.store, &home).await.unwrap(),
        (detached.clone(), None)
    );
    assert_eq!(
        fs::read_to_string(detached.join("notes")).unwrap(),
        "remember"
    );

    fs::write(tree.join("tracked"), "unmerged").unwrap();
    git(&tree, &["commit", "-qam", "worker edit"]);
    let unmerged = git(&tree, &["rev-parse", "HEAD"]);
    assert_ne!(unmerged, original);
    fs::write(tree.join("tracked"), "worker staged").unwrap();
    git(&tree, &["add", "tracked"]);
    fs::write(tree.join("tracked"), "worker dirty").unwrap();
    fs::write(tree.join("new"), "untracked").unwrap();
    let worker_index = fs::read(f.admin(&job).join("index")).unwrap();

    for fresh in [false, true] {
        f.restart(&mut job, fresh).await;
        assert_eq!(
            prepare(&f.store, &job).await.unwrap(),
            (tree.clone(), checkout.clone())
        );
        assert_eq!(git(&tree, &["rev-parse", "HEAD"]), unmerged);
        assert_eq!(fs::read(f.admin(&job).join("index")).unwrap(), worker_index);
        assert_eq!(
            fs::read_to_string(tree.join("tracked")).unwrap(),
            "worker dirty"
        );
        assert_eq!(fs::read_to_string(tree.join("new")).unwrap(), "untracked");
    }
    assert_eq!(git(&f.root, &["rev-parse", "HEAD"]), original);
    assert_eq!(fs::read(f.root.join(".git/HEAD")).unwrap(), head);
    assert_eq!(fs::read(f.root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(f.root.join("tracked")).unwrap(), "dirty");
    assert_eq!(
        fs::read_to_string(f.root.join("untracked")).unwrap(),
        "user data"
    );
}

#[tokio::test]
async fn detached_registration_pins_a_full_commit_and_linked_registration_is_supported() {
    let mut f = Fixture::new().await;
    let main = f.root;
    f.root = f.tmp.path().join("linked checkout");
    git(
        &main,
        &[
            "worktree",
            "add",
            "--detach",
            f.root.to_str().unwrap(),
            "HEAD",
        ],
    );
    let oid = git(&f.root, &["rev-parse", "HEAD"]);
    let reg = register(&f.store, &f.root).await.unwrap();
    assert_eq!(reg.default_branch, None);
    assert_eq!(register(&f.store, &main).await, Err(Error::Repository));
    let stored: String = sqlx::query_scalar("SELECT base_ref FROM repository")
        .fetch_one(f.store.pool())
        .await
        .unwrap();
    assert_eq!(stored, oid);
    fs::write(f.root.join("tracked"), "later detached edit").unwrap();
    git(&f.root, &["commit", "-qam", "later"]);
    let job = f.start(Role::Worker).await;
    let (tree, checkout) = prepare(&f.store, &job).await.unwrap();
    assert_eq!(checkout.unwrap().base_revision, oid);
    assert_eq!(fs::read_to_string(tree.join("tracked")).unwrap(), "initial");
}

#[tokio::test]
async fn unknown_or_mismatched_job_data_never_accesses_a_checkout() {
    let f = Fixture::new().await;
    let job = f.start(Role::Worker).await;
    let other = f.tmp.path().join("other");
    init(&other);
    let other = register(&f.store, &other).await.unwrap();
    for case in 0..13 {
        let mut bad = job.clone();
        match case {
            0 => bad.repository_id = Uuid::new_v4(),
            1 => bad.repository_id = other.repository_id,
            2 => bad.session_id = Uuid::new_v4(),
            3 => bad.actor_id = Uuid::new_v4(),
            4 => bad.department_id = Uuid::new_v4(),
            5 => bad.command_id = Uuid::new_v4(),
            6 => bad.run_id = Uuid::new_v4(),
            7 => bad.issue.as_mut().unwrap().id = Uuid::new_v4(),
            8 => bad.issue.as_mut().unwrap().worktree_id = Uuid::new_v4(),
            9 => bad.role = Role::Coordinator,
            10 => bad.runtime = Runtime::Codex,
            11 => bad.issue = None,
            _ => bad.actor_name.push('\n'),
        }
        assert_eq!(
            prepare(&f.store, &bad).await,
            Err(Error::InvalidData),
            "{case}"
        );
    }
    sqlx::query("UPDATE run SET stopping=1")
        .execute(f.store.pool())
        .await
        .unwrap();
    assert_eq!(prepare(&f.store, &job).await, Err(Error::InvalidData));
    assert!(!f.store.dir().join("worktrees").exists());
    assert!(!f.root.join(".git/worktrees").exists());
}

#[tokio::test]
async fn refuses_unpaired_uncommitted_non_root_and_overlapping_paths() {
    let f = Fixture::new().await;
    let unpaired = Store::open(&f.tmp.path().join("unpaired")).await.unwrap();
    assert_eq!(register(&unpaired, &f.root).await, Err(Error::InvalidData));
    let subdir = f.root.join("sub");
    fs::create_dir(&subdir).unwrap();
    let empty = f.tmp.path().join("empty");
    fs::create_dir(&empty).unwrap();
    git(&empty, &["init", "--quiet", "--initial-branch=main"]);
    let inside = f.store.dir().join("inside");
    init(&inside);
    let controls = f.tmp.path().join("line\nbreak");
    symlink(&f.root, &controls).unwrap();
    for path in [subdir, empty, inside, controls, f.tmp.path().to_owned()] {
        assert_eq!(register(&f.store, &path).await, Err(Error::Repository));
    }
    let mut f = f;
    let outer = f.tmp.path().join("outer");
    init(&outer);
    fs::rename(outer.join(".git"), f.tmp.path().join(".git")).unwrap();
    f.root = f.tmp.path().to_owned();
    assert_eq!(register(&f.store, &f.root).await, Err(Error::Repository));
}

#[tokio::test]
async fn reuses_only_proven_completed_creations_and_never_recreates_missing_work() {
    let f = Fixture::new().await;
    let mut job = f.start(Role::Worker).await;
    sqlx::query(
        "CREATE TRIGGER crash BEFORE UPDATE OF state ON checkout WHEN NEW.state='ready'
            BEGIN SELECT RAISE(ABORT, 'crash'); END",
    )
    .execute(f.store.pool())
    .await
    .unwrap();
    assert_eq!(prepare(&f.store, &job).await, Err(Error::Storage));
    let (state, base, branch): (String, String, String) =
        sqlx::query_as("SELECT state,base_revision,branch FROM checkout")
            .fetch_one(f.store.pool())
            .await
            .unwrap();
    assert_eq!(state, "creating");
    assert_eq!(base, git(&f.root, &["rev-parse", "HEAD"]));
    assert_eq!(branch, format!("akaito/{}", checkout_id(&job)));
    let path = f.target(&job);
    fs::write(path.join("kept"), "untracked").unwrap();
    sqlx::query("DROP TRIGGER crash")
        .execute(f.store.pool())
        .await
        .unwrap();
    f.restart(&mut job, false).await;
    let reopened = Store::open(f.store.dir()).await.unwrap();
    let lock = File::open(path.with_extension("receipt")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(prepare(&reopened, &job).await, Err(Error::Checkout));
    drop(lock);
    let (retained, _) = prepare(&reopened, &job).await.unwrap();
    assert_eq!(retained, path);
    assert_eq!(fs::read_to_string(path.join("kept")).unwrap(), "untracked");
    let state: String = sqlx::query_scalar("SELECT state FROM checkout")
        .fetch_one(reopened.pool())
        .await
        .unwrap();
    assert_eq!(state, "ready");
    let moved = f.tmp.path().join("moved");
    fs::rename(&path, &moved).unwrap();
    assert_eq!(prepare(&reopened, &job).await, Err(Error::Checkout));
    assert!(!path.exists());
    symlink(&moved, &path).unwrap();
    assert_eq!(prepare(&reopened, &job).await, Err(Error::Checkout));
    assert_eq!(fs::read_to_string(moved.join("kept")).unwrap(), "untracked");
}

#[tokio::test]
async fn a_conflicting_branch_or_preexisting_directory_never_gets_adopted() {
    use std::os::unix::fs::DirBuilderExt;
    for conflict in [
        "branch",
        "branch lock",
        "packed branch",
        "packed prefix",
        "directory",
        "unsafe mode",
        "receipt",
        "admin",
        "symlink",
        "parent symlink",
        "partial",
    ] {
        let f = Fixture::new().await;
        let mut job = f.start(Role::Worker).await;
        let path = f.target(&job);
        let id = checkout_id(&job);
        let branch = format!("akaito/{id}");
        let parent = path.parent().unwrap();
        let kept = f.tmp.path().join("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("data"), "private").unwrap();
        if conflict != "parent symlink" {
            fs::DirBuilder::new().mode(0o700).create(parent).unwrap();
        }
        match conflict {
            "branch" => {
                git(&f.root, &["branch", &branch]);
            }
            "branch lock" => {
                let lock = f
                    .root
                    .join(".git/refs/heads")
                    .join(&branch)
                    .with_extension("lock");
                fs::create_dir_all(lock.parent().unwrap()).unwrap();
                fs::write(lock, "held").unwrap();
            }
            "packed branch" | "packed prefix" => {
                let name = if conflict == "packed branch" {
                    &branch
                } else {
                    "akaito"
                };
                git(
                    &f.root,
                    &["-c", "core.logAllRefUpdates=false", "branch", name],
                );
                git(&f.root, &["pack-refs", "--all"]);
                for dir in ["refs/heads", "logs/refs/heads"] {
                    assert!(!f.root.join(".git").join(dir).join(name).is_file());
                }
            }
            "unsafe mode" => {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o750)).unwrap();
            }
            "admin" => fs::create_dir_all(f.admin(&job)).unwrap(),
            "receipt" => fs::write(path.with_extension("receipt"), "existing").unwrap(),
            "directory" => {
                fs::create_dir(&path).unwrap();
            }
            "symlink" => symlink(&kept, &path).unwrap(),
            "parent symlink" => symlink(&kept, parent).unwrap(),
            _ => {
                let oid = git(&f.root, &["rev-parse", "HEAD"]);
                sqlx::query("UPDATE checkout SET branch=?, base_revision=?")
                    .bind(&branch)
                    .bind(&oid)
                    .execute(f.store.pool())
                    .await
                    .unwrap();
                // Reproduce an interrupted add with apparently valid Git
                // links but no durable proof of completion.
                git(
                    &f.root,
                    &[
                        "worktree",
                        "add",
                        "--lock",
                        "-b",
                        &branch,
                        "--",
                        path.to_str().unwrap(),
                        &oid,
                    ],
                );
                let receipt = path.with_extension("receipt");
                use std::os::unix::fs::OpenOptionsExt;
                OpenOptions::new()
                    .mode(0o600)
                    .write(true)
                    .create_new(true)
                    .open(receipt)
                    .unwrap();
            }
        }
        for _ in 0..2 {
            assert_eq!(
                prepare(&f.store, &job).await,
                Err(Error::Checkout),
                "{conflict}"
            );
        }
        let (state, pinned, named): (String, bool, bool) = sqlx::query_as(
            "SELECT state,base_revision IS NOT NULL,branch IS NOT NULL FROM checkout",
        )
        .fetch_one(f.store.pool())
        .await
        .unwrap();
        assert_eq!(state, "creating");
        assert_eq!(pinned, conflict == "partial", "{conflict}");
        assert_eq!(named, pinned);
        assert_eq!(fs::read_to_string(kept.join("data")).unwrap(), "private");
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 1);
        if !matches!(conflict, "partial" | "admin") {
            assert!(!f.admin(&job).exists());
        }
        if conflict == "receipt" {
            assert_eq!(
                fs::read_to_string(path.with_extension("receipt")).unwrap(),
                "existing"
            );
        }
        if conflict == "directory" {
            assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
            assert!(!path.with_extension("receipt").exists());
            // The fixture owner moves the conflicting directory aside.
            fs::rename(&path, kept.join("empty")).unwrap();
            f.restart(&mut job, false).await;
            let (created, checkout) = prepare(&f.store, &job).await.unwrap();
            assert_eq!(created, path);
            assert_eq!(checkout.unwrap().branch, branch);
            assert!(kept.join("empty").is_dir());
            assert_eq!(
                fs::read_dir(f.root.join(".git/worktrees")).unwrap().count(),
                1
            );
        }
    }
}

#[tokio::test]
async fn only_a_successfully_pinned_revision_can_create_a_single_checkout() {
    let f = Fixture::new().await;
    let job = f.start(Role::Worker).await;
    sqlx::query(
        "CREATE TRIGGER reject_pin BEFORE UPDATE OF base_revision ON checkout
                 BEGIN SELECT RAISE(ABORT, 'pin'); END",
    )
    .execute(f.store.pool())
    .await
    .unwrap();
    assert_eq!(prepare(&f.store, &job).await, Err(Error::Storage));
    assert!(!f.target(&job).exists());
    assert!(!f.admin(&job).exists());
    sqlx::query("DROP TRIGGER reject_pin")
        .execute(f.store.pool())
        .await
        .unwrap();
    let (a, b) = tokio::join!(prepare(&f.store, &job), prepare(&f.store, &job));
    assert!(a.is_ok() || b.is_ok());
    for result in [a, b] {
        match result {
            Ok((path, _)) => assert_eq!(path, f.target(&job)),
            Err(error) => assert_eq!(error, Error::Checkout),
        }
    }
    assert_eq!(
        fs::read_dir(f.root.join(".git/worktrees")).unwrap().count(),
        1
    );
    assert!(prepare(&f.store, &job).await.is_ok());
}

#[tokio::test]
async fn rejects_swapped_administration_and_unrelated_heads_without_repair() {
    let f = Fixture::new().await;
    let old = git(&f.root, &["rev-parse", "HEAD"]);
    fs::write(f.root.join("tracked"), "new base").unwrap();
    git(&f.root, &["commit", "-qam", "new base"]);
    let job = f.start(Role::Worker).await;
    let (path, checkout) = prepare(&f.store, &job).await.unwrap();
    fs::write(path.join("untracked"), "saved").unwrap();
    let admin = f.admin(&job);
    let alternate = f.tmp.path().join("alternate");
    init(&alternate);
    for (marker, forged) in [
        (
            admin.join("gitdir"),
            format!("{}\n", f.root.join(".git").display()),
        ),
        (
            admin.join("commondir"),
            format!("{}\n", alternate.join(".git").display()),
        ),
        (admin.join("HEAD"), "ref: refs/heads/main\n".to_owned()),
        (
            path.join(".git"),
            format!("gitdir: {}\n", f.root.join(".git").display()),
        ),
    ] {
        let valid = fs::read(&marker).unwrap();
        fs::write(&marker, &forged).unwrap();
        assert_eq!(prepare(&f.store, &job).await, Err(Error::Checkout));
        assert_eq!(fs::read_to_string(&marker).unwrap(), forged);
        fs::write(&marker, valid).unwrap();
    }
    let reference = format!("refs/heads/{}", checkout.unwrap().branch);
    git(&path, &["update-ref", &reference, &old]);
    assert_eq!(prepare(&f.store, &job).await, Err(Error::Checkout));
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), old);
    assert_eq!(fs::read_to_string(path.join("untracked")).unwrap(), "saved");
}

#[tokio::test]
async fn checks_config_names_before_registration_creation_and_reuse() {
    for unsafe_config in [
        "[includeIf \"onbranch:akaito/**\"]\n path = missing",
        "[include]\n path = missing",
        "[FILTER \"test\"]\n smudge = false",
        "[filter \"test\"]\n process = false",
        "[core]\n worktree = ../other",
    ] {
        let f = Fixture::new().await;
        let job = f.start(Role::Worker).await;
        append(&f.root.join(".git/config"), unsafe_config);
        assert_eq!(register(&f.store, &f.root).await, Err(Error::Repository));
        assert_eq!(prepare(&f.store, &job).await, Err(Error::Repository));
        assert!(!f.target(&job).exists());
        assert!(!f.admin(&job).exists());
    }

    let f = Fixture::new().await;
    append(
        &f.root.join(".git/config"),
        "[extensions]\n worktreeConfig = true",
    );
    let first = f.start(Role::Worker).await;
    let second = f.start(Role::Worker).await;
    let (path, _) = prepare(&f.store, &first).await.unwrap();
    append(
        &f.admin(&first).join("config.worktree"),
        "[core]\n worktree = ./other",
    );
    assert_eq!(prepare(&f.store, &first).await, Err(Error::Checkout));
    assert!(path.exists());
    append(
        &f.root.join(".git/config.worktree"),
        "[filter \"test\"]\n clean = false",
    );
    assert_eq!(prepare(&f.store, &second).await, Err(Error::Repository));
    assert!(!f.target(&second).exists());
}

#[tokio::test]
async fn rejects_symlinked_admin_and_configuration_and_bounds_config_output() {
    for part in ["worktrees", "refs/heads/akaito", "config.worktree"] {
        let f = Fixture::new().await;
        let job = f.start(Role::Worker).await;
        let outside = f.tmp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, f.root.join(".git").join(part)).unwrap();
        assert_eq!(prepare(&f.store, &job).await, Err(Error::Repository));
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }
    let f = Fixture::new().await;
    append(
        &f.root.join(".git/config"),
        &format!("[feature]\n{}", " example = true\n".repeat(8192)),
    );
    assert_eq!(register(&f.store, &f.root).await, Err(Error::Repository));
}

#[tokio::test]
async fn ignores_inherited_git_configuration_and_path() {
    if std::env::var_os("AKAITO_TEST_GIT_CHILD").is_none() {
        // Never mutate the environment of other tests in the process.
        let f = Fixture::new().await;
        let trace = f.tmp.path().join("trace");
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ignores_inherited_git_configuration_and_path"])
            .env("AKAITO_TEST_GIT_CHILD", "1")
            .env("PATH", f.tmp.path())
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.worktree")
            .env("GIT_CONFIG_VALUE_0", &f.root)
            .env("GIT_DIR", f.root.join(".git"))
            .env("GIT_INDEX_FILE", f.tmp.path().join("bad-index"))
            .env("GIT_WORK_TREE", &f.root)
            .env("GIT_TRACE", &trace)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "child test failed: {}",
            String::from_utf8_lossy(&child.stdout)
        );
        assert!(!trace.exists());
        assert!(!f.tmp.path().join("bad-index").exists());
        assert!(!f.root.join(".git/worktrees").exists());
        return;
    }
    let f = Fixture::new().await;
    let job = f.start(Role::Worker).await;
    let (path, _) = prepare(&f.store, &job).await.unwrap();
    assert_eq!(path, f.target(&job));
    assert!(f.admin(&job).is_dir());
}

#[tokio::test]
async fn explicit_continue_recovers_a_pin_before_git_started_without_rebasing() {
    use std::os::unix::fs::DirBuilderExt;
    let f = Fixture::new().await;
    let mut job = f.start(Role::Worker).await;
    let target = f.target(&job);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(target.parent().unwrap())
        .unwrap();
    let base = git(&f.root, &["rev-parse", "HEAD"]);
    // Durable state immediately after committing the pin. No Git mutation,
    // no receipt and no live owner survive this simulated daemon death.
    sqlx::query("UPDATE checkout SET branch=?,base_revision=?")
        .bind(format!("akaito/{}", checkout_id(&job)))
        .bind(&base)
        .execute(f.store.pool())
        .await
        .unwrap();
    git(&f.root, &["commit", "--allow-empty", "-qm", "later"]);
    f.restart(&mut job, false).await;
    let reopened = Store::open(f.store.dir()).await.unwrap();
    let (path, checkout) = prepare(&reopened, &job).await.unwrap();
    assert_eq!(path, target);
    assert_eq!(checkout.unwrap().base_revision, base);
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), base);
    assert!(path.with_extension("receipt").is_file());
}

#[tokio::test]
async fn pin_can_resume_with_an_empty_private_receipt_before_the_add_claim() {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let f = Fixture::new().await;
    let mut job = f.start(Role::Worker).await;
    let path = f.target(&job);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    sqlx::query("UPDATE checkout SET branch=?,base_revision=?")
        .bind(format!("akaito/{}", checkout_id(&job)))
        .bind(git(&f.root, &["rev-parse", "HEAD"]))
        .execute(f.store.pool())
        .await
        .unwrap();
    OpenOptions::new()
        .mode(0o600)
        .create_new(true)
        .write(true)
        .open(path.with_extension("receipt"))
        .unwrap();
    f.restart(&mut job, true).await;
    assert_eq!(prepare(&f.store, &job).await.unwrap().0, path);
}

#[tokio::test]
async fn a_claimed_add_with_no_artifacts_is_still_ambiguous() {
    use std::os::unix::fs::DirBuilderExt;
    let f = Fixture::new().await;
    let mut job = f.start(Role::Worker).await;
    let path = f.target(&job);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    sqlx::query("UPDATE checkout SET branch=?,base_revision=?,add_claimed=1")
        .bind(format!("akaito/{}", checkout_id(&job)))
        .bind(git(&f.root, &["rev-parse", "HEAD"]))
        .execute(f.store.pool())
        .await
        .unwrap();
    f.restart(&mut job, false).await;
    assert!(
        sqlx::query("UPDATE OR REPLACE checkout SET add_claimed=NULL")
            .execute(f.store.pool())
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE checkout SET add_claimed=0")
            .execute(f.store.pool())
            .await
            .is_err()
    );
    assert_eq!(prepare(&f.store, &job).await, Err(Error::Checkout));
    assert!(!path.exists() && !path.with_extension("receipt").exists());
}
