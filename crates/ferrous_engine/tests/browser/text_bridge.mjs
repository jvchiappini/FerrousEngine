import {
  assert,
  browser,
  newPage,
  press,
  reset,
  state,
  sync,
  typeText,
} from "./harness.mjs";

const checks = [];
function check(name, fn) {
  checks.push({ name, fn });
}

check("hidden_control_ime_and_viewport", async () => {
  const { page, cdp } = await newPage({
    value: "hola",
    start: 4,
    end: 4,
    cursor: [120, 240, 2, 20],
  });
  let info = await page.evaluate(() => {
    const areas = document.querySelectorAll("textarea");
    const el = areas[0];
    const cs = getComputedStyle(el);
    return {
      count: areas.length,
      fontSize: parseFloat(cs.fontSize),
      position: cs.position,
      opacity: cs.opacity,
      left: el.style.left,
      top: el.style.top,
      focused: document.activeElement === el,
      viewport: window.__events.some((e) => e.type === "viewport"),
    };
  });
  assert(info.count === 1, "exactly one hidden text element");
  assert(info.fontSize >= 16, `font size >= 16px, got ${info.fontSize}`);
  assert(info.position === "fixed", `position fixed, got ${info.position}`);
  assert(info.opacity === "0", "invisible to the eye");
  assert(info.left === "120px" && info.top === "240px", "follows the caret rect");
  assert(info.focused, "focused when the session asks");
  assert(info.viewport, "visible viewport reported");

  await page.evaluate(() => window.scrollTo(0, 200));
  const scrollBefore = await page.evaluate(() => window.scrollY);
  await sync(page, { value: "hola", start: 4, end: 4, focus: true, cursor: [120, 240, 2, 20] });
  await page.waitForTimeout(30);
  const scrollAfter = await page.evaluate(() => window.scrollY);
  assert(scrollBefore === 200 && scrollAfter === 200, "focus never scrolls the page");

  await reset(page, { value: "hola", start: 4, end: 4 });
  await cdp.send("Input.imeSetComposition", {
    text: "n",
    selectionStart: 5,
    selectionEnd: 5,
  });
  await cdp.send("Input.insertText", { text: "ñ" });
  let s = await state(page);
  assert(s.value === "holañ", `IME composition commits once, got ${JSON.stringify(s.value)}`);
  assert(
    s.events.some((e) => e.type === "snapshot" && e.composing),
    "composition snapshots are marked composing",
  );
  assert(
    s.events.some((e) => e.type === "snapshot" && !e.composing && e.value === "holañ"),
    "commit snapshot carries the composed text",
  );

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "Unidentified", { code: "", vk: 229 });
  await cdp.send("Input.insertText", { text: " " });
  s = await state(page);
  assert(s.events.filter((e) => e.type === "submit").length === 0, "keyCode 229 is not Enter");
  assert(s.value === "hola ", `Android-like key/insert order keeps text, got ${JSON.stringify(s.value)}`);

  await reset(page, { value: "", start: 0, end: 0 });
  await typeText(cdp, "a");
  s = await state(page);
  const snapshots = s.events.filter((e) => e.type === "snapshot");
  assert(
    snapshots.length === 1 && snapshots[0].value === "a",
    `exactly one snapshot per physical key, got ${JSON.stringify(snapshots)}`,
  );

  await page.evaluate(() => window.__ferrousTextInput.sync(null));
  info = await page.evaluate(() => {
    const el = document.querySelector("textarea");
    return { display: getComputedStyle(el).display, focused: document.activeElement === el };
  });
  assert(info.display === "none" && !info.focused, "inactive hides and blurs");
});

