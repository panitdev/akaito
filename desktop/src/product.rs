use crate::{Cx, Desktop, Page, Route};
use akaito_desktop::{tokens::*, types::*};
use charlotte_gpui::{Button, ButtonSize, ButtonVariant};
pub(crate) use conversation::selectable;
use gpui::{prelude::*, *};
use motion::selection;
use parts::*;
pub(crate) use parts::{dialog, icon};
use probe::Probe;
mod activity;
mod composer;
pub(crate) use composer::bind_mentions;
mod conversation;
mod fields;
pub(crate) use fields::Drafts;
mod frame;
mod icons;
mod issue;
mod issues;
pub(crate) mod live;
mod motion;
mod parts;
mod probe;
#[cfg(feature = "specimen")]
pub mod reference;
mod room;
mod routes;
#[derive(Default)]
pub struct State {
    pub screen: Option<Screen>,
    pub details: bool,
    chat: room::ChatState,
    navigation: frame::Navigation,
    issue: issue::IssueUi,
    pub(crate) drafts: Drafts,
    panel: Option<bool>,
    pub phone: bool,
    pub by_room: Option<bool>,
    pub waiting_page: usize,
    travel: std::collections::HashMap<String, motion::Travel>,
    pub search: Option<Entity<gpui_component::input::InputState>>,
}
#[derive(Clone, Default)]
pub struct Screen {
    pub now: i64,
    pub frame: FrameProps,
    pub room: Option<RoomProps>,
    pub quick: Option<QuickIssueProps>,
    pub page: Option<IssuePageProps>,
    pub unloaded: Option<UnloadedIssueProps>,
    pub issues: Option<IssuesPageProps>,
}
fn row() -> Div {
    div().flex().items_center().min_w_0().gap(px(S2))
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn grow() -> Div {
    col().flex_1().min_h_0()
}
impl Desktop {
    fn palette(&self) -> Palette {
        Palette::new(self.dark)
    }
}
impl State {
    pub fn reset_room(&mut self) {
        self.waiting_page = 1;
        self.panel = None;
    }
    #[cfg(feature = "specimen")]
    pub fn room_editor(&self) -> Option<&Entity<charlotte_gpui::TextareaState>> {
        self.chat.room_draft.as_ref()
    }
}

#[cfg(feature = "specimen")]
pub(crate) use probe::capture::{end_frame, start_frames};
