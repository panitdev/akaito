import { useEffect, useRef, useState } from "react";
import data from "./brand/wordmark.json";

// The logo, written once by a pen when the sign-in screen opens. For every
// stroke, brand/wordmark.json holds the line the pen follows and how far the
// ink has come on each frame. `seconds` there sets how long the whole takes.
// The Android and desktop apps paint the same file.

type Line = {
  x: number[];
  y: number[];
  /** How far the ink reaches to either side of the line. */
  right: number[];
  left: number[];
  /** Distance from the start of the line. */
  at: number[];
  /** Unit vector to the right of the line. */
  nx: number[];
  ny: number[];
};

function line(x: number[], y: number[], right: number[], left: number[]): Line {
  let distance = 0;
  const at: number[] = [];
  const nx: number[] = [];
  const ny: number[] = [];
  for (let i = 0; i < x.length; i++) {
    if (i) distance += Math.hypot(x[i] - x[i - 1], y[i] - y[i - 1]);
    at.push(distance);
    const a = Math.max(0, i - 2);
    const b = Math.min(x.length - 1, i + 2);
    const length = Math.hypot(x[b] - x[a], y[b] - y[a]) || 1;
    nx.push((y[a] - y[b]) / length);
    ny.push((x[b] - x[a]) / length);
  }
  return { x, y, right, left, at, nx, ny };
}

/** Lengths are stored as differences, in twentieths. */
function lengths(steps: number[]) {
  let value = 0;
  return steps.map((step) => (value += step) / 20);
}

function stroke(source: { start: number; path: number[][]; ends: number[][] }) {
  const [x, y, right, left] = source.path.map(lengths);
  return {
    start: source.start,
    line: line(x, y, right, left),
    ends: source.ends.map(lengths),
  };
}

function clamp(value: number, low: number, high: number) {
  return Math.min(Math.max(value, low), high);
}

/** A table's value at a frame that may lie between two entries. */
function sample(table: number[], frame: number) {
  const i = clamp(Math.floor(frame), 0, table.length - 1);
  const next = table[Math.min(i + 1, table.length - 1)];
  return table[i] + (next - table[i]) * clamp(frame - i, 0, 1);
}

/** Half the width of a round nib, at a distance from its end. */
function nib(distance: number, length: number) {
  if (distance >= length) return 1;
  if (distance <= 0) return 0;
  const u = distance / length;
  return Math.sqrt(u * (2 - u));
}

/** Outlines the ink from `tail` to `tip`, whose nibs have the given lengths. */
function ink(
  path: Path2D,
  { x, y, right, left, at, nx, ny }: Line,
  [tail, tip, tailNib, tipNib]: number[],
) {
  const from = Math.max(tail, 0);
  const to = Math.min(tip, at[at.length - 1]);
  if (to - from < 0.05) return;

  // The nibs curve faster than the line's own points can follow.
  const end = Math.min(4, (to - from) / 2);
  const near = Array.from({ length: 9 }, (_, k) => end * (k / 8) ** 2);
  const stops = [
    ...(tail > 0 ? near.map((d) => from + d) : [from]),
    ...at.filter((d) => d > from + (tail > 0 ? end : 0) && d < to - end),
    ...near.map((d) => to - d).reverse(),
  ];

  let i = 0;
  const edges: [number, number][][] = [[], []];
  for (const stop of stops) {
    while (i < at.length - 2 && at[i + 1] < stop) i++;
    const u = clamp((stop - at[i]) / (at[i + 1] - at[i]), 0, 1);
    const mix = (table: number[]) => table[i] + (table[i + 1] - table[i]) * u;
    const width = nib(tip - stop, tipNib) * nib(stop - tail, tailNib);
    const across = [mix(nx), mix(ny)];
    const reach = [mix(right) * width, -mix(left) * width];
    edges.forEach((edge, side) => {
      const px = mix(x) + across[0] * reach[side];
      const py = mix(y) + across[1] * reach[side];
      const last = edge.at(-1);
      // Inside a tight bend the edge would fold back. Hold it there until the
      // pen has moved past.
      const folds =
        last && (px - last[0]) * across[1] < (py - last[1]) * across[0];
      edge.push(folds ? last : [px, py]);
    });
  }
  polygon(path, [...edges[0], ...edges[1].reverse()]);
}

function polygon(path: Path2D, points: number[][]) {
  points.forEach(([x, y], i) => (i ? path.lineTo(x, y) : path.moveTo(x, y)));
  path.closePath();
}

