// Measures the web preview. Usage: node capture.mjs <web dir with node_modules>
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const web = resolve(process.argv[2] ?? "web");
const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(join(web, "package.json"));
const { chromium } = require("@playwright/test");
const now = Date.parse("2026-12-30T14:00:00+09:00");
const port = 5197;

const button = (name) => (page) =>
  page.getByRole("button", { name }).first().click();
const scenes = {
  rooms: null,
  room: null,
  "room+fold": (page) => page.locator(".v-exchange > button").click(),
  "room+panel-closed": (page) => page.locator("[aria-pressed]").click(),
  "room+mention": (page) => page.locator("textarea").fill("Hi @"),
  "room+to": button(/^(To|받는 사람) /),
  "rooms+account": button(/^(Account|계정)/),
  "room-first": null,
  "room-offline": null,
  quick: null,
  issue: null,
  "issue+status": async (page) => {
    const fold = page.locator(".v-folded > button");
    if (await fold.count()) await fold.click();
    await page.getByRole("combobox").first().click();
  },
  "issue+confirm": button(/^(Start fresh|새로 시작)$/),
  "issue+properties": (page) => page.locator(".v-folded > button").click(),
  "issue-log": null,
  issues: null,
  "issues+by-room": button(/^(Room|대화방)$/),
};
const widths = [1440, 1000, 700];

function measure() {
  const canvas = document.createElement("canvas").getContext("2d", {
    willReadFrequently: true,
  });
  canvas.canvas.width = canvas.canvas.height = 1;
  const color = (value) => {
    canvas.clearRect(0, 0, 1, 1);
    canvas.fillStyle = value;
    canvas.fillRect(0, 0, 1, 1);
    return [...canvas.getImageData(0, 0, 1, 1).data];
  };
  const round = (value) => Math.round(value * 10) / 10;
  const seen = {};
  const out = [];
  const roots = document.querySelectorAll(
    ".v-frame, [data-slot='dropdown-menu-content'], [data-slot='select-content'], [data-slot='dialog-content']",
  );
  for (const root of roots)
    for (const node of [root, ...root.querySelectorAll("*")]) {
      if (!node.checkVisibility({ visibilityProperty: true })) continue;
      if (node.closest(".sr-only")) continue;
      const name =
        [...node.classList].find((c) => c.startsWith("v-")) ??
        node.dataset.slot ??
        (/^(H1|H2|H3|BUTTON|A|TEXTAREA|INPUT|PRE|TIME|DT|DD)$/.test(
          node.tagName,
        )
          ? node.tagName.toLowerCase()
          : node.tagName === "svg"
            ? "icon"
            : null);
      if (!name) continue;
      const box = node.getBoundingClientRect();
      if (!box.width || !box.height) continue;
      const style = getComputedStyle(node);
      const own = [...node.childNodes].some(
        (child) => child.nodeType === 3 && child.data.trim(),
      );
      // What a scroll container hides is not part of the picture.
      let clip = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
      for (let up = node.parentElement; up; up = up.parentElement) {
        const s = getComputedStyle(up);
        if (s.overflowX === "visible" && s.overflowY === "visible") continue;
        const r = up.getBoundingClientRect();
        clip = {
          left: Math.max(clip.left, r.left),
          top: Math.max(clip.top, r.top),
          right: Math.min(clip.right, r.right),
          bottom: Math.min(clip.bottom, r.bottom),
        };
      }
      const shown =
        Math.min(box.right, clip.right) - Math.max(box.left, clip.left) > 1 &&
        Math.min(box.bottom, clip.bottom) - Math.max(box.top, clip.top) > 1;
      if (!shown) continue;
      const index = (seen[name] = (seen[name] ?? -1) + 1);
      const item = {
        key: `${name}[${index}]`,
        x: round(box.x),
        y: round(box.y),
        w: round(box.width),
        h: round(box.height),
      };
      const background = color(style.backgroundColor);
      if (background[3]) item.background = background;
      if (parseFloat(style.borderTopWidth) && style.borderTopStyle !== "none")
        item.border = [
          parseFloat(style.borderTopWidth),
          ...color(style.borderTopColor),
        ];
      if (parseFloat(style.borderTopLeftRadius))
        item.radius = [
          style.borderTopLeftRadius,
          style.borderTopRightRadius,
          style.borderBottomRightRadius,
          style.borderBottomLeftRadius,
        ].map((r) =>
          r.endsWith("%")
            ? round((parseFloat(r) / 100) * Math.min(box.width, box.height))
            : Math.min(
                parseFloat(r),
                round(Math.min(box.width, box.height) / 2),
              ),
        );
      if (node.tagName === "svg") item.color = color(style.color);
      if (own || /^(TEXTAREA|INPUT)$/.test(node.tagName)) {
        // Only what is drawn: no text for screen readers.
        const words = [];
        const rows = [];
        const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
        while (walk.nextNode()) {
          const { currentNode: text } = walk;
          if (text.parentElement.closest(".sr-only")) continue;
          words.push(text.data);
          const range = document.createRange();
          range.selectNodeContents(text);
          for (const r of range.getClientRects())
            if (r.width && !rows.some((y) => Math.abs(y - r.bottom) < 9))
              rows.push(r.bottom);
        }
        const typed = node.value || node.placeholder;
        Object.assign(item, {
          text: (typed || words.join("")).replace(/\s+/g, " ").trim(),
          color: color(style.color),
          size: parseFloat(style.fontSize),
          weight: Number(style.fontWeight),
          line: parseFloat(style.lineHeight),
          mono: style.fontFamily.includes("Mono"),
          lines: typed
            ? Math.round(
                (node.clientHeight -
                  parseFloat(style.paddingTop) -
                  parseFloat(style.paddingBottom)) /
                  parseFloat(style.lineHeight),
              )
            : rows.length,
        });
      }
      out.push(item);
    }
  return out;
}

