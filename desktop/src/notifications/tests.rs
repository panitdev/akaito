use super::*;
use zbus::object_server::SignalEmitter;

fn request() -> Approval {
    #[derive(serde::Deserialize)]
    struct Sample {
        approvals: Vec<Approval>,
    }
    let mut sample: Sample =
        serde_json::from_str(include_str!("../product/adapt/sample.json")).unwrap();
    let mut a = sample.approvals.pop().unwrap();
    a.expires_at = now() + 60_000;
    a
}

#[core::prelude::v1::test]
fn only_new_unfocused_requests_once() {
    let mut view = WorkspaceView::default();
    let mut data = Data::default();
    let at = now();
    data.index.approvals.push(request());
    assert!(view.new_requests(&data, false, at).is_empty());
    view.ready = true;
    assert!(view.new_requests(&data, false, at).is_empty());
    let mut a = request();
    a.id = Uuid::new_v4();
    data.index.approvals.push(a.clone());
    assert!(view.new_requests(&data, true, at).is_empty());
    assert!(view.new_requests(&data, false, at).is_empty());
    a.id = Uuid::new_v4();
    data.index.approvals.push(a.clone());
    assert!(view.new_requests(&data, false, at) == [a.clone()]);
    assert!(view.new_requests(&Data::default(), false, at).is_empty());
    assert!(view.new_requests(&data, false, at).is_empty());
    assert!(view.new_requests(&data, false, a.expires_at).is_empty());
    assert!(view.seen_requests.is_empty());
}

#[core::prelude::v1::test]
fn an_answer_needs_the_original_live_request_and_the_same_retry_choice() {
    let mut view = WorkspaceView::default();
    let mut a = request();
    view.data.index.approvals.push(a.clone());
    assert!(view.can_answer(&a, "allow_once"));
    assert!(view.can_answer(&a, "deny"));
    view.decisions.insert(a.id, false);
    assert!(!view.can_answer(&a, "allow_once"));
    assert!(view.can_answer(&a, "deny"));
    view.receipts.insert(a.id, a.clone());
    assert!(!view.can_answer(&a, "deny"));
    view.receipts.clear();
    view.data.index.approvals[0].summary.push('!');
    assert!(!view.can_answer(&a, "deny"));
    a.withdrawn_at = Some(now());
    assert!(!pending(&a, now()));
    a.withdrawn_at = None;
    a.decision = Some("allow_once".into());
    assert!(!pending(&a, now()));
    a.decision = None;
    a.expires_at = now();
    assert!(!pending(&a, now()));
}

#[core::prelude::v1::test]
fn a_request_that_may_be_cut_is_not_allowed_from_its_notification() {
    assert!(fits("cargo test\nTo check the change.\nRuns on desktop."));
    assert!(!fits("a\nb\nc\nd"));
    assert!(fits(&"가".repeat(160)));
    assert!(!fits(&"가".repeat(161)));
}

#[core::prelude::v1::test]
fn counts_line_and_paragraph_boundaries() {
    assert!(fits("one\r\ntwo\r\nthree"));
    for sep in [
        '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
        '\n',
    ] {
        assert!(!fits(&format!("a{sep}b{sep}c{sep}")), "{sep:?}");
    }
}

struct Fake(&'static str);

#[zbus::interface(name = "org.freedesktop.Notifications", crate = "oo7::zbus")]
impl Fake {
    fn get_capabilities(&self) -> Vec<&str> {
        if self.0.is_empty() {
            vec![]
        } else if self.0 == "no-body" {
            vec!["actions", "body-markup"]
        } else {
            vec!["actions", "body", "body-markup"]
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        name: &str,
        replaces: u32,
        icon: &str,
        title: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, zbus::OwnedVariant>,
        timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> u32 {
        assert_eq!((name, replaces, icon, timeout), ("Akaito", 0, "", -1));
        assert_eq!(hints.len(), 1);
        assert!(bool::try_from(&hints["suppress-sound"]).unwrap());
        if self.0.is_empty() {
            assert_eq!(title, "Approval requested");
            assert_eq!(body, "a < b && c");
            assert!(actions.is_empty());
        } else {
            assert_eq!(title, "승인 요청");
            if matches!(self.0, "long" | "no-body") {
                assert_eq!(actions, ["default", "방 열기", "deny", "거절"]);
                emitter
                    .emit(SERVICE, "ActionInvoked", &(6u32, "allow_once"))
                    .await
                    .unwrap();
                return 6;
            }
            assert_eq!(body, "a &lt; b &amp;&amp; c");
            assert_eq!(
                actions,
                [
                    "default",
                    "방 열기",
                    "allow_once",
                    "이번만 허용",
                    "deny",
                    "거절"
                ]
            );
            emitter
                .emit(SERVICE, "ActionInvoked", &(5u32, "allow_once"))
                .await
                .unwrap();
            if self.0 == "close" {
                emitter
                    .emit(SERVICE, "NotificationClosed", &(6u32, 2u32))
                    .await
                    .unwrap();
            } else {
                emitter
                    .emit(SERVICE, "ActionInvoked", &(6u32, self.0))
                    .await
                    .unwrap();
            }
        }
        6
    }
}

// Never address the desktop service. Use only our own fake's unique bus
// name, on a new bus with no inherited session or display.
#[core::prelude::v1::test]
fn private_bus() {
    if env::var_os("AKAITO_FAKE_NOTIFIER").is_none() {
        let status = std::process::Command::new("dbus-run-session")
            .arg("--")
            .arg(env::current_exe().unwrap())
            .args(["--exact", "notifications::tests::private_bus"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("AKAITO_FAKE_NOTIFIER", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    async_io::block_on(async {
        let client = zbus::Connection::session().await.unwrap();
        let mut a = request();
        a.summary = "a < b && c".into();
        for key in [
            "",
            "allow_once",
            "deny",
            "default",
            "close",
            "other",
            "long",
            "no-body",
        ] {
            if key == "no-body" {
                a.summary = "short".into();
            }
            if key == "long" {
                a.summary = "a".repeat(161);
            }
            let server = zbus::connection::Builder::session()
                .serve_at(PATH, Fake(key))
                .build()
                .await
                .unwrap();
            let proxy = Proxy::new(
                &client,
                server.unique_name().unwrap().clone(),
                PATH,
                SERVICE,
            )
            .await
            .unwrap();
            let result = futures_lite::future::race(post(&proxy, &a, !key.is_empty()), async {
                async_io::Timer::after(Duration::from_secs(3)).await;
                panic!("No fake response")
            })
            .await
            .unwrap();
            assert_eq!(
                result,
                matches!(key, "allow_once" | "deny" | "default").then_some(key)
            );
        }
    });
}
