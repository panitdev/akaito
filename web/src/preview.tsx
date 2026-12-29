import { MotionConfig } from "framer-motion";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { Frame } from "./product/view/frame";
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
    default:
      // The props of a screen whose component does not exist yet.
      return (
        <pre className="overflow-auto p-4 whitespace-pre-wrap wrap-anywhere">
          {JSON.stringify(pending[name], null, 2)}
        </pre>
      );
  }
}

const pending: Record<string, unknown> = {
  quick: data.quickIssue,
  issue: data.issuePage,
  "issue-log": { ...data.issuePage, tab: "log" },
  "issue-loading": data.loadingIssue,
  issues: data.issuesPage,
};
const screens = [
  "rooms",
  "room",
  "room-first",
  "room-offline",
  ...Object.keys(pending),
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
      <Screen key={name} name={name} />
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
