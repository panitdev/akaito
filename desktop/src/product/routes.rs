use super::*;
use uuid::Uuid;
fn parse(href: &str) -> Option<(Uuid, Route)> {
    let mut parts = href.strip_prefix("#/")?.split('/');
    let workspace = parts.next()?.parse().ok()?;
    let kind = parts.next()?;
    let ids = parts.take(4).collect::<Vec<_>>();
    let mut route = Route::default();
    route.page = match (kind, ids.as_slice()) {
        ("open", []) => Page::Home,
        ("welcome", []) => Page::Welcome,
        ("machines", []) => Page::Machines,
        ("new", []) => Page::Department,
        ("issues" | "inbox", []) => Page::All,
        ("home" | "board" | "settings", [dept]) => {
            route.department = Some(dept.parse().ok()?);
            if kind == "settings" {
                Page::Edit
            } else {
                Page::Home
            }
        }
        ("home", [dept, "issue", id]) | ("issue", [dept, id]) | ("issue", [dept, id, "log"]) => {
            route.department = Some(dept.parse().ok()?);
            route.issue = Some(id.parse().ok()?);
            if kind == "home" {
                Page::Home
            } else if ids.len() == 3 {
                Page::Log
            } else {
                Page::Activity
            }
        }
        _ => return None,
    };
    Some((workspace, route))
}
impl Desktop {
    pub(super) fn follow(&mut self, href: &str, cx: &mut Cx) {
        if href == "#" {
            self.reset();
            cx.notify();
            return;
        }
        let Some((ws, mut route)) = parse(href) else {
            return;
        };
        if self
            .view
            .client
            .as_ref()
            .is_some_and(|o| o.workspace().id != ws)
        {
            if route == Route::default() {
                self.open(ws, cx);
            }
            return;
        }
        if route.page == Page::Department {
            self.edit(None, cx);
        } else if route.page == Page::Edit {
            self.edit(route.department, cx);
        } else {
            if route == Route::default() && !self.view.product.phone {
                route.department = self.view.data.index.departments.first().map(|d| d.id);
            }
            self.navigate(route);
        }
        cx.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::{Page, Uuid, parse};
    #[test]
    fn quick_log_and_activity_are_distinct() {
        let [ws, d, i] = [1, 2, 3].map(Uuid::from_u128);
        for (path, page) in [
            (format!("home/{d}/issue/{i}"), Page::Home),
            (format!("issue/{d}/{i}"), Page::Activity),
            (format!("issue/{d}/{i}/log"), Page::Log),
        ] {
            let (w, r) = parse(&format!("#/{ws}/{path}")).unwrap();
            assert!(r.page == page);
            assert_eq!((w, r.department, r.issue), (ws, Some(d), Some(i)));
            assert!(parse(&format!("#/{ws}/{path}/extra")).is_none());
        }
    }
}