check("multiline_content_only_enter_submits", async () => {
  const { page, cdp } = await newPage({ value: "uno\ndos", start: 7, end: 7 });
  await cdp.send("Input.insertText", { text: "\ntres\ncuatro" });
  let s = await state(page);
  assert(s.value === "uno\ndos\ntres\ncuatro", `pasted lines kept, got ${JSON.stringify(s.value)}`);
  assert(s.events.filter((e) => e.type === "submit").length === 0, "paste does not submit");
  assert(
    s.events.some((e) => e.type === "snapshot" && e.value === "uno\ndos\ntres\ncuatro"),
    "paste snapshot carries all lines",
  );

  await reset(page, { value: "linea\n", start: 6, end: 6 });
  await typeText(cdp, "a");
  s = await state(page);
  assert(s.value === "linea\na", `typing keeps existing newline, got ${JSON.stringify(s.value)}`);
  assert(s.events.filter((e) => e.type === "submit").length === 0, "typing with newline does not submit");

  await reset(page, { value: "hola", start: 4, end: 4 });
  await cdp.send("Input.insertText", { text: "\n" });
  s = await state(page);
  assert(s.value === "hola\n", `dictated/pasted newline is content, got ${JSON.stringify(s.value)}`);
  assert(s.events.filter((e) => e.type === "submit").length === 0, "inserted newline is not Enter");

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "Enter", { code: "Enter", vk: 13, text: "\r" });
  s = await state(page);
  assert(s.value === "hola", "Enter does not insert a newline on send");
  assert(s.events.filter((e) => e.type === "submit").length === 1, "keys.Submit dispatch");
});

check("shift_enter_inserts_line", async () => {
  const { page, cdp } = await newPage({ value: "hola", start: 4, end: 4 });
  await press(cdp, "Enter", { code: "Enter", vk: 13, modifiers: 8, text: "\r" });
  const s = await state(page);
  assert(s.value === "hola\n", `Shift+Enter inserts newline, got ${JSON.stringify(s.value)}`);
  assert(s.start === 5 && s.end === 5, "caret after newline");
  assert(s.events.filter((e) => e.type === "submit").length === 0, "Shift+Enter does not submit");
});

check("navigation_keys_and_no_wrap", async () => {
  const { page, cdp } = await newPage({ value: "", start: 0, end: 0 });
  await typeText(cdp, "abcdefghijklmnopqrstuvwxyz0123456789");
  let s = await state(page);
  assert(s.wrap === "off", `textarea wrap off, got ${s.wrap}`);
  assert(s.whiteSpace === "pre", `white-space pre, got ${s.whiteSpace}`);
  assert(
    s.scrollHeight <= s.lineHeight * 1.5,
    `single visual line, scrollHeight=${s.scrollHeight} lineHeight=${s.lineHeight}`,
  );
  const keys = [
    ["ArrowUp", "up", "ArrowUp", 38],
    ["ArrowDown", "down", "ArrowDown", 40],
    ["Home", "home", "Home", 36],
    ["End", "end", "End", 35],
    ["PageUp", "pageup", "PageUp", 33],
    ["PageDown", "pagedown", "PageDown", 34],
  ];
  for (const shift of [false, true]) {
    for (const [key, name, code, vk] of keys) {
      await page.evaluate(() => {
        window.__events.length = 0;
        const el = document.querySelector("textarea");
        el.setSelectionRange(10, 10);
      });
      await press(cdp, key, { code, vk, modifiers: shift ? 8 : 0 });
      s = await state(page);
      assert(
        s.start === 10 && s.end === 10,
        `${key}${shift ? "+Shift" : ""} not applied by browser, got ${s.start}..${s.end}`,
      );
      const nav = s.events.filter((e) => e.type === "navigate");
      assert(
        nav.length === 1 && nav[0].key === name && nav[0].shift === shift,
        `${key}${shift ? "+Shift" : ""} delivers navigate ${name}, got ${JSON.stringify(nav)}`,
      );
    }
  }
});

