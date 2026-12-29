import { MotionConfig } from "framer-motion";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { sample } from "./product/view/sample";
import { language } from "./text";
import "./styles.css";

// Development only: open /preview.html#<screen> under `bun run dev`. Language
// and theme follow the browser. `vite build` starts at index.html and leaves
// this page out.
const data = sample(language);

// Each screen shows its props until its component exists.
const screens: Record<string, unknown> = {
  rooms: data.frame,
  room: data.room,
  "room-first": data.firstRoom,
  "room-offline": data.offlineRoom,
  quick: data.quickIssue,
  issue: data.issuePage,
  "issue-log": { ...data.issuePage, tab: "log" },
  "issue-loading": data.loadingIssue,
  issues: data.issuesPage,
};

function Preview() {
  const [name, setName] = useState(location.hash.slice(1));
  useEffect(() => {
    const read = () => setName(location.hash.slice(1));
    addEventListener("hashchange", read);
    return () => removeEventListener("hashchange", read);
  }, []);
  const current = Object.hasOwn(screens, name) ? name : "room";
  return (
    <>
      <nav aria-label="Screens" className="flex flex-wrap gap-4 p-4">
        {Object.keys(screens).map((screen) => (
          <a
            key={screen}
            href={"#" + screen}
            aria-current={screen === current ? "page" : undefined}
            className="underline aria-[current]:font-semibold"
          >
            {screen}
          </a>
        ))}
      </nav>
      <pre className="p-4 whitespace-pre-wrap wrap-anywhere">
        {JSON.stringify(screens[current], null, 2)}
      </pre>
    </>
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
