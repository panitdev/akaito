//! One ordered worker owns the keyring, the non-secret workspace pointer and
//! the last server address, which outlives a sign-out.
//! A queued deletion always follows any in-flight save, including during shutdown.
use super::{Connection, Result, Session, expired, origin, valid_cookie};
use serde::{Deserialize, Serialize};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    origin: String,
    value: String,
    expires: SystemTime,
}

impl Session {
    pub fn saved(&self) -> Option<Saved> {
        Some(Saved {
            origin: self.server().into(),
            value: self
                .connection
                .cookie
                .as_ref()?
                .to_str()
                .ok()?
                .strip_prefix("pyratite_session=")?
                .into(),
            expires: self.connection.expires?,
        })
    }
}

impl Saved {
    fn connection(&self) -> Result<Connection> {
        let mut connection = Connection::new(&self.origin)?;
        connection.authenticate(&self.value, Some(self.expires))?;
        Ok(connection)
    }
    pub fn expired(&self) -> bool {
        expired(Some(self.expires))
    }
    pub fn resume(&self) -> Result<Session> {
        self.connection()?.confirm()
    }
    pub fn logout(self) -> Result<()> {
        self.connection()?
            .send("/auth/v1/logout", Some(&serde_json::json!({})), None, None)
            .map(drop)
    }
}

#[derive(Serialize, Deserialize)]
struct Pointer {
    slot: Uuid,
    workspace: Option<Uuid>,
}

pub enum Command {
    Server(String),
    Save(Option<Saved>),
    Workspace(Uuid),
    Clear,
    Stop,
}
pub enum Event {
    /// The last server signed in to. Always sent before `Loaded`.
    Server(String),
    Loaded(Option<(Saved, Option<Uuid>)>),
    Unavailable,
}

enum Operation<'a> {
    Read(Uuid),
    Write(Uuid, &'a [u8]),
    Delete,
}

async fn keyring(op: Operation<'_>) -> Option<Vec<u8>> {
    use oo7::dbus::Service;
    let service = Service::encrypted().await.ok()?;
    let collection = service
        .with_alias(Service::DEFAULT_COLLECTION)
        .await
        .ok()??;
    if collection.is_locked().await.ok()? {
        return None;
    }
    let app = ("application", "akaito-desktop");
    match op {
        Operation::Read(id) => {
            let items = collection
                .search_items(&[app, ("slot", &id.to_string())])
                .await
                .ok()?;
            let [item] = items.as_slice() else {
                return None;
            };
            if item.is_locked().await.ok()? {
                return None;
            }
            Some(item.secret().await.ok()?.as_bytes().to_vec())
        }
        Operation::Write(id, bytes) => {
            collection
                .create_item(
                    "Akaito",
                    &[app, ("slot", &id.to_string())],
                    oo7::Secret::blob(bytes),
                    true,
                    None,
                )
                .await
                .ok()?;
            Some(vec![])
        }
        Operation::Delete => {
            for item in collection.search_items(&[app]).await.ok()? {
                if item.is_locked().await.ok()? {
                    return None;
                }
                item.delete(None).await.ok()?;
            }
            Some(vec![])
        }
    }
}

fn bounded<T>(future: impl Future<Output = Option<T>>, timeout: Duration) -> Option<T> {
    async_io::block_on(futures_lite::future::or(future, async {
        async_io::Timer::after(timeout).await;
        None
    }))
}

fn pointer_path() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))
        .filter(|p| p.is_absolute())
        .map(|p| p.join("akaito/desktop.json"))
}

fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let tmp = path.with_extension(Uuid::new_v4().to_string());
    let file = fs::File::create_new(&tmp)?;
    let result = serde_json::to_writer(file, value)
        .map_err(io::Error::from)
        .and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

struct Store<F> {
    path: Option<PathBuf>,
    pointer: Option<Pointer>,
    secrets: F,
}

