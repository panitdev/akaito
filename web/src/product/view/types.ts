import type { ReactNode } from "react";

// The contract between the layout (this folder) and the containers.
// All text arrives localized. Timestamps are Unix milliseconds.

export type Person = {
  id: string;
  name: string;
  kind: "human" | "coordinator" | "worker" | "system";
};
export type MentionTarget =
  Person | { id: string; name: string; kind: "department" };
export type TextPart = string | { mention: MentionTarget };
export type IssueRef = {
  id: string;
  number: number;
  title: string;
  href: string;
};

export type Status = "open" | "in_progress" | "in_review" | "done" | "canceled";
export type IssueState =
  | Status
  | "queued"
  | "starting"
  | "running"
  | "waiting_approval"
  | "waiting_machine"
  | "canceling"
  | "stopped"
  | "succeeded"
  | "failed"
  | "interrupted"
  | "unknown";
export type Priority = "none" | "urgent" | "high" | "medium" | "low";
export type Group = "needs_you" | "working" | "next" | "done";
export type IssueItem = IssueRef & {
  departmentId: string;
  departmentName: string;
  worker: Person | null;
  group: Group;
  status: IssueState; // picks the glyph; group decides where it is listed
  state: string; // one short sentence, never raw tool output
  openedBy: Person;
  initiatedBy: Person; // the human behind it
  current?: boolean; // open right now
  updatedAt: number;
};

export type Reply = {
  id: string;
  label: string;
  primary?: boolean;
  busy?: boolean;
  disabled?: boolean;
  // Asked before it is sent. Stays open with the problem if that fails.
  confirm?: { title: string; body: string; problem?: string };
};

export type TimelineItem =
  | {
      type: "message";
      id: string;
      key?: string; // the same while a reply streams and after it is saved
      from: Person;
      to: Person[]; // empty: nobody in particular, or not known
      initiatedBy?: Person; // the human behind it, when not the sender
      at: number;
      body: TextPart[];
      code?: string; // the command an approval asks about
      link?: { label: string; href: string }; // such as settings, after a failure
      source?: IssueRef; // shown in the room, said in this issue
      issues?: IssueItem[]; // issues this message opened
      replies?: Reply[];
      feedback?: string; // from the app: time left, or what was decided
      problem?: string; // a reply that could not be sent
      delivery?: string; // only while undelivered or failed
      streaming?: boolean;
    }
  | {
      type: "exchange"; // agents talking to each other, folded
      id: string;
      people: Person[];
      summary: string;
      lines: {
        id: string;
        from: Person;
        to: Person | null; // nobody was assigned, so the call was missed
        issue: IssueRef;
        body: TextPart[];
      }[];
    }
  | {
      type: "event"; // one line: icon, who, what, when
      id: string;
      at: number;
      kind:
        | "created"
        | "started"
        | "stopped"
        | "worker"
        | "status"
        | "edited"
        | "priority"
        | "label"
        | "relation"
        | "other";
      by: Person | null;
      text: string; // the whole localized sentence, name included
      status?: Status; // colors the icon of a status change
      issue?: IssueRef;
    };

export type ComposerProps = {
  draft: string;
  onDraft: (text: string) => void;
  to: Person | null; // null: the mentions in the draft decide
  recipients: Person[]; // the switch; one entry hides it
  mentions: MentionTarget[]; // the @ menu; empty turns it off
  onTo: (personId: string) => void;
  // false keeps the draft. animate is false when an earlier send turns out to
  // have been saved already; prompt says it began a new turn.
  onSend: (
    text: string,
  ) => Promise<false | { animate: boolean; prompt: boolean }>;
  onStop?: () => void;
  state: "ready" | "sending" | "blocked";
  note?: string; // “Sorrel will get this”
  problem?: string;
};

// A standing condition above the composer: a machine that is off, a wake-up
// that was asked for, history that was lost.
export type Notice = {
  id: string;
  text: string;
  link?: { label: string; href: string };
  action?: Reply;
};

export type Load = {
  loading?: boolean;
  problem?: string;
  onRetry?: () => void;
  // Each history is paged on its own. Without onLoad there is more, but no
  // more of it can be shown.
  earlier?: {
    id: string;
    label: string;
    busy: boolean;
    onLoad?: () => void;
  }[];
  notices?: Notice[];
  onNotice?: (noticeId: string) => void;
};