check("shortcuts_and_undo_redo", async () => {
  const { page, cdp } = await newPage({ value: "hola", start: 4, end: 4 });

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "Escape", { code: "Escape", vk: 27 });
  let s = await state(page);
  assert(s.events.some((e) => e.type === "cancel"), "Escape cancels the session");
  assert(
    s.canvasKeys.some((e) => e.type === "keydown" && e.key === "Escape"),
    "Escape reaches the canvas",
  );

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "Tab", { code: "Tab", vk: 9 });
  s = await state(page);
  assert(s.focused, "Tab does not move focus out of the hidden control");
  assert(
    s.canvasKeys.some((e) => e.type === "keydown" && e.key === "Tab"),
    "Tab reaches the canvas",
  );

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "k", { code: "KeyK", vk: 75, modifiers: 2 });
  s = await state(page);
  assert(
    s.canvasKeys.some((e) => e.type === "keydown" && e.key === "k" && e.ctrl),
    "Ctrl+K reaches the canvas",
  );
  assert(s.value === "hola", "Ctrl+K does not edit the field");

  await reset(page, { value: "hola", start: 4, end: 4 });
  await press(cdp, "k", { code: "KeyK", vk: 75, modifiers: 4 });
  s = await state(page);
  assert(
    s.canvasKeys.some((e) => e.type === "keydown" && e.key === "k" && e.meta),
    "Cmd+K reaches the canvas",
  );

  await reset(page, { value: "", start: 0, end: 0 });
  await typeText(cdp, "abc");
  await page.evaluate(() => {
    window.__events.length = 0;
    window.__canvasKeys.length = 0;
  });
  await press(cdp, "z", { code: "KeyZ", vk: 90, modifiers: 2 });
  s = await state(page);
  assert(s.canvasKeys.length === 0, "Ctrl+Z stays inside the field");
  assert(s.value !== "abc", `Ctrl+Z undoes text, got ${JSON.stringify(s.value)}`);
  assert(
    s.events.some((e) => e.type === "snapshot" && e.value === s.value && !e.composing),
    "undo snapshot reaches the app",
  );
  const undone = s.value;
  await press(cdp, "z", { code: "KeyZ", vk: 90, modifiers: 10 });
  s = await state(page);
  assert(s.canvasKeys.length === 0, "Ctrl+Shift+Z stays inside the field");
  assert(s.value === "abc" && undone !== "abc", `redo restores text, got ${JSON.stringify(s.value)}`);
  assert(
    s.events.some((e) => e.type === "snapshot" && e.value === "abc" && !e.composing),
    "redo snapshot reaches the app",
  );
});

check("gesture_reopen_only_on_field", async () => {
  const { page, cdp } = await newPage({
    value: "hola",
    start: 4,
    end: 4,
    bounds: [100, 200, 200, 50],
  });
  // Simulate the phone keyboard already dismissed.
  await page.evaluate(() => {
    document.querySelector("textarea").blur();
    window.__textareaFocus.length = 0;
  });
  const click = async (x, y) => {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mousePressed",
      x,
      y,
      button: "left",
      clickCount: 1,
    });
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      x,
      y,
      button: "left",
      clickCount: 1,
    });
    await page.waitForTimeout(30);
  };
  await click(10, 10);
  let s = await state(page);
  assert(!s.focused, "tapping the canvas does not reopen the closed keyboard");

  await click(150, 220);
  s = await state(page);
  assert(s.focused, "tapping the field focuses the control");

  await page.evaluate(() => {
    window.__textareaFocus.length = 0;
  });
  await click(150, 220);
  s = await state(page);
  assert(
    s.focusEvents.length === 0,
    `tapping an already focused field does not blink: ${JSON.stringify(s.focusEvents)}`,
  );

  await click(10, 10);
  s = await state(page);
  await page.evaluate(() => {
    window.__textareaFocus.length = 0;
  });
  await click(10, 10);
  s = await state(page);
  assert(
    !s.focusEvents.includes("focus"),
    `tapping the canvas never refocuses: ${JSON.stringify(s.focusEvents)}`,
  );
});

