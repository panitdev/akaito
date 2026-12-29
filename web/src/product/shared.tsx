import { ArrowLeft } from "lucide-react";
import { motion, useReducedMotion } from "framer-motion";
import { quick } from "./motion";
import { Button } from "@charlotte-ui/button";
import type { ReactNode } from "react";
import { language } from "../text";
import { statusLabel, type Status } from "./labels";
import "./shared.css";

const ring = <circle cx="8" cy="8" r="5.5" />;
const glyph: Record<Status, ReactNode> = {
  open: ring,
  in_progress: (
    <>
      {ring}
      <path d="M8 5v3l2 1" />
    </>
  ),
  in_review: (
    <>
      {ring}
      <circle cx="8" cy="8" r="1.5" />
    </>
  ),
  done: <path d="m3 8.5 3.2 3.2L13 5" />,
  canceled: (
    <>
      {ring}
      <path d="M4.1 11.9 11.9 4.1" />
    </>
  ),
  queued: <circle cx="8" cy="8" r="5.5" strokeDasharray="2.5 3" />,
  starting: <path d="m5 3 7 5-7 5z" />,
  running: <path d="M1.5 9.5C3 3.5 6 3.5 8 8s5 4.5 6.5-1.5" />,
  waiting_approval: <path d="M8 2.5v6M8 12.5v.1" />,
  waiting_machine: (
    <>
      <rect x="2" y="3" width="12" height="8" rx="1.5" />
      <path d="M6 14h4" />
    </>
  ),
  canceling: (
    <>
      {ring}
      <path d="M6.5 6.5h3v3h-3z" />
    </>
  ),
  succeeded: (
    <>
      {ring}
      <path d="m5.3 8 1.8 1.9 3.6-3.7" />
    </>
  ),
  failed: <path d="m4 4 8 8M4 12l8-8" />,
  stopped: <rect x="3.5" y="3.5" width="9" height="9" rx="1.5" />,
  interrupted: <path d="M5.5 3v10m5-10v10" />,
  unknown: <path d="M5 5a3 3 0 1 1 4.5 2.6Q8 8.4 8 9.5M8 13v.1" />,
};

export function StatusGlyph({
  status,
  decorative,
}: {
  status: Status;
  decorative?: boolean;
}) {
  const reduce = useReducedMotion();
  return (
    <svg
      className="st"
      data-status={status}
      viewBox="0 0 16 16"
      aria-hidden={decorative}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : statusLabel(status)}
    >
      <motion.g
        key={status}
        initial={reduce ? false : { opacity: 0 }}
        animate={{ opacity: 1 }}
        transition={quick}
      >
        {glyph[status]}
      </motion.g>
    </svg>
  );
}

export function Page({
  back,
  title,
  actions,
  children,
}: {
  back?: string;
  title: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <main>
      <motion.div layoutScroll className="scroll">
        <div className="page">
          <header className="head">
            {back ? (
              <Button variant="ghost" size="icon" asChild>
                <a href={back} aria-label={language === "ko" ? "뒤로" : "Back"}>
                  <ArrowLeft aria-hidden />
                </a>
              </Button>
            ) : null}
            <h2 className="grow">{title}</h2>
            {actions}
          </header>
          {children}
        </div>
      </motion.div>
    </main>
  );
}
