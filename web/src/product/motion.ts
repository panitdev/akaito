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
