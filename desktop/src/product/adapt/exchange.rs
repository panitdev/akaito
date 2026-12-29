//! A room folds routed messages by exchange. Calls arrive newest first.
use super::*;
use model::{AgentCall, CallActor, CallState, Recipient};

fn participant(a: &CallActor) -> Person {
    Person {
        id: a.id.to_string(),
        name: a.name.clone(),
        kind: a.kind.clone(),
    }
}

impl Adapter<'_> {
    fn call_status(&self, state: CallState) -> Option<&'static str> {
        match state {
            CallState::Pending => Some(self.t("Pending delivery", "전달 대기 중")),
            CallState::Missed => Some(self.t("Missed call", "미전달")),
            CallState::Delivered => None,
        }
    }

    pub(super) fn addressed_to(&self, message: &mut Message, recipients: &[Recipient]) {
        let mut statuses = vec![];
        for r in recipients {
            if let Some(actor) = &r.actor {
                message.to.push(participant(actor));
            }
            if let Some(label) = self.call_status(r.state) {
                statuses.push(match &r.actor {
                    Some(a) if recipients.len() > 1 => format!("{} · {label}", a.name),
                    _ => label.into(),
                });
            }
        }
        if !statuses.is_empty() {
            message.delivery = Some(statuses.join(" · "));
        }
    }

    fn exchange_summary(&self, calls: &[&AgentCall], people: &[Person]) -> String {
        let missed: Vec<_> = calls
            .iter()
            .filter(|c| c.state == CallState::Missed)
            .map(|c| {
                let to = c.target.as_ref().map_or(
                    self.t("No worker assigned", "배정된 작업자 없음"),
                    |a| a.name.as_str(),
                );
                format!(
                    "{} · {} → {to} #{}",
                    self.t("Missed call", "미전달"),
                    c.sender.name,
                    c.issue.number
                )
            })
            .collect();
        if !missed.is_empty() {
            return missed.join(" · ");
        }
        let names = people
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        if calls.iter().any(|c| c.state == CallState::Pending) {
            return format!("{} · {names}", self.t("Pending delivery", "전달 대기 중"));
        }
        let first = calls[0];
        let Some(target) = &first.target else {
            return names;
        };
        let from = &first.sender.name;
        let to = &target.name;
        let Some(second) = calls.get(1) else {
            return match (first.sender.kind.as_str(), self.ko) {
                ("worker", true) => format!("{from}가 {to}에게 물어봤어요"),
                ("worker", false) => format!("{from} asked {to}"),
                (_, true) => format!("{from}가 {to}에게 메시지를 보냈어요"),
                (_, false) => format!("{from} messaged {to}"),
            };
        };
        // Runs link a whole exchange. Only label unambiguous question,
        // forward and reply sequences.
        if first.sender.kind == "worker"
            && second.sender.id == target.id
            && let Some(next) = &second.target
        {
            if calls.len() == 2 && next.id == first.sender.id {
                return if self.ko {
                    format!("{to}가 {from}에게 답했어요")
                } else {
                    format!("{to} answered {from}")
                };
            }
            if next.id != first.sender.id
                && (calls.len() == 2
                    || (calls.len() == 3
                        && calls[2].sender.id == second.sender.id
                        && calls[2]
                            .target
                            .as_ref()
                            .is_some_and(|p| p.id == first.sender.id)))
            {
                return if self.ko {
                    format!("{from}가 물어본 것을 {to}가 {}에게 전했어요", next.name)
                } else {
                    format!("{to} passed {from}’s question to {}", next.name)
                };
            }
        }
        names
    }

    fn exchange(&self, calls: &[&AgentCall], department: Uuid) -> TimelineItem {
        let mut people = Vec::new();
        let mut positions = HashMap::new();
        let mut add = |a: &CallActor| {
            if let Some(&i) = positions.get(&a.id) {
                people[i] = participant(a);
            } else {
                positions.insert(a.id, people.len());
                people.push(participant(a));
            }
        };
        let mut lines = vec![];
        for c in calls {
            add(&c.sender);
            let Some(target) = &c.target else { continue };
            add(target);
            lines.push(ExchangeLine {
                id: c.id.clone(),
                from: participant(&c.sender),
                to: participant(target),
                issue: IssueRef {
                    id: c.issue.id.to_string(),
                    number: c.issue.number,
                    title: c.issue.title.clone(),
                    href: self.issue_href(department, c.issue.id, true),
                },
                body: mention_parts(&c.body, &c.mentions, None),
            });
        }
        TimelineItem::Exchange(Exchange {
            id: format!("exchange-{}", calls[0].exchange_id),
            summary: self.exchange_summary(calls, &people),
            people,
            lines,
        })
    }

    pub(super) fn room_timeline(
        &self,
        items: Vec<TimelineItem>,
        calls: &[AgentCall],
        department: Uuid,
    ) -> Vec<TimelineItem> {
        if calls.is_empty() {
            return items;
        }
        let mut messages = HashSet::new();
        let mut groups = Vec::<Vec<&AgentCall>>::new();
        let mut positions = HashMap::new();
        for c in calls {
            messages.insert(c.message_id.to_string());
            let i = *positions.entry(c.exchange_id).or_insert_with(|| {
                groups.push(vec![]);
                groups.len() - 1
            });
            groups[i].push(c);
        }
        // Preserve the server's order even when clocks move backwards.
        let mut folds: Vec<_> = groups
            .into_iter()
            .map(|mut group| {
                let at = group[0].created_at;
                group.reverse();
                (at, self.exchange(&group, department))
            })
            .collect();
        folds.sort_by_key(|f| std::cmp::Reverse(f.0));
        let mut result = Vec::with_capacity(items.len() + folds.len());
        for item in items {
            let at = match &item {
                TimelineItem::Message(m) if messages.contains(&m.id) => continue,
                TimelineItem::Message(m) => m.at,
                TimelineItem::Event(e) => e.at,
                TimelineItem::Exchange(_) => unreachable!("room exchanges are inserted here"),
            };
            while folds.last().is_some_and(|f| f.0 < at) {
                result.push(folds.pop().unwrap().1);
            }
            result.push(item);
        }
        result.extend(folds.into_iter().rev().map(|f| f.1));
        result
    }
}
