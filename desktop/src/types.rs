//! View props shared by live adapters and the disconnected preview.
//! GPUI listeners handle callbacks. Optional actions have capability flags
//! because functions are absent from the JSON produced by the web preview.
use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum TextPart {
    Text(String),
    Mention { mention: MentionTarget },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TimelineItem {
    Message(Box<Message>),
    Exchange(Exchange),
    Event(Event),
}
impl TimelineItem {
    pub fn display_id(&self) -> &str {
        match self {
            Self::Message(m) => m.display_id(),
            Self::Exchange(e) => &e.id,
            Self::Event(e) => &e.id,
        }
    }
}

pub type MentionTarget = Person;
pub type Status = String;
pub type IssueState = String;
pub type Priority = String;
pub type Group = String;
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub href: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueItem {
    #[serde(flatten)]
    pub reference: IssueRef,
    pub department_id: String,
    pub department_name: String,
    pub worker: Option<Person>,
    pub group: Group,
    pub status: IssueState,
    pub state: String,
    pub opened_by: Person,
    pub initiated_by: Person,
    #[serde(default)]
    pub current: bool,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub label: String,
    pub href: String,
    #[serde(default)]
    pub current: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub disabled: bool,
    pub confirm: Option<Confirm>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    /// The primary answer retains the run's key when its message is saved.
    /// Actions still address the server's message ID.
    pub key: Option<String>,
    pub from: Person,
    #[serde(default)]
    pub to: Vec<Person>,
    pub initiated_by: Option<Person>,
    pub at: i64,
    #[serde(default)]
    pub body: Vec<TextPart>,
    pub code: Option<String>,
    pub link: Option<Link>,
    pub source: Option<IssueRef>,
    #[serde(default)]
    pub issues: Vec<IssueItem>,
    #[serde(default)]
    pub replies: Vec<Reply>,
    pub feedback: Option<String>,
    pub problem: Option<String>,
    pub delivery: Option<String>,
    #[serde(default)]
    pub streaming: bool,
    /// The room adapter places pending run output after the message page.
    #[serde(skip)]
    pub after_history: bool,
}
impl Message {
    pub fn display_id(&self) -> &str {
        self.key.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub id: String,
    #[serde(default)]
    pub people: Vec<Person>,
    pub summary: String,
    #[serde(default)]
    pub lines: Vec<ExchangeLine>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeLine {
    pub id: String,
    pub from: Person,
    pub to: Person,
    pub issue: IssueRef,
    #[serde(default)]
    pub body: Vec<TextPart>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub by: Option<Person>,
    pub text: String,
    pub status: Option<Status>,
    pub issue: Option<IssueRef>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerProps {
    pub draft: String,
    pub to: Option<Person>,
    #[serde(default)]
    pub recipients: Vec<Person>,
    #[serde(default)]
    pub mentions: Vec<MentionTarget>,
    #[serde(default)]
    pub on_stop: bool,
    pub state: String,
    pub note: Option<String>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub id: String,
    pub text: String,
    pub link: Option<Link>,
    pub action: Option<Reply>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Earlier {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub on_load: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    #[serde(default)]
    pub loading: bool,
    pub problem: Option<String>,
    #[serde(default)]
    pub on_retry: bool,
    #[serde(default)]
    pub earlier: Vec<Earlier>,
    #[serde(default)]
    pub notices: Vec<Notice>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomProps {
    #[serde(flatten)]
    pub load: Load,
    pub name: String,
    pub coordinator: Option<Person>,
    #[serde(default)]
    pub members: Vec<Person>,
    pub place: String,
    pub settings_href: String,
    pub back_href: String,
    #[serde(default)]
    pub items: Vec<TimelineItem>,
    pub live: Option<String>,
    #[serde(default)]
    pub issues: Vec<IssueItem>,
    #[serde(default)]
    pub issues_partial: bool,
    #[serde(default)]
    pub on_new: bool,
    #[serde(default)]
    pub panel_open: bool,
    pub composer: ComposerProps,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnloadedIssueProps {
    #[serde(flatten)]
    pub load: Load,
    pub issue: (),
    pub close_href: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickIssueProps {
    #[serde(flatten)]
    pub load: Load,
    pub issue: IssueItem,
    #[serde(default)]
    pub people: Vec<Person>,
    #[serde(default)]
    pub items: Vec<TimelineItem>,
    pub live: Option<String>,
    #[serde(default)]
    pub actions: Vec<Reply>,
    pub detail_href: String,
    pub close_href: String,
    pub composer: ComposerProps,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field<T> {
    pub value: T,
    #[serde(default)]
    pub on_change: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pane {
    #[serde(flatten)]
    pub load: Load,
    #[serde(default)]
    pub items: Vec<TimelineItem>,
    pub composer: ComposerProps,
    pub live: Option<String>,
    #[serde(default)]
    pub on_run_details: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuePageProps {
    pub issue: IssueItem,
    pub title: Field<String>,
    pub description: Field<String>,
    pub properties: Properties,
    pub tab: String,
    pub activity_href: String,
    pub log_href: String,
    pub comments: usize,
    pub activity: Pane,
    pub log: Pane,
    #[serde(default)]
    pub actions: Vec<Reply>,
    pub close_href: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Properties {
    pub status: Field<Status>,
    pub priority: Option<Field<Priority>>,
    pub worker: Option<Person>,
    pub labels: Option<Labels>,
    pub room: RoomLink,
    pub related: Option<Related>,
    #[serde(default)]
    pub facts: Vec<Fact>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Labels {
    #[serde(flatten)]
    pub field: Field<Vec<String>>,
    #[serde(default)]
    pub known: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomLink {
    pub name: String,
    pub href: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Related {
    #[serde(default)]
    pub items: Vec<IssueItem>,
    #[serde(default)]
    pub on_add: bool,
    #[serde(default)]
    pub on_remove: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuesPageProps {
    #[serde(flatten)]
    pub load: Load,
    #[serde(default)]
    pub issues_partial: bool,
    #[serde(default)]
    pub waiting_partial: bool,
    #[serde(default)]
    pub waiting: Vec<Waiting>,
    pub waiting_page: Option<WaitingPage>,
    pub group_by: String,
    #[serde(default)]
    pub groups: Vec<IssueGroup>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: String,
    pub issue: Option<IssueItem>,
    pub from: Option<Person>,
    pub href: String,
    pub at: i64,
    #[serde(default)]
    pub says: Vec<TextPart>,
    pub code: Option<String>,
    #[serde(default)]
    pub replies: Vec<Reply>,
    pub feedback: Option<String>,
    #[serde(default)]
    pub loading: bool,
    pub problem: Option<String>,
    #[serde(default)]
    pub on_retry: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingPage {
    pub current: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueGroup {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub items: Vec<IssueItem>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameProps {
    pub tab: Option<String>,
    pub rooms_href: String,
    pub issues_href: String,
    pub needs_you: usize,
    #[serde(default)]
    pub needs_you_partial: bool,
    pub warning: Option<String>,
    #[serde(default)]
    pub rooms: Vec<RoomLinkItem>,
    pub new_room_href: String,
    pub account: Account,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomLinkItem {
    pub id: String,
    pub name: String,
    pub person: Person,
    pub href: String,
    #[serde(default)]
    pub current: bool,
    pub preview: Option<String>,
    pub at: Option<i64>,
    pub needs_you: usize,
    #[serde(default)]
    pub issues: Vec<IssueItem>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub workspace_name: String,
    #[serde(default)]
    pub links: Vec<Link>,
}

#[cfg(any(feature = "specimen", test))]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fixture {
    pub now: i64,
    pub frame: FrameProps,
    pub loading_issue: UnloadedIssueProps,
    pub room: RoomProps,
    pub first_room: RoomProps,
    pub offline_room: RoomProps,
    pub quick_issue: QuickIssueProps,
    pub issue_page: IssuePageProps,
    pub issues_page: IssuesPageProps,
}

impl std::ops::Deref for IssueItem {
    type Target = IssueRef;
    fn deref(&self) -> &IssueRef {
        &self.reference
    }
}

#[cfg(any(feature = "specimen", test))]
impl Fixture {
    pub fn load(ko: bool) -> Self {
        let mut data: Self = serde_json::from_str(if ko {
            include_str!("../reference/fixture.ko.json")
        } else {
            include_str!("../reference/fixture.en.json")
        })
        .expect("web preview props");
        // sample.ts supplies these callbacks, which JSON.stringify omits.
        for room in [&mut data.room, &mut data.first_room, &mut data.offline_room] {
            room.on_new = true;
        }
        let page = &mut data.issue_page;
        page.title.on_change = true;
        page.description.on_change = true;
        page.properties.status.on_change = true;
        if let Some(p) = &mut page.properties.priority {
            p.on_change = true;
        }
        if let Some(l) = &mut page.properties.labels {
            l.field.on_change = true;
        }
        if let Some(r) = &mut page.properties.related {
            r.on_add = true;
            r.on_remove = true;
        }
        page.log.on_run_details = true;
        data
    }
}
#[test]
fn localized_preview_contract() {
    for ko in [false, true] {
        let data = Fixture::load(ko);
        assert!(!data.room.items.is_empty());
        assert!(!data.issue_page.activity.items.is_empty());
        assert!(data.loading_issue.load.loading);
    }
}