export type RoomProps = Load & {
  name: string; // the department, which can differ from its coordinator
  coordinator: Person | null; // null until it is loaded
  members: Person[];
  place: string; // which machine, on or off
  settingsHref: string;
  backHref: string; // the room list, on a phone
  items: TimelineItem[];
  live: string | null; // “Tansy is working”
  issues: IssueItem[]; // side panel; empty hides it
  issuesPartial?: boolean; // there are more than these
  onNew?: () => void;
  panelOpen: boolean;
  onPanel: (open: boolean) => void;
  onReply: (itemId: string, replyId: string) => void;
  composer: ComposerProps;
  children?: ReactNode; // the open QuickIssue, in place of the panel
};

// An issue opened by a direct link, before or without its data.
export type UnloadedIssueProps = Load & {
  issue: null;
  closeHref: string;
};

// The side panel in a room. It shows the work log.
export type QuickIssueProps = LoadedQuickIssueProps | UnloadedIssueProps;
export type LoadedQuickIssueProps = Load & {
  issue: IssueItem;
  people: Person[];
  items: TimelineItem[];
  live: string | null;
  actions: Reply[]; // finish, start, stop, reopen, start fresh
  onAction: (id: string) => Promise<boolean>; // false: it did not happen
  onReply: (itemId: string, replyId: string) => void;
  detailHref: string; // the full page
  closeHref: string;
  composer: ComposerProps;
};

// No onChange means read-only. A missing property is hidden.
export type Field<T> = {
  value: T;
  onChange?: (value: T) => Promise<boolean>;
  problem?: string;
};

export type Pane = Load & {
  items: TimelineItem[];
  onReply: (itemId: string, replyId: string) => void;
  composer: ComposerProps;
};

export type IssuePageProps = LoadedIssuePageProps | UnloadedIssueProps;
export type LoadedIssuePageProps = {
  issue: IssueItem;
  title: Field<string>;
  description: Field<string>;
  properties: {
    status: Field<Status>;
    priority?: Field<Priority>;
    worker: Person | null;
    labels?: Field<string[]> & { known: string[] };
    room: { name: string; href: string };
    related?: {
      items: IssueItem[];
      onRemove?: (id: string) => void;
      problem?: string; // of the last removal
      add?: Load & {
        query: string;
        onQuery: (query: string) => void; // "" when the picker closes
        found: IssueItem[]; // neither this issue nor one already related
        partial?: boolean; // there are more matches than shown
        onAdd: (id: string) => Promise<boolean>; // false: it did not happen
      };
    };
    facts: { label: string; value: string }[]; // repository, branch, machine
  };
  tab: "activity" | "log";
  activityHref: string;
  logHref: string;
  comments: number; // comments only, not changes
  commentsPartial?: boolean; // there are more than that
  activity: Pane;
  log: Pane & { live: string | null; onRunDetails?: () => void };
  actions: Reply[];
  onAction: (id: string) => Promise<boolean>; // false: it did not happen
  closeHref: string;
};

export type IssuesPageProps = Load & {
  issuesPartial?: boolean;
  waitingPartial?: boolean;
  waiting: {
    id: string; // the approval, or the issue when nothing else is asked
    issue: IssueItem | null; // null: the coordinator asks, in the room
    from?: Person; // absent while the sender is not verified
    href: string;
    at: number;
    says: TextPart[];
    code?: string;
    replies: Reply[];
    feedback?: string;
    loading?: boolean;
    problem?: string;
    onRetry?: () => void;
  }[];
  waitingPage?: {
    current: number;
    total: number;
    onChange: (page: number) => void;
  };
  groupBy: "state" | "room";
  onGroupBy: (by: "state" | "room") => void;
  groups: { id: string; label: string; items: IssueItem[] }[];
  onReply: (itemId: string, replyId: string) => void;
  onNew: () => void;
};

export type FrameProps = {
  tab: "rooms" | "issues" | null; // null: settings, machines and the like
  roomsHref: string;
  issuesHref: string;
  needsYou: number;
  needsYouPartial?: boolean; // this count and each room's are at least
  warning?: string; // the whole workspace is incomplete or out of date
  // On a phone, the rooms tab with no current room shows this list alone.
  rooms: {
    id: string;
    name: string;
    person: Person;
    href: string;
    current: boolean;
    preview: string | null;
    at: number | null;
    needsYou: number;
    issues: IssueItem[]; // working or needing you, under the room
  }[];
  newRoomHref: string;
  account: {
    name: string;
    workspaceName: string;
    links: { label: string; href: string; current?: boolean }[];
    onSignOut: () => void;
  };
  children: ReactNode;
};
