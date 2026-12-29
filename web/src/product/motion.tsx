import { animate, useReducedMotion } from "framer-motion";
import { useLayoutEffect, useRef, useState, type RefObject } from "react";

// Duration-based springs use the same curve for both ends of a reversal.
export const travel = { type: "spring", duration: 0.28, bounce: 0 } as const;
export const quick = { ...travel, duration: 0.14 };
export const still = { duration: 0 };
// Old content is gone before the new one shows, so two texts never overlap.
const leave = 0.09;
export const loaderDelay = 150;

// Mount with a key. When the key changes, a picture of the old content leaves
// while the new one arrives. The old one is no longer live, so it loads nothing.
export function Swap({ selector }: { selector: string }) {
  const mark = useRef<HTMLSpanElement>(null);
  const reduce = useReducedMotion();
  const still = useRef(reduce);
  useLayoutEffect(() => {
    still.current = reduce;
  }, [reduce]);
  useLayoutEffect(() => {
    const parent = mark.current!.parentElement!;
    const at = () =>
      parent.querySelector<HTMLElement>(selector + ":not([data-left])");
    const arrived = at();
    const entering =
      arrived && !still.current && "swapped" in parent.dataset
        ? animate(
            arrived,
            { y: [8, 0], opacity: [0, 1] },
            { duration: 0.22, delay: leave, ease: "easeOut" },
          )
        : null;
    // The animation starts a frame later. Do not show the new content until then.
    if (entering) arrived!.style.opacity = "0";
    return () => {
      entering?.complete();
      const old = at();
      if (!old || still.current) return;
      parent.dataset.swapped = "";
      const box = old.getBoundingClientRect();
      const left = old.cloneNode(true) as HTMLElement;
      const scrolled: [number, number][] = [];
      old.querySelectorAll("*").forEach((element, i) => {
        if (element.scrollTop) scrolled.push([i, element.scrollTop]);
      });
      const { scrollTop } = old;
      left.dataset.left = "";
      left.inert = true;
      left.ariaHidden = "true";
      left.removeAttribute("role");
      left.querySelectorAll("[id]").forEach((e) => e.removeAttribute("id"));
      Object.assign(left.style, {
        position: "fixed",
        margin: "0",
        left: box.x + "px",
        top: box.y + "px",
        width: box.width + "px",
        height: box.height + "px",
        pointerEvents: "none",
      });
      queueMicrotask(() => {
        // Only when it was replaced, not when the whole screen went away.
        if (old.isConnected || !parent.isConnected) return;
        parent.append(left);
        left.scrollTop = scrollTop;
        const inner = left.querySelectorAll("*");
        for (const [i, top] of scrolled) inner[i].scrollTop = top;
        animate(
          left,
          { opacity: [1, 0] },
          { duration: leave, ease: "easeIn", onComplete: () => left.remove() },
        );
      });
    };
  }, [selector]);
  return <span ref={mark} hidden />;
}

// Opens and closes a side pane beside `.v-main`. The columns change at once and
// both parts travel from where they were, so text wraps once, not every frame.
// The pane stays mounted until it has left.
// Until the content is known it takes its place at once.
export function useSide(open: boolean, known = true) {
  const settled = useRef(known);
  const root = useRef<HTMLElement>(null);
  const reduce = useReducedMotion();
  const [mounted, setMounted] = useState(open);
  const progress = useRef(Number(open));
  const opener = useRef<HTMLElement>(null);
  if (open && !mounted) setMounted(true);
  useLayoutEffect(() => {
    const main = root.current;
    const side = main?.querySelector<HTMLElement>(":scope > .v-side");
    if (!main || !side) return;
    const target = Number(open);
    const focused = document.activeElement as HTMLElement | null;
    side.inert = !open;
    if (open && focused && !side.contains(focused)) opener.current = focused;
    // On a phone the pane covers the rest, which leaves the tab order then.
    if (!open) delete main.dataset.side;
    if (!open && (focused === document.body || side.contains(focused)))
      opener.current?.focus({ preventScroll: true });
    const finish = () => {
      progress.current = target;
      main.style.removeProperty("--shift");
      side.style.transform = open ? "" : "translateX(100%)";
      if (open) main.dataset.side = "";
      else setMounted(false);
    };
    // A leaving pane gives up its column first, so the text wraps only once.
    side.style.position = open ? "" : "absolute";
    if (reduce || !settled.current || progress.current === target)
      return finish();
    const width = side.getBoundingClientRect().width;
    // A pane that covers the conversation leaves it where it is.
    const beside = matchMedia("(min-width: 1181px)").matches;
    const paint = (value: number) => {
      progress.current = value;
      side.style.transform = `translateX(${width * (1 - value)}px)`;
      if (beside)
        main.style.setProperty(
          "--shift",
          `${(width / 2) * (target - value)}px`,
        );
    };
    paint(progress.current);
    const animation = animate(progress.current, target, {
      ...travel,
      onUpdate: paint,
      onComplete: finish,
    });
    return () => animation.stop();
  }, [open, mounted, reduce]);
  useLayoutEffect(() => {
    settled.current = known;
  }, [known]);
  return { root, mounted };
}