impl<F: FnMut(Operation<'_>) -> Option<Vec<u8>>> Store<F> {
    fn load(&mut self) -> io::Result<Option<(Saved, Option<Uuid>)>> {
        let path = self.path.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let file = match fs::File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        // null means deletion was interrupted or the service was locked.
        let Some(pointer) = serde_json::from_reader::<_, Option<Pointer>>(file)? else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let bytes = (self.secrets)(Operation::Read(pointer.slot)).ok_or(io::ErrorKind::NotFound)?;
        let saved: Saved =
            serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
        if saved.expired() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if origin(&saved.origin).as_ref() != Ok(&saved.origin) || !valid_cookie(&saved.value) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let workspace = pointer.workspace;
        self.pointer = Some(pointer);
        Ok(Some((saved, workspace)))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.pointer = None;
        // Invalidate the lookup before contacting a potentially locked service.
        if let Some(path) = &self.path
            && write(path, &None::<Pointer>).is_err()
        {
            let _ = fs::remove_file(path);
        }
        (self.secrets)(Operation::Delete).ok_or(io::ErrorKind::NotConnected)?;
        if let Some(path) = &self.path {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => (),
            }
        }
        Ok(())
    }

    fn save(&mut self, saved: Option<Saved>) -> io::Result<()> {
        let saved = saved
            .filter(|s| !s.expired())
            .ok_or(io::ErrorKind::InvalidData)?;
        let path = self.path.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let slot = Uuid::new_v4();
        let bytes = serde_json::to_vec(&saved)?;
        (self.secrets)(Operation::Write(slot, &bytes)).ok_or(io::ErrorKind::NotConnected)?;
        self.pointer = Some(Pointer {
            slot,
            workspace: None,
        });
        write(path, &self.pointer)
    }

    fn workspace(&mut self, id: Uuid) -> io::Result<()> {
        if let Some(pointer) = &mut self.pointer {
            pointer.workspace = Some(id);
            write(
                self.path.as_ref().ok_or(io::ErrorKind::NotFound)?,
                &self.pointer,
            )?;
        }
        Ok(())
    }

    fn server_path(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.with_extension("server"))
    }

    fn server(&self) -> Option<String> {
        let file = fs::File::open(self.server_path()?).ok()?;
        origin(&serde_json::from_reader::<_, String>(file).ok()?).ok()
    }

    fn run(mut self, commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) {
        if let Some(server) = self.server() {
            let _ = events.send(Event::Server(server));
        }
        let loaded = self.load();
        let discard = loaded.is_err();
        let _ = events.send(Event::Loaded(loaded.unwrap_or_default()));
        // After a failed keyring operation keep this launch memory-only.
        // Still retry deletions, but never replace a secret we couldn't clear.
        let mut unavailable = false;
        for command in discard
            .then_some(Command::Clear)
            .into_iter()
            .chain(commands)
        {
            let result = match command {
                Command::Stop => break,
                Command::Clear => self.clear(),
                // A convenience, kept even without a keyring. Losing it is harmless.
                Command::Server(server) => {
                    if let Some(path) = self.server_path() {
                        let _ = write(&path, &server);
                    }
                    continue;
                }
                _ if unavailable => continue,
                Command::Save(saved) => self.save(saved).inspect_err(|_| {
                    let _ = self.clear();
                }),
                Command::Workspace(id) => self.workspace(id).inspect_err(|_| {
                    let _ = self.clear();
                }),
            };
            if result.is_err() && !unavailable {
                unavailable = true;
                let _ = events.send(Event::Unavailable);
            }
        }
    }
}