const strokes = data.strokes.map((source) => ({
  ...stroke(source),
  fills: source.fills,
  /** The outline, once the pen has moved on. */
  written: undefined as Path2D | undefined,
}));
const thread = { ...stroke(data.thread), wave: data.thread.wave };

/** The red crossbar is pulled across like a thread and comes to rest late. */
function pulled(frame: number): Line {
  const { x, y, right, left, at, nx, ny } = thread.line;
  const wave = sample(thread.wave, frame);
  const offset = at.map((distance) => {
    const u = distance / at[at.length - 1];
    return wave * u * Math.sin(5.2 * u - (3.4 * (frame + 1)) / data.fps);
  });
  return line(
    x.map((value, i) => value + nx[i] * offset[i]),
    y.map((value, i) => value + ny[i] * offset[i]),
    right,
    left,
  );
}

type Colors = { ink: string; thread: string };

function paint(context: CanvasRenderingContext2D, frame: number, c: Colors) {
  context.fillStyle = c.ink;
  for (const stroke of strokes) {
    const { start, line, ends, fills } = stroke;
    if (frame < start) continue;
    let path = stroke.written;
    if (!path) {
      path = new Path2D();
      ink(
        path,
        line,
        ends.map((table) => sample(table, frame - start)),
      );
      if (frame - start >= ends[0].length - 1) stroke.written = path;
    }
    context.fill(path);
    // Corners of the drawn logo that no nib can reach.
    for (const fill of fills) {
      if (frame < fill.start) continue;
      const corner = new Path2D();
      polygon(corner, fill.points);
      context.fill(corner);
    }
  }
  if (frame >= data.dot.start) {
    const [x, y] = data.dot.center;
    const scale = sample(data.dot.scale, frame - data.dot.start);
    context.save();
    context.translate(x, y);
    context.scale(scale, scale);
    context.translate(-x, -y);
    context.fill(new Path2D(data.dot.path), "evenodd");
    context.restore();
  }
  const pull = frame - thread.start;
  if (pull >= 0) {
    const path = new Path2D();
    ink(
      path,
      pulled(pull),
      thread.ends.map((table) => sample(table, pull)),
    );
    context.fillStyle = c.thread;
    context.fill(path);
  }
}

const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

export function Wordmark() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const logo = useRef<SVGSVGElement>(null);
  const [writing, setWriting] = useState(() => !reducedMotion.matches);

  useEffect(() => {
    const surface = canvas.current;
    const context = surface?.getContext("2d");
    const drawing = logo.current;
    if (!surface || !context || !drawing) return;
    const colors = Array.from(drawing.children, (path) =>
      getComputedStyle(path),
    );
    const [left, top, width, height] = data.box;
    let last: number | undefined;
    let frame = 0;
    const step = (now: number) => {
      // After a pause the pen goes on from where it was.
      if (last !== undefined)
        frame +=
          (Math.min(now - last, 100) / 1000) * (data.frames / data.seconds);
      last = now;
      if (frame >= data.frames || reducedMotion.matches) {
        setWriting(false);
        return;
      }
      const scale = (surface.clientWidth * devicePixelRatio) / width;
      const pixels = Math.round(width * scale);
      if (surface.width !== pixels) {
        surface.width = pixels;
        surface.height = Math.round(height * scale);
      }
      context.setTransform(scale, 0, 0, scale, -left * scale, -top * scale);
      context.clearRect(left, top, width, height);
      paint(context, frame, { ink: colors[0].fill, thread: colors[1].fill });
      // End on the drawn logo itself.
      const settled =
        frame < data.finish.start
          ? 0
          : sample(data.finish.mix, frame - data.finish.start);
      surface.style.opacity = String(1 - settled);
      drawing.style.opacity = String(settled);
      request = requestAnimationFrame(step);
    };
    let request = requestAnimationFrame(step);
    return () => cancelAnimationFrame(request);
  }, []);

  return (
    <div className="wordmark">
      {writing && <canvas ref={canvas} aria-hidden="true" />}
      <svg
        ref={logo}
        role="img"
        aria-label="Akaito"
        viewBox={data.box.join(" ")}
        style={writing ? { opacity: 0 } : undefined}
      >
        <path className="ink" fillRule="evenodd" d={data.art.ink} />
        <path className="thread" fillRule="evenodd" d={data.art.thread} />
      </svg>
    </div>
  );
}
