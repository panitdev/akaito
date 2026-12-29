import { MotionConfig } from "framer-motion";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { Frame } from "./product/view/frame";
import { IssuePage, QuickIssue } from "./product/view/issue";
import { IssuesPage } from "./product/view/issues";
import { Room } from "./product/view/room";
import { sample } from "./product/view/sample";
import type { RoomProps, TimelineItem } from "./product/view/types";
import { language } from "./text";
import "./styles.css";

// Development only: open /preview.html#<screen> under `bun run dev`. Language
// and theme follow the browser. `vite build` starts at index.html and leaves
// this page out.
const data = sample(language);

function Screen({ name }: { name: string }) {
  const [draft, setDraft] = useState("");
  const [panel, setPanel] = useState(
    () => matchMedia("(min-width: 1181px)").matches,
  );
  const [query, setQuery] = useState("");
  const [by, setBy] = useState<"state" | "room">("state");
  const [said, setSaid] = useState<TimelineItem[]>([]);
  const room = (props: RoomProps) => (
    <Room
      {...props}
      items={[...props.items, ...said]}
      panelOpen={panel}
      onPanel={setPanel}
      composer={{
        ...props.composer,
        draft,
        onDraft: setDraft,
        onSend: async (body) => {
          setTimeout(() => {
            const at = Date.now();
            setSaid((all) => [
              ...all,
              {
                type: "message",
                id: `sent-${at}`,
                from: { id: "mina", kind: "human", name: "Mina" },
                to: [],
                at,
                body: [body],
              },
            ]);
          }, 600);
          return { animate: true, prompt: true };
        },
      }}
    />
  );
  switch (name) {
    case "rooms":
      return null;
    case "room":
      return room(data.room);
    case "room-first":
      return room(data.firstRoom);
    case "room-offline":
      return room(data.offlineRoom);
    case "quick":
      return room({
        ...data.room,
        children: (
          <QuickIssue
            {...data.quickIssue}
            composer={{ ...data.quickIssue.composer, draft, onDraft: setDraft }}
          />
        ),
      });
    case "issue":
    case "issue-log": {
      const page = data.issuePage;
      const { related } = page.properties;
      const pane = name === "issue" ? page.activity : page.log;
      const composer = { ...pane.composer, draft, onDraft: setDraft };
      return (
        <IssuePage
          {...page}
          properties={{
            ...page.properties,
            related: related?.add && {
              ...related,
              add: {
                ...related.add,
                query,
                onQuery: setQuery,
                found: related.add.found.filter((issue) =>
                  `#${issue.number} ${issue.title}`
                    .toLowerCase()
                    .includes(query.toLowerCase()),
                ),
              },
            },
          }}
          tab={name === "issue" ? "activity" : "log"}
          activity={{ ...page.activity, composer }}
          log={{ ...page.log, composer }}
        />
      );
    }
    case "issue-loading":
      return <IssuePage {...data.loadingIssue} />;
    case "issues":
      return <IssuesPage {...data.issuesPage} groupBy={by} onGroupBy={setBy} />;
    default:
      return null;
  }
}

const screens = [
  "rooms",
  "room",
  "room-first",
  "room-offline",
  "quick",
  "issue",
  "issue-log",
  "issue-loading",
  "issues",
];

function Preview() {
  const [name, setName] = useState(location.hash.slice(1));
  useEffect(() => {
    const read = () => setName(location.hash.slice(1));
    addEventListener("hashchange", read);
    return () => removeEventListener("hashchange", read);
  }, []);
  if (!screens.includes(name))
    return (
      <nav aria-label="Screens" className="grid justify-start gap-2 p-6">
        {screens.map((screen) => (
          <a key={screen} href={"#" + screen} className="underline">
            {screen}
          </a>
        ))}
      </nav>
    );
  const current =
    name === "rooms"
      ? null
      : name === "room-offline"
        ? "infrastructure"
        : "backend";
  return (
    <Frame
      {...data.frame}
      tab={/^(room|quick)/.test(name) ? "rooms" : "issues"}
      rooms={data.frame.rooms.map((room) => ({
        ...room,
        current: room.id === current,
      }))}
    >
      {/* The quick view opens and closes beside a room that stays. */}
      <Screen key={name === "quick" ? "room" : name} name={name} />
    </Frame>
  );
}

document.documentElement.lang = language;
const scheme = matchMedia("(prefers-color-scheme: dark)");
const syncTheme = () =>
  document.documentElement.classList.toggle("dark", scheme.matches);
syncTheme();
scheme.addEventListener("change", syncTheme);

createRoot(document.getElementById("root")!).render(
  <MotionConfig reducedMotion="user">
    <Preview />
  </MotionConfig>,
);
