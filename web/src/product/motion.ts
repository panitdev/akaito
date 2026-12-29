import { animate, useReducedMotion } from "framer-motion";
import { useLayoutEffect, useRef, useState } from "react";

// Duration-based springs use the same curve for both ends of a reversal.
export const travel = { type: "spring", duration: 0.28, bounce: 0 } as const;
export const quick = { ...travel, duration: 0.14 };
export const still = { duration: 0 };
export const loaderDelay = 150;

export function usePane(issueId?: string) {
  const root = useRef<HTMLElement>(null);
  const reduce = useReducedMotion();
  const open = !!issueId;
  const [covered, setCovered] = useState(open);
  const [shown, setShown] = useState(issueId);
  const progress = useRef(Number(open));
  if (open && shown !== issueId) setShown(issueId);
  useLayoutEffect(() => {
    const main = root.current!;
    const pane = main.querySelector<HTMLElement>(".detail");
    const chat = main.querySelector<HTMLElement>(".home")!;
    const target = Number(open);
    if (!pane) return;
    const finish = () => {
      progress.current = target;
      chat.style.removeProperty("--shift");
      pane.style.transform = open ? "" : "translateX(100%)";
      setCovered(open);
      delete main.dataset.sliding;
      if (!open) setShown(undefined);
    };
    if (reduce || progress.current === target) {
      finish();
      return;
    }
    main.dataset.sliding = "";
    // Grid tracks have already changed. Measure once, then translate the
    // final layout around its center without resizing text during travel.
    const width = pane.getBoundingClientRect().width;
    const board = parseFloat(
      getComputedStyle(main).getPropertyValue("--board"),
    );
    const delta = matchMedia("(min-width:1181px)").matches
      ? (width - board) / 2
      : 0;
    function paint(value: number) {
      progress.current = value;
      pane!.style.transform = "translateX(" + width * (1 - value) + "px)";
      chat.style.setProperty("--shift", delta * (target - value) + "px");
    }
    paint(progress.current);
    const animation = animate(progress.current, target, {
      ...travel,
      onUpdate: paint,
      onComplete: finish,
    });
    return () => animation.stop();
  }, [open, reduce]);
  return { root, covered: open && covered, shown: issueId ?? shown };
}

// Only the row changing group should paint above the rows making space.
export function useMovingRow(status?: string) {
  const ref = useRef<HTMLAnchorElement>(null);
  const previous = useRef(status);
  useLayoutEffect(() => {
    const row = ref.current;
    if (!row || status === previous.current) return;
    previous.current = status;
    if (!status) return;
    row.style.zIndex = "1";
    const reset = () => {
      row.style.zIndex = "";
    };
    const timer = setTimeout(reset, travel.duration * 1000);
    return () => {
      clearTimeout(timer);
      reset();
    };
  }, [status]);
  return ref;
}

// Opens and closes a side pane beside `.v-main`. The columns change at once and
// both parts travel from where they were, so text wraps once, not every frame.
// The pane stays mounted until it has left.
export function useSide(open: boolean) {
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
    if (reduce || progress.current === target) return finish();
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
  return { root, mounted };
}
