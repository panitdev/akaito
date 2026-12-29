//! Freedesktop approval notifications. A signal identifies a request, never
//! the authority to answer it. Verify the current card before using its action.
use super::*;
use futures_lite::StreamExt;
use oo7::zbus::{self, Proxy, Variant};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

fn pending(a: &Approval, at: i64) -> bool {
    a.decision.is_none() && a.awaiting_response() && a.expires_at > at
}

/// Notification services cut long text. Nobody should allow a command they
/// cannot read to its end, so such a request is allowed in the room only.
fn fits(summary: &str) -> bool {
    summary.chars().count() <= 160
        && summary
            .replace("\r\n", "\n")
            .split([
                '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                '\u{2029}',
            ])
            .count()
            <= 3
}

impl WorkspaceView {
    fn new_requests(&mut self, data: &Data, focused: bool, at: i64) -> Vec<Approval> {
        self.seen_requests.retain(|_, expires| *expires > at);
        data.index
            .approvals
            .iter()
            .filter(|a| {
                pending(a, at)
                    && self.seen_requests.insert(a.id, a.expires_at).is_none()
                    && self.ready
                    && !focused
                    && !self.receipts.contains_key(&a.id)
                    && data.approval(a.id) == Some(*a)
            })
            .cloned()
            .collect()
    }

    fn can_answer(&self, a: &Approval, action: &str) -> bool {
        pending(a, now())
            && !self.receipts.contains_key(&a.id)
            && self.data.approval(a.id) == Some(a)
            && self
                .decisions
                .get(&a.id)
                .is_none_or(|allow| *allow == (action == "allow_once"))
    }
}

impl Desktop {
    pub(super) fn request_unavailable(&mut self) {
        self.notice = Some((
            "This request is no longer available for a decision.",
            "이 요청에는 더 이상 응답할 수 없습니다.",
        ));
    }

    pub(super) fn notify_requests(&mut self, data: &Data, w: &Window, cx: &mut Cx) {
        if cfg!(any(test, feature = "specimen")) {
            return;
        }
        let generation = self.auth.generation;
        let ko = self.ko;
        for request in self.view.new_requests(data, w.is_window_active(), now()) {
            cx.spawn(async move |this, cx| {
                let Ok(Some(action)) = show(&request, ko).await else {
                    return;
                };
                let _ = this.update_in(cx, |app, w, cx| {
                    cx.activate(true);
                    w.activate_window();
                    if generation != app.auth.generation || app.view.client.is_none() {
                        app.request_unavailable();
                    } else if action == "default" {
                        app.navigate(Route {
                            department: Some(request.department_id),
                            ..Default::default()
                        });
                    } else if !app.view.can_answer(&request, action) {
                        app.request_unavailable();
                    } else if app.busy || app.poll_error.is_some() {
                        app.notice = Some((
                            "Couldn’t send a decision. Check the request in the room.",
                            "응답을 보내지 못했습니다. 방에서 요청을 확인해 주세요.",
                        ));
                    } else if let Some(owner) = app.view.client.clone() {
                        let check = request.clone();
                        app.task(
                            cx,
                            move || match owner.approval_available(&check, action) {
                                Err(Error::Status(404 | 409)) => Ok(false),
                                result => result,
                            },
                            move |app, waiting, _, cx| {
                                if waiting && app.view.can_answer(&request, action) {
                                    app.reply(&request.id.to_string(), action, cx);
                                } else {
                                    app.request_unavailable();
                                }
                            },
                        );
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

async fn show(a: &Approval, ko: bool) -> zbus::Result<Option<&'static str>> {
    let conn = zbus::connection::Builder::session()
        .method_timeout(Duration::from_secs(5))
        .build()
        .await?;
    let proxy = Proxy::new(&conn, SERVICE, PATH, SERVICE).await?;
    // Some services do not send NotificationClosed on shutdown.
    let life = a.expires_at.saturating_sub(now()).clamp(0, i32::MAX as i64);
    futures_lite::future::race(post(&proxy, a, ko), async {
        async_io::Timer::after(Duration::from_millis(life as u64) + Duration::from_secs(300)).await;
        Ok(None)
    })
    .await
}

async fn post(proxy: &Proxy<'_>, a: &Approval, ko: bool) -> zbus::Result<Option<&'static str>> {
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await?;
    let actions = caps.iter().any(|s| s == "actions");
    let (title, open, allow, deny) = if ko {
        ("승인 요청", "방 열기", "이번만 허용", "거절")
    } else {
        ("Approval requested", "Open room", "Allow once", "Deny")
    };
    let buttons = match (
        actions,
        caps.iter().any(|s| s == "body") && fits(&a.summary),
    ) {
        (true, true) => vec!["default", open, "allow_once", allow, "deny", deny],
        (true, false) => vec!["default", open, "deny", deny],
        (false, _) => vec![],
    };
    let body = if caps.iter().any(|s| s == "body-markup") {
        a.summary
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    } else {
        a.summary.clone()
    };
    let hints = HashMap::from([("suppress-sound", Variant::Bool(true))]);
    let mut signals = proxy.receive_all_signals().await?;
    if !pending(a, now()) {
        return Ok(None);
    }
    let receipt = proxy
        .call_method(
            "Notify",
            &("Akaito", 0u32, "", title, body, &buttons, hints, -1i32),
        )
        .await?;
    if !actions {
        return Ok(None);
    }
    let id: u32 = receipt.body().deserialize()?;
    // A restarted notification service can reuse the same numeric ID.
    let Some(sender) = receipt.header().sender().cloned() else {
        return Ok(None);
    };
    while let Some(signal) = signals.next().await {
        if signal.header().sender() != Some(&sender) {
            continue;
        }
        match signal.header().member().map(|m| m.as_str()) {
            Some("NotificationClosed") if signal.body().deserialize::<(u32, u32)>()?.0 == id => {
                break;
            }
            Some("ActionInvoked") => {
                let (target, key) = signal.body().deserialize::<(u32, String)>()?;
                if target == id {
                    return Ok(buttons.iter().copied().step_by(2).find(|k| *k == key));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
