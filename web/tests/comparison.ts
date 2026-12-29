import { expect, type Page } from "@playwright/test";
import type { Screen } from "./scene";

export function referenceURL(screen: Screen) {
  const file = ["home", "issues", "issue", "inbox", "settings"].includes(screen)
    ? "web"
    : "layout";
  return new URL(
    `../../design/${file}.html#${screen === "issue" ? "BA-12" : screen}`,
    import.meta.url,
  ).href;
}

// Inspect the live document before taking screenshots. Disabling animations
// during capture would hide violations of the reduced-motion setting.
export async function inspectLayout(page: Page) {
  return page.evaluate(async () => {
    await document.fonts.ready;
    const failures = new Set<string>();
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches)
      failures.add("Reduced motion is not enabled");

    function describe(element: Element) {
      const rect = element.getBoundingClientRect();
      const label =
        element.getAttribute("aria-label") ||
        element.getAttribute("placeholder") ||
        element.getAttribute("title") ||
        element.textContent?.trim().replace(/\s+/g, " ").slice(0, 64);
      const name = element.localName + (element.id ? "#" + element.id : "");
      return `${name} "${label ?? ""}" at (${rect.x}, ${rect.y}) ${rect.width}×${rect.height}`;
    }

    const targets = [
      "button",
      "input:not([type=hidden])",
      "a[href]",
      "select",
      "textarea",
      "summary",
      '[contenteditable="true"]',
      '[role="button"]',
      '[role="link"]',
      '[role="combobox"]',
      '[role="option"]',
      '[role="menuitem"]',
      '[role="switch"]',
      '[role="checkbox"]',
      '[role="radio"]',
      '[role="tab"]',
    ].join(",");
    const small = innerWidth <= 820;
    const elements = [
      ...document.querySelectorAll("html, body, body *"),
    ].filter((element) =>
      element.checkVisibility({ visibilityProperty: true }),
    );
    for (const element of elements) {
      const style = getComputedStyle(element);
      // Tailwind screen-reader labels and Radix's native form mirror are
      // deliberately clipped. Still check the visible trigger and any
      // clipped control reachable by keyboard.
      if (
        style.position === "absolute" &&
        style.width === "1px" &&
        style.height === "1px" &&
        (style.clipPath === "inset(50%)" ||
          style.clip === "rect(0px, 0px, 0px, 0px)") &&
        ((!element.matches(targets) && !element.hasAttribute("tabindex")) ||
          element.matches('select[aria-hidden="true"][tabindex="-1"]'))
      )
        continue;
      if (
        element.clientWidth &&
        element.scrollWidth > element.clientWidth &&
        (element === document.documentElement ||
          element === document.body ||
          style.overflowX !== "visible") &&
        !(style.overflowX === "hidden" && style.textOverflow === "ellipsis")
      ) {
        failures.add(
          `Horizontal overflow ${element.scrollWidth} > ${element.clientWidth} on ${describe(element)}`,
        );
      }
      if (small && element.matches(targets)) {
        const rect = element.getBoundingClientRect();
        if (rect.width < 44 || rect.height < 44)
          failures.add("Touch target below 44×44 on " + describe(element));
      }
    }

    // Web Animations covers CSS animations, transitions and element.animate().
    // Frame samples also catch script-driven movement (e.g. Framer Motion).
    const previous = new Map<Element, string>();
    for (let frame = 0; frame < 3; frame++) {
      await new Promise(requestAnimationFrame);
      for (const animation of document.getAnimations()) {
        if (animation.playState !== "running" && !animation.pending) continue;
        const element =
          animation.effect instanceof KeyframeEffect && animation.effect.target;
        failures.add(
          "Active animation on " + (element ? describe(element) : "document"),
        );
      }
      for (const element of elements) {
        const style = getComputedStyle(element);
        const { x, y, width, height } = element.getBoundingClientRect();
        const sample = [
          x,
          y,
          width,
          height,
          style.transform,
          style.opacity,
          style.strokeDashoffset,
        ].join(",");
        if (previous.has(element) && previous.get(element) !== sample)
          failures.add("Motion across frames on " + describe(element));
        previous.set(element, sample);
      }
    }
    return [...failures];
  });
}

// The caller waits for screen-specific content first. Keep both images at
// their original resolution in addition to the quick, width-capped preview.
export async function compareLayout(page: Page, screen: Screen) {
  const viewport = page.viewportSize();
  const browser = page.context().browser();
  if (!viewport || !browser) throw new Error("Expected a browser viewport");
  const { width, height } = viewport;
  const { locale, scheme } = await page.evaluate(() => ({
    locale: navigator.language.split("-")[0],
    scheme: matchMedia("(prefers-color-scheme: dark)").matches
      ? ("dark" as const)
      : ("light" as const),
  }));
  const url = referenceURL(screen);
  const proof = page.url() === url;
  const name = `${screen}-${width}-${locale}-${scheme}`;
  const base = `../.akaito/runs/web-ux/${proof ? "proof-only/" : ""}${name}`;
  const paths = {
    reference: base + "-reference.png",
    actual: base + (proof ? "-duplicate.png" : "-app.png"),
    preview: base + "-side-by-side.png",
  };
  const failures = await inspectLayout(page);
  const actual = await page.screenshot({ path: paths.actual, scale: "css" });
  // A separate context keeps the app's mocks and session off the file URL.
  const reference = await browser.newPage({
    viewport,
    colorScheme: scheme,
    locale: "en-US",
    reducedMotion: "reduce",
  });
  try {
    await reference.goto(url);
    await reference.locator("main").waitFor();
    await reference.evaluate(() => document.fonts.ready);
    const layout = await reference.screenshot({
      path: paths.reference,
      scale: "css",
    });
    const half = Math.min(800, width);
    await reference.setViewportSize({
      width: half * 2,
      height: 28 + Math.ceil((half * height) / width),
    });
    await reference.setContent(`<!doctype html>
      <style>
        body { margin:0; display:grid; grid-template-columns:1fr 1fr; color:#fff; background:#292526; font:13px/28px system-ui; text-align:center }
        img { display:block; width:100%; min-width:0 }
      </style>
      <header>Design · ${screen} · ${width} px</header>
      <header>${proof ? "Reference copy · proof only" : "Akaito · " + locale} · ${scheme}</header>
      <img alt="Reference" src="data:image/png;base64,${layout.toString("base64")}">
      <img alt="Comparison" src="data:image/png;base64,${actual.toString("base64")}"> `);
    await reference.evaluate(() =>
      Promise.all([...document.images].map((image) => image.decode())),
    );
    await reference.screenshot({ path: paths.preview, scale: "css" });
  } finally {
    await reference.close();
  }
  expect.soft(failures, name + "\n" + failures.join("\n")).toEqual([]);
  return paths;
}