pub fn start() -> (
    mpsc::Sender<Command>,
    mpsc::Receiver<Event>,
    thread::JoinHandle<()>,
) {
    let (tx, commands) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        Store {
            path: pointer_path(),
            pointer: None,
            secrets: |op: Operation<'_>| bounded(keyring(op), Duration::from_secs(3)),
        }
        .run(commands, events)
    });
    (tx, rx, handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    const TOKEN: &str = "only-in-the-fake-keyring-016972";
    fn saved() -> Saved {
        Saved {
            origin: "https://example.org:8443".into(),
            value: TOKEN.into(),
            expires: SystemTime::now() + Duration::from_secs(600),
        }
    }

    #[derive(Default)]
    struct Fake {
        item: Option<(Uuid, Vec<u8>)>,
        locked: bool,
        fail_write: bool,
    }

    impl Fake {
        fn run(&mut self, path: &Path, commands: Vec<Command>) -> Vec<Event> {
            let (tx, rx) = mpsc::channel();
            let (events, results) = mpsc::channel();
            for command in commands {
                tx.send(command).unwrap();
            }
            drop(tx);
            Store {
                path: Some(path.to_owned()),
                pointer: None,
                secrets: |op: Operation<'_>| {
                    if self.locked {
                        return None;
                    }
                    match op {
                        Operation::Read(id) => self
                            .item
                            .as_ref()
                            .filter(|(slot, _)| *slot == id)
                            .map(|(_, bytes)| bytes.clone()),
                        Operation::Write(id, bytes) => {
                            self.item = Some((id, bytes.to_vec()));
                            (!self.fail_write).then(Vec::new)
                        }
                        Operation::Delete => {
                            self.item = None;
                            Some(vec![])
                        }
                    }
                },
            }
            .run(rx, events);
            results.into_iter().collect()
        }
    }

    fn path() -> PathBuf {
        env::temp_dir().join(Uuid::new_v4().to_string())
    }

    struct CheckLogs;
    impl log::Log for CheckLogs {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            assert!(
                !record.args().to_string().contains(TOKEN),
                "session leaked in log"
            );
        }
        fn flush(&self) {}
    }

    #[test]
    fn restart_keeps_only_a_pointer_on_disk() {
        log::set_logger(&CheckLogs).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
        let mut fake = Fake::default();
        let file = path();
        let id = Uuid::new_v4();
        fake.run(
            &file,
            vec![
                Command::Save(Some(saved())),
                Command::Workspace(Uuid::new_v4()),
                Command::Workspace(id),
            ],
        );
        let secret: serde_json::Value =
            serde_json::from_slice(&fake.item.as_ref().unwrap().1).unwrap();
        assert_eq!(secret.as_object().unwrap().len(), 3);
        assert!(
            secret["value"] == TOKEN
                && secret["origin"] == saved().origin
                && secret["expires"].is_object()
        );
        let data = fs::read_to_string(&file).unwrap();
        assert!(!data.contains(TOKEN) && !data.contains("example.org"));
        let events = fake.run(&file, vec![]);
        let [Event::Loaded(Some((restored, Some(workspace))))] = &events[..] else {
            panic!("session missing")
        };
        assert_eq!(*workspace, id);
        let connection = restored.connection().unwrap();
        assert_eq!(connection.origin, "https://example.org:8443");
        for path in [
            "@elsewhere.invalid/api/session",
            "https://elsewhere.invalid/",
            "//elsewhere.invalid/",
        ] {
            assert_eq!(
                connection.send(path, None, None, None).err(),
                Some(Error::Origin)
            );
        }
        let cookie = connection.cookie.unwrap();
        assert!(cookie.is_sensitive() && cookie.to_str().unwrap().ends_with(TOKEN));
        assert!(!format!("{cookie:?}").contains(TOKEN));
        fake.run(&file, vec![Command::Clear]);
        assert!(!file.exists() && fake.item.is_none());
    }

    #[test]
    fn server_address_survives_sign_out_and_a_missing_keyring() {
        let file = path();
        let server = file.with_extension("server");
        let address = "https://example.org:8443";
        let mut fake = Fake {
            locked: true,
            ..Fake::default()
        };
        fake.run(
            &file,
            vec![
                Command::Save(Some(saved())),
                Command::Server(address.into()),
                Command::Clear,
            ],
        );
        assert_eq!(
            fs::read_to_string(&server).unwrap(),
            format!("\"{address}\"")
        );
        fake.locked = false;
        assert!(matches!(
            &fake.run(&file, vec![])[..],
            [Event::Server(s), Event::Loaded(None)] if s == address
        ));
        assert!(!file.exists() && fake.item.is_none());
        for bad in ["\"http://example.org\"", "\"https://name@host\"", "{"] {
            fs::write(&server, bad).unwrap();
            assert!(matches!(fake.run(&file, vec![])[..], [Event::Loaded(None)]));
        }
        fs::remove_file(server).unwrap();
    }

    #[test]
    fn expiry_corruption_and_unsafe_origins_are_forgotten_before_use() {
        let file = path();
        let mut fake = Fake::default();
        let mut expired = saved();
        expired.expires = SystemTime::UNIX_EPOCH;
        assert_eq!(expired.resume().err(), Some(Error::Ended));
        for bytes in [
            serde_json::to_vec(&expired).unwrap(),
            serde_json::to_vec(&Saved {
                origin: "http://example.org".into(),
                ..saved()
            })
            .unwrap(),
            serde_json::to_vec(&Saved {
                value: format!("{TOKEN}; injected=x"),
                ..saved()
            })
            .unwrap(),
            TOKEN.as_bytes().to_vec(),
        ] {
            fake.run(&file, vec![Command::Save(Some(saved()))]);
            fake.item.as_mut().unwrap().1 = bytes;
            assert!(matches!(fake.run(&file, vec![])[..], [Event::Loaded(None)]));
            assert!(!file.exists() && fake.item.is_none());
        }
    }

    #[test]
    fn failed_writes_warn_once_and_locked_deletion_survives_restart() {
        let file = path();
        let mut fake = Fake {
            fail_write: true,
            ..Fake::default()
        };
        let save = || Command::Save(Some(saved()));
        assert!(matches!(
            fake.run(&file, vec![save(), save()])[..],
            [Event::Loaded(None), Event::Unavailable]
        ));
        assert!(fake.item.is_none() && !file.exists());
        fake.fail_write = false;
        fake.run(&file, vec![save()]);
        fake.locked = true;
        assert!(matches!(
            fake.run(&file, vec![Command::Clear, save()])[..],
            [Event::Loaded(None), Event::Unavailable]
        ));
        assert!(fs::read_to_string(&file).unwrap() == "null");
        fake.locked = false;
        assert!(matches!(fake.run(&file, vec![])[..], [Event::Loaded(None)]));
        assert!(fake.item.is_none() && !file.exists());
        assert!(bounded::<()>(std::future::pending(), Duration::from_millis(5)).is_none());
    }

    #[test]
    fn ordered_replacement_resets_workspace_and_sign_out_wins() {
        let file = path();
        let mut fake = Fake::default();
        for origin in ["https://example.org:8443", "https://example.org:9443"] {
            let replacement = Saved {
                origin: origin.into(),
                value: "new-account".into(),
                ..saved()
            };
            fake.run(
                &file,
                vec![
                    Command::Save(Some(saved())),
                    Command::Workspace(Uuid::new_v4()),
                    Command::Clear,
                    Command::Save(Some(replacement)),
                ],
            );
            let events = fake.run(&file, vec![]);
            assert!(
                matches!(&events[..],[Event::Loaded(Some((s,None)))] if s.origin==origin && s.value=="new-account")
            );
            fake.run(
                &file,
                vec![
                    Command::Clear,
                    Command::Save(Some(saved())),
                    Command::Clear,
                    Command::Stop,
                ],
            );
            assert!(fake.item.is_none() && !file.exists());
        }
    }
}