check("stale_app_requests_do_not_roll_back", async () => {
  const { page, cdp } = await newPage({ value: "", start: 0, end: 0 });
  await page.evaluate(() => {
    window.__queue = [];
    window.__app = { value: "", start: 0, end: 0 };
    window.__tick = () => {
      if (window.__queue.length > 2) {
        const item = window.__queue.shift();
        window.__app = { value: item.value, start: item.start, end: item.end };
        window.__ferrousTextInput.sync({
          active: true,
          field: 1,
          value: window.__app.value,
          start: window.__app.start,
          end: window.__app.end,
          cursor: [120, 240, 2, 20],
          multiline: true,
          keyboard: "text",
          enter: "send",
          focus: false,
          bounds: null,
        });
      }
    };
    window.__flush = () => {
      while (window.__queue.length > 0) {
        const item = window.__queue.shift();
        window.__app = { value: item.value, start: item.start, end: item.end };
        window.__ferrousTextInput.sync({
          active: true,
          field: 1,
          value: window.__app.value,
          start: window.__app.start,
          end: window.__app.end,
          cursor: [120, 240, 2, 20],
          multiline: true,
          keyboard: "text",
          enter: "send",
          focus: false,
          bounds: null,
        });
      }
    };
  });
  const letters = "abcdefghijklmnopqrstuvwxyz";
  for (let i = 0; i < 200; i += 1) {
    const before = await page.evaluate(() => window.__events.length);
    const ch = letters[i % letters.length];
    await press(cdp, ch, {
      code: `Key${ch.toUpperCase()}`,
      vk: ch.toUpperCase().charCodeAt(0),
      text: ch,
    });
    await page.evaluate((before) => {
      for (const event of window.__events.slice(before)) {
        if (event.type === "snapshot") window.__queue.push(event);
      }
      window.__tick();
    }, before);
  }
  await page.evaluate(() => window.__flush());
  const s = await state(page);
  const expected = letters.repeat(Math.ceil(200 / letters.length)).slice(0, 200);
  assert(s.value === expected, `all 200 letters survive stale syncs, got length ${s.value.length}`);
  assert(s.start === 200 && s.end === 200, `cursor stays at end, got ${s.start}..${s.end}`);
  assert(
    s.events.filter((e) => e.type === "snapshot").at(-1)?.value === expected,
    "final snapshot carries all 200 letters",
  );

  // Same race while an IME composition is in progress.
  await reset(page, { value: "hola", start: 4, end: 4 });
  await cdp.send("Input.imeSetComposition", {
    text: "n",
    selectionStart: 5,
    selectionEnd: 5,
  });
  await sync(page, { value: "hola", start: 4, end: 4 });
  await cdp.send("Input.insertText", { text: "ñ" });
  await sync(page, { value: "hola", start: 4, end: 4 });
  await sync(page, { value: "hola", start: 4, end: 4 });
  const composed = await state(page);
  assert(
    composed.value === "holañ",
    `composition survives stale syncs, got ${JSON.stringify(composed.value)}`,
  );
  assert(composed.start === 5 && composed.end === 5, "composition caret is preserved");
  assert(
    composed.events.filter((e) => e.type === "snapshot").at(-1)?.value === "holañ",
    "composition snapshot carries composed text",
  );
});

check("dead_key_accent_single_letter", async () => {
  const { page, cdp } = await newPage({ value: "", start: 0, end: 0 });
  await cdp.send("Input.imeSetComposition", {
    text: "´",
    selectionStart: 1,
    selectionEnd: 1,
  });
  await press(cdp, "a", { code: "KeyA", vk: 65, text: "á" });
  const s = await state(page);
  assert(s.value === "á", `dead key + a yields one accented letter, got ${JSON.stringify(s.value)}`);
  assert(s.start === 1 && s.end === 1, `caret after the accented letter, got ${s.start}..${s.end}`);
  const commit = s.events.filter((e) => e.type === "snapshot" && !e.composing);
  assert(
    commit.length === 1 && commit[0].value === "á",
    `one committed snapshot, got ${JSON.stringify(commit)}`,
  );
});

const only = process.argv[2];
const failures = [];
for (const entry of checks) {
  if (only && entry.name !== only) continue;
  try {
    await entry.fn();
    console.log(`ok - ${entry.name}`);
  } catch (error) {
    failures.push({ name: entry.name, error: error.message });
    console.log(`not ok - ${entry.name}: ${error.message}`);
  }
}
if (failures.length > 0) {
  console.log(JSON.stringify({ ok: false, failures }, null, 2));
  await browser.close();
  process.exit(1);
}
console.log(
  JSON.stringify({
    ok: true,
    chromium: await browser.version(),
    checks: checks.map((entry) => entry.name),
  }),
);
await browser.close();