// The log jumps to its end when something arrives. Start the rows above it
// where they were and let them move up once, together with what arrived. Each
// row has its full height from the start, so nothing is cut off on the way.
// A reader further up stays in place.
export function useTail(
  root: RefObject<HTMLElement | null>,
  scope: string | undefined,
  sending: boolean,
) {
  const reduce = useReducedMotion();
  const before = useRef({ scope, sent: 0, rows: new Set<Element>() });
  const moving = useRef<() => Map<HTMLElement, number>>(null);
  useLayoutEffect(() => {
    const log = root.current;
    if (!log) return;
    const old = before.current;
    const rows = [
      ...log.querySelectorAll<HTMLElement>(
        ":scope > :is([data-item], .v-day, .v-mine)",
      ),
    ];
    // A sent text already has its place when its saved message replaces it.
    const sent = sending ? (rows.at(-1)?.offsetHeight ?? 0) : 0;
    before.current = { scope, sent, rows: new Set(rows) };
    if (reduce || sending || !old.rows.size || old.scope !== scope) return;
    if (rows.every((row) => old.rows.has(row))) return;
    if (log.scrollHeight - log.clientHeight - log.scrollTop > 1) return;
    const left = moving.current?.();
    const saved = old.sent
      ? [...rows]
          .reverse()
          .find((row) => !old.rows.has(row) && row.matches(".v-mine"))
      : undefined;
    let shift = 0;
    let arrived: HTMLElement[] = [];
    const moves: { row: HTMLElement; from: number; fade: boolean }[] = [];
    for (const row of rows.reverse()) {
      if (row !== saved && !old.rows.has(row)) {
        shift += row.offsetHeight + parseFloat(getComputedStyle(row).marginTop);
        arrived.push(row);
        continue;
      }
      const from = Math.min(shift, log.clientHeight);
      // Older pages open above every known row and do not move.
      for (const row of arrived)
        moves.push({ row, from: Math.min(from, rise), fade: true });
      arrived = [];
      const y = from + (left?.get(row) ?? 0);
      if (y) moves.push({ row, from: y, fade: false });
    }
    // What stands under the saved text opens there. The text stays whole.
    const opens = saved ? saved.offsetHeight - old.sent : 0;
    const under = saved
      ? [
          ...saved.querySelectorAll<HTMLElement>(
            ":scope > .cui-chat-user-message ~ *",
          ),
        ]
      : [];
    if (!moves.length && opens <= 0) return;
    // Room to rise from, so that a moving row does not lengthen the log.
    log.style.setProperty("padding-bottom", `calc(var(--s3) + ${rise}px)`);
    log.style.setProperty("margin-bottom", `-${rise}px`);
    const paint = (rest: number) => {
      for (const { row, from, fade } of moves) {
        row.style.translate = `0 ${from * rest}px`;
        if (fade) row.style.opacity = String(1 - rest);
      }
      if (!saved || opens <= 0) return;
      saved.style.overflow = "clip";
      saved.style.height = `${old.sent + opens * (1 - rest)}px`;
      for (const e of under) e.style.opacity = String(1 - rest);
      log.scrollTo(0, log.scrollHeight);
    };
    let rest = 1;
    paint(rest);
    const animation = animate(1, 0, {
      ...travel,
      onUpdate: (value) => paint((rest = value)),
      onComplete: () => void moving.current?.(),
    });
    moving.current = () => {
      animation.stop();
      for (const { row } of moves) row.style.translate = row.style.opacity = "";
      for (const e of under) e.style.opacity = "";
      if (saved) saved.style.overflow = saved.style.height = "";
      log.style.removeProperty("padding-bottom");
      log.style.removeProperty("margin-bottom");
      moving.current = null;
      return new Map(moves.map(({ row, from }) => [row, from * rest]));
    };
  });
  useLayoutEffect(() => () => void moving.current?.(), []);
}

const rise = 24;