const server = spawn(
  process.execPath,
  [
    join(web, "node_modules/vite/bin/vite.js"),
    "--port",
    String(port),
    "--strictPort",
  ],
  { cwd: web, stdio: "ignore" },
);
const base = `http://127.0.0.1:${port}`;
for (let i = 0; i < 100; i++) {
  if (
    await fetch(base + "/preview.html").then(
      (r) => r.ok,
      () => false,
    )
  )
    break;
  await new Promise((done) => setTimeout(done, 100));
}
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? "/usr/bin/chromium",
});
const result = {};
const problems = [];
try {
  mkdirSync(join(here, "shots"), { recursive: true });
  for (const lang of ["en", "ko"]) {
    const page = await browser.newPage();
    await page.goto(base + "/preview.html");
    const props = await page.evaluate(
      async ([lang, now]) =>
        JSON.stringify(
          (await import("/src/product/view/sample.ts")).sample(lang, now),
        ),
      [lang, now],
    );
    writeFileSync(
      join(here, `fixture.${lang}.json`),
      JSON.stringify({ now, ...JSON.parse(props) }, null, 1) + "\n",
    );
    await page.close();
  }
  const jobs = Object.entries(scenes).flatMap(([scene, act]) =>
    widths.flatMap((width) =>
      ["en", "ko"].flatMap((lang) =>
        ["light", "dark"].map((theme) => ({ scene, act, width, lang, theme })),
      ),
    ),
  );
  const work = async () => {
    for (let job; (job = jobs.shift());) {
      const { scene, act, width, lang, theme } = job;
      // The fold exists only below 1181 px, the panel button hides nothing new.
      if (scene === "issue+properties" && width > 1180) continue;
      const name = [scene, width, lang, theme].join("-");
      const context = await browser.newContext({
        locale: lang === "ko" ? "ko-KR" : "en-US",
        timezoneId: "Asia/Seoul",
        colorScheme: theme,
        reducedMotion: "reduce",
        viewport: { width, height: 900 },
      });
      const page = await context.newPage();
      page.setDefaultTimeout(8000);
      page.on("pageerror", (error) =>
        problems.push(name + ": " + error.message),
      );
      await page.clock.setFixedTime(now);
      await page.goto(`${base}/preview.html#${scene.split("+")[0]}`);
      await page.waitForSelector(".v-frame");
      await page.evaluate(() => document.fonts.ready);
      await page.waitForTimeout(250);
      if (act) {
        await act(page);
        await page.mouse.move(width / 2, 1);
        await page.waitForTimeout(350);
      }
      await page.addStyleTag({
        content:
          "*{animation:none!important;caret-color:transparent!important}",
      });
      result[name] = await page.evaluate(measure);
      await page.screenshot({ path: join(here, "shots", name + ".png") });
      await context.close();
    }
  };
  await Promise.all(Array.from({ length: 6 }, work));
  const { spring } = createRequire(require.resolve("framer-motion"))(
    "motion-dom",
  );
  const curve = spring({ keyframes: [0, 1], duration: 280, bounce: 0 });
  writeFileSync(
    join(here, "motion.json"),
    JSON.stringify(
      Array.from({ length: 281 }, (_, t) =>
        Number(curve.next(t).value.toFixed(5)),
      ),
    ) + "\n",
  );
  const names = Object.keys(result).sort();
  writeFileSync(
    join(here, "web.json"),
    "{\n" +
      names
        .map(
          (name) =>
            JSON.stringify(name) +
            ": [\n" +
            result[name].map((item) => JSON.stringify(item)).join(",\n") +
            "\n]",
        )
        .join(",\n") +
      "\n}\n",
  );
  console.log(
    `${names.length} scenes, ${names.reduce((n, k) => n + result[k].length, 0)} elements`,
  );
} finally {
  await browser.close();
  server.kill();
}
if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
