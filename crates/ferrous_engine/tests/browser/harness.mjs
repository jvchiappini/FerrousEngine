import { createRequire } from "node:module";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const bridgePath =
  process.env.FERROUS_BRIDGE_PATH || resolve(here, "../../src/text_input/bridge.js");
const BRIDGE = readFileSync(bridgePath, "utf8");

function loadChromium() {
  for (const base of [import.meta.url, "/opt/softwaremaker/wt-ia-chat/package.json"]) {
    try {
      return createRequire(base)("playwright-core").chromium;
    } catch (_) {
      /* try next location */
    }
  }
  throw new Error("playwright-core not found");
}

function chromiumExecutable() {
  if (process.env.FERROUS_CHROMIUM && existsSync(process.env.FERROUS_CHROMIUM)) {
    return process.env.FERROUS_CHROMIUM;
  }
  const root = "/root/.cache/ms-playwright";
  if (!existsSync(root)) return undefined;
  for (const entry of readdirSync(root).sort().reverse()) {
    if (!entry.startsWith("chromium-")) continue;
    for (const rel of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const candidate = join(root, entry, rel);
      if (existsSync(candidate)) return candidate;
    }
  }
  return undefined;
}

export function assert(condition, message) {
  if (!condition) throw new Error(message);
}

const chromium = loadChromium();
const executablePath = chromiumExecutable();
export const browser = await chromium.launch({
  ...(executablePath ? { executablePath } : {}),
  headless: true,
  args: ["--no-sandbox"],
});

export async function newPage(options = {}) {
  const page = await browser.newPage({ viewport: { width: 390, height: 700 } });
  await page.setContent(`<!doctype html><html><body style="height:3000px">
<canvas id="canvas" width="390" height="700" tabindex="0"></canvas>
</body></html>`);
  await page.evaluate(BRIDGE);
  await page.evaluate(() => {
    window.__events = [];
    window.__canvasKeys = [];
    window.__textareaFocus = [];
    window.__ferrousTextInput.install((json) => window.__events.push(JSON.parse(json)));
    const canvas = document.getElementById("canvas");
    for (const type of ["keydown", "keyup"]) {
      canvas.addEventListener(type, (event) => {
        window.__canvasKeys.push({
          type,
          key: event.key,
          code: event.code,
          ctrl: event.ctrlKey,
          meta: event.metaKey,
          shift: event.shiftKey,
          prevented: event.defaultPrevented,
        });
      });
    }
    const element = document.querySelector("textarea");
    for (const type of ["focus", "blur"]) {
      element.addEventListener(type, () => window.__textareaFocus.push(type));
    }
  });
  const cdp = await page.context().newCDPSession(page);
  await sync(page, {
    value: "",
    start: 0,
    end: 0,
    multiline: true,
    enter: "send",
    focus: true,
    ...options,
  });
  return { page, cdp };
}

export async function sync(page, options) {
  await page.evaluate((options) => {
    window.__ferrousTextInput.sync({
      active: true,
      field: options.field ?? 1,
      value: options.value ?? "",
      start: options.start ?? 0,
      end: options.end ?? options.start ?? 0,
      cursor: [120, 240, 2, 20],
      multiline: options.multiline ?? true,
      keyboard: "text",
      enter: options.enter ?? "send",
      focus: options.focus ?? false,
      bounds: options.bounds ?? null,
    });
  }, options);
}

export async function reset(page, options) {
  const current = await page.evaluate(() => {
    const el = document.querySelector("textarea");
    return { value: el.value, start: el.selectionStart, end: el.selectionEnd };
  });
  await sync(page, {
    ...options,
    value: current.value,
    start: current.start,
    end: current.end,
    focus: false,
  });
  await page.evaluate(() => {
    window.__events.length = 0;
    window.__canvasKeys.length = 0;
    window.__textareaFocus.length = 0;
  });
  await sync(page, { ...options, focus: options.focus ?? true });
}

export async function press(cdp, key, spec = {}) {
  const modifiers = spec.modifiers ?? 0;
  const base = {
    key,
    code: spec.code ?? key,
    windowsVirtualKeyCode: spec.vk ?? 0,
    nativeVirtualKeyCode: spec.vk ?? 0,
    modifiers,
  };
  await cdp.send("Input.dispatchKeyEvent", {
    type: spec.text !== undefined ? "keyDown" : "rawKeyDown",
    ...base,
    ...(spec.text !== undefined ? { text: spec.text, unmodifiedText: spec.text } : {}),
  });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}

export async function typeText(cdp, text) {
  for (const ch of text) {
    const upper = ch.toUpperCase();
    const code = /[a-z]/i.test(ch) ? `Key${upper}` : /\d/.test(ch) ? `Digit${ch}` : "";
    await press(cdp, ch, {
      code,
      vk: ch.length === 1 ? upper.charCodeAt(0) : 0,
      text: ch,
    });
  }
}

export async function state(page) {
  return page.evaluate(() => {
    const el = document.querySelector("textarea");
    return {
      value: el.value,
      start: el.selectionStart,
      end: el.selectionEnd,
      events: window.__events.slice(),
      canvasKeys: window.__canvasKeys.slice(),
      focusEvents: window.__textareaFocus.slice(),
      focused: document.activeElement === el,
      wrap: el.getAttribute("wrap"),
      whiteSpace: getComputedStyle(el).whiteSpace,
      scrollHeight: el.scrollHeight,
      lineHeight: parseFloat(getComputedStyle(el).lineHeight),
    };
  });
}
