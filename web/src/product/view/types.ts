import type { ReactNode } from "react";

// The contract between the layout (this folder) and the containers.
// All text arrives localized. Timestamps are Unix milliseconds.

export type Person = {
  id: string;
  name: string;
  kind: "human" | "coordinator" | "worker" | "system";
};
export type TextPart = string | { mention: Person };
export type IssueRef = {
  id: string;
  number: number;
  title: string;
  href: string;
};

export type Status = "open" | "in_progress" | "in_review" | "done" | "canceled";
export type Priority = "none" | "urgent" | "high" | "medium" | "low";
export type Group = "needs_you" | "working" | "next" | "done";
export type IssueItem = IssueRef & {
  departmentId: string;
  departmentName: string;
  worker: Person | null;
  group: Group;
  state: string; // one short sentence, never raw tool output
  problem?: boolean; // failed, interrupted or unknown
  updatedAt: number;
};

export type Reply = {
  id: string;
  label: string;
  primary?: boolean;
  busy?: boolean;
  disabled?: boolean;
  confirm?: { title: string; body: string }; // asked before it is sent
};

export type TimelineItem =
  | {
      type: "message";
      id: string;
      from: Person;
      to: Person | null;
      at: number;
      body: TextPart[];
      code?: string; // the command an approval asks about
      link?: { label: string; href: string }; // such as settings, after a failure
      source?: IssueRef; // shown in the room, said in this issue
      issues?: IssueItem[]; // issues this message opened
      replies?: Reply[];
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
        to: Person;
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
  recipients: Person[]; // the @ menu; one entry hides the switch
  onTo: (personId: string) => void;
  onSend: (text: string) => Promise<boolean>; // false keeps the draft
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
  // Without onLoad there is more, but no more of it can be shown.
  earlier?: { busy: boolean; onLoad?: () => void };
  notices?: Notice[];
  onNotice?: (noticeId: string) => void;
};

export type RoomProps = Load & {
  coordinator: Person;
  members: Person[];
  place: string; // which machine, on or off
  settingsHref: string;
  backHref: string; // the room list, on a phone
  items: TimelineItem[];
  live: string | null; // “Tansy is working”
  issues: IssueItem[]; // side panel; empty hides it
  panelOpen: boolean;
  onPanel: (open: boolean) => void;
  onReply: (itemId: string, replyId: string) => void;
  composer: ComposerProps;
  children?: ReactNode; // the open QuickIssue, in place of the panel
};

// The side panel in a room. It shows the work log.
export type QuickIssueProps = Load & {
  issue: IssueItem;
  people: Person[];
  items: TimelineItem[];
  live: string | null;
  actions: Reply[]; // finish, start, stop, reopen, start fresh
  onAction: (id: string) => void;
  onReply: (itemId: string, replyId: string) => void;
  detailHref: string; // the full page
  closeHref: string;
  closing: boolean;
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

export type IssuePageProps = {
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
      onAdd?: () => void;
      onRemove?: (id: string) => void;
    };
    facts: { label: string; value: string }[]; // repository, branch, machine
  };
  tab: "activity" | "log";
  activityHref: string;
  logHref: string;
  comments: number; // comments only, not changes
  activity: Pane;
  log: Pane & { live: string | null; onRunDetails?: () => void };
  actions: Reply[];
  onAction: (id: string) => void;
  closeHref: string;
  closing: boolean;
};

export type IssuesPageProps = Load & {
  waiting: { issue: IssueItem; says: TextPart[]; replies: Reply[] }[];
  groupBy: "state" | "room";
  onGroupBy: (by: "state" | "room") => void;
  groups: { id: string; label: string; items: IssueItem[] }[];
  onReply: (issueId: string, replyId: string) => void;
  onNew: () => void;
};

export type FrameProps = {
  tab: "rooms" | "issues";
  roomsHref: string;
  issuesHref: string;
  needsYou: number;
  // On a phone, the rooms tab with no current room shows this list alone.
  rooms: {
    id: string;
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
    links: { label: string; href: string }[];
    onSignOut: () => void;
  };
  children: ReactNode;
};
