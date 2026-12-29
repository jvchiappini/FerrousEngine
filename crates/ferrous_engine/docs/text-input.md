# Text-editing session (mobile keyboard and IME)

`ferrous_engine::text_input` is the window's only bridge to the operating
system text keyboard. The application owns the field content; each frame it
publishes one request (or `None`) through `AppContext::set_text_input`. The
engine keeps the platform control in sync and returns committed changes as
minimal replacements.

## What today's web path does

The web runner uses `winit` on a canvas. `winit` listens for `keydown`/`keyup`
on the canvas and derives `WindowEvent::KeyboardInput` text from the key
value; it has no hidden editable element, no `compositionstart/update/end`
listeners and no `visualViewport` awareness. A canvas does not summon the
phone keyboard, and accents, dictation, autocorrect and composing languages
never produce the expected text events. Physical keys work; mobile text
input does not.

## What the session adds

- `TextSessionRequest`: field id, text, byte selection, caret rectangle and
  optional tappable field rectangle in logical/CSS pixels, line mode,
  `KeyboardType` (`Text`, `Decimal`, `Search`) and `EnterKeyType` (`Send`,
  `Done`, `Go`, `Search`, `Newline`).
- `TextInputEvent::Replace { range, text, selection }`: minimal UTF-8 byte
  replacement in the application's buffer. Selection-only moves arrive as
  `Selection`; Enter as `Submit`; Escape as `Cancel`; visual-line keys as
  `Navigate { key, shift }` (`Up`, `Down`, `Home`, `End`, `PageUp`,
  `PageDown`).
- `TextInputSession::composition()`: the ongoing composition as a byte range
  and text, to paint underlined without committing it yet.
- `AppContext::visible_height()`: the browser `visualViewport` height in CSS
  pixels once the keyboard opens (the window height elsewhere).
- `AppContext::focus_text_input()`: synchronously focuses the hidden control
  during a pointer/touch handler (iOS requires focus inside the gesture).

## Web control

`ferrous_engine::text_input::bridge` (wasm32 only) installs one real
`<textarea>` with `position: fixed`, opacity 0, font size 16 px (no iOS zoom),
`inputmode`/`enterkeyhint` from the request, and a `visualViewport` listener.
It is invisible to the eye but not to the browser, never scrolls the page and
emits whole-value snapshots from composition and input events.

- The control does not wrap text (`wrap="off"`, `white-space: pre`). The
  browser cannot know the application's visual lines, so `ArrowUp`,
  `ArrowDown`, `Home`, `End`, `PageUp` and `PageDown` (with or without Shift)
  are prevented and delivered as `Navigate` events for the application to
  apply. Line breaks inserted by paste, dictation or already present are
  content; only the Enter key submits. Android's `keydown` with keyCode 229 is
  ignored, and `beforeinput` line breaks or an `input` that inserts exactly one
  newline at the caret in the right input type submit the field without
  removing content newlines. `Shift+Enter` in a multiline field inserts a line
  break. Physical typing goes through the same native control once (no doubled
  letters).
- Escape, Tab and Ctrl/Cmd+letter shortcuts that are not text-editing are
  forwarded to the canvas so the application sees the same keys as when the
  canvas has focus. Editing shortcuts (select all, copy, cut, paste, undo and
  redo) stay inside the control; undo/redo emit snapshots so the application
  text stays in sync.
- Pointer/touch gestures only refocus the control when the point is inside the
  request's `field_rect`; tapping the canvas never reopens a dismissed
  keyboard, and tapping an already focused field does not blur/refocus it.
- A lagging application request (an old text/caret the platform already
  superseded) is ignored both in the session and in the browser control, so
  fast typing or an ongoing composition is never rolled back or moved.
- Outside a session the canvas keyboard path is unchanged.

## Example for the chat composer

```rust
use ferrous_engine::text_input::{
    CursorRect, EnterKeyType, KeyboardType, TextInputEvent, TextSessionRequest,
};

fn update(&mut self, ctx: &mut AppContext<'_>) {
    // Apply platform edits to the composer buffer.
    for event in ctx.drain_text_input() {
        match event {
            TextInputEvent::Replace { range, text, selection, .. } => {
                self.draft.replace_range(range, &text);
                self.sel = selection;
            }
            TextInputEvent::Selection { selection, .. } => self.sel = selection,
            TextInputEvent::Navigate { key, shift, .. } => self.navigate(key, shift),
            TextInputEvent::Submit { .. } => self.send(),
            TextInputEvent::Cancel { .. } => self.focus = None,
        }
    }
    let cursor = self.caret_rect;
    ctx.set_text_input(self.focus.is_some().then(|| TextSessionRequest {
        field: 1,
        text: self.draft.clone(),
        selection: self.sel.clone(),
        cursor: CursorRect { x: cursor.x, y: cursor.y, width: 2.0, height: cursor.height },
        field_rect: Some(CursorRect { x: field.x, y: field.y, width: field.width, height: field.height }),
        multiline: true,
        keyboard: KeyboardType::Text,
        enter: EnterKeyType::Send,
    }));
}
```

For the first tap on a mobile browser, the host can also set the same request
and call `ctx.focus_text_input()` from `FerrousApp::on_window_event` while
handling the pointer/touch press, so the browser focus call stays inside the
user gesture.

## Native desktop

Desktop winit already delivers IME events (`Preedit`, `Commit`, `Disabled`).
The runner feeds them into the same `TextInputSession`
(`native_compose`, `native_commit`, `native_cancel`), so applications use the
same replacement and composition interface. Physical key handling keeps its
existing `InputState` path; no per-field soft-keyboard UI is added on desktop.

## Tests

- Host: `cargo test -p ferrous_engine text_input` covers multi-byte characters,
  composed emoji and combining accents, reverse selections, stale application
  requests, Chromium and Android composition event orders, dictation,
  autocorrect, paste, word deletion, swipe typing, Android 229 Enter and
  `visualViewport`.
- Browser: `crates/ferrous_engine/tests/browser/text_bridge.mjs` drives the bundled
  `bridge.js` in headless Chromium with real protocol input
  (`Input.dispatchKeyEvent`, `Input.insertText`, `Input.imeSetComposition`,
  `Input.dispatchMouseEvent`). It covers multiline paste/newlines, Shift+Enter,
  unwrapped navigation keys, canvas shortcuts and undo/redo sync, field-only
  gesture focus, 200 keystrokes with a two-frame-late app request (including
  mid-composition), dead-key accents and the `visualViewport` snapshot. Run it
  directly with `node crates/ferrous_engine/tests/browser/text_bridge.mjs` (or
  through the shared heavy lane:
  `npm --prefix /opt/softwaremaker/wt-ia-chat run heavy -- guimaker-texto -- node "$PWD/crates/ferrous_engine/tests/browser/text_bridge.mjs"`).
