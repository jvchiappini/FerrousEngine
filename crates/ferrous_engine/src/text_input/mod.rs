//! A window's text-editing session.
//!
//! The application publishes one [`TextSessionRequest`] per frame (or `None`)
//! describing the field that owns the text keyboard: its text, selection,
//! caret rectangle on screen, line mode, keyboard kind and Enter key. The
//! platform backend (the hidden browser text element on the web, or IME events
//! on desktop) syncs with that session; the session reports user edits as
//! minimal replacements plus the current composition range.
//!
//! It owns no input routing and no widget state: it only converts platform
//! snapshots into edits the application applies to its own buffer. A platform
//! snapshot is the whole text value and selection produced by the native
//! control; comparing it with the last committed document yields exactly one
//! `Replace` (or a selection-only change), which is what makes dictation,
//! autocorrection, word deletion, paste, swipe typing and Android's 229 key
//! event order behave without dropped or duplicated letters.
//!
//! The module is platform-neutral so the same state machine is tested on the
//! host and drives the browser bridge. The DOM element itself lives in
//! [`bridge`], compiled only for `wasm32`.

use std::collections::VecDeque;
use std::ops::Range;

#[cfg(target_arch = "wasm32")]
pub mod bridge;

/// The kind of soft keyboard to request on the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardType {
    /// Ordinary prose.
    Text,
    /// Digits and one decimal separator.
    Decimal,
    /// A search field; the platform shows a search key.
    Search,
}

impl KeyboardType {
    /// The value for `<input type>`/`inputmode` attributes.
    #[must_use]
    pub const fn attribute(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Decimal => "decimal",
            Self::Search => "search",
        }
    }
}

/// What the platform Enter key should mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterKeyType {
    /// Send the content (`Enter`; `Shift+Enter` inserts a line in multiline fields).
    Send,
    /// Finish editing.
    Done,
    /// Go to a target (URLs, actions).
    Go,
    /// Run a search.
    Search,
    /// Insert a line break and never submit.
    Newline,
}

impl EnterKeyType {
    /// The `enterkeyhint` attribute value.
    #[must_use]
    pub const fn attribute(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Done => "done",
            Self::Go => "go",
            Self::Search => "search",
            Self::Newline => "enter",
        }
    }

    /// Whether Enter submits instead of inserting a newline.
    #[must_use]
    pub const fn submits(self) -> bool {
        !matches!(self, Self::Newline)
    }
}

/// A visual-line-dependent navigation key forwarded to the application.
///
/// The hidden browser control never wraps text and lets the application own
/// line layout, so these keys arrive as navigation events instead of moving
/// the native caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextNavigation {
    /// Move one visual line up.
    Up,
    /// Move one visual line down.
    Down,
    /// Move to the start of the visual line.
    Home,
    /// Move to the end of the visual line.
    End,
    /// Move one visible page up.
    PageUp,
    /// Move one visible page down.
    PageDown,
}

/// A rectangle in logical/CSS window pixels (top-left origin).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CursorRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width (at least one caret width in practice).
    pub width: f32,
    /// Height (one line height in practice).
    pub height: f32,
}

/// The application's description of the active field for this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSessionRequest {
    /// Stable field identity. Changing it resets the platform editing state.
    pub field: u64,
    /// The field's current text.
    pub text: String,
    /// Selection in UTF-8 bytes (`start..end`, empty for a caret).
    pub selection: Range<usize>,
    /// Caret rectangle in logical/CSS window pixels.
    pub cursor: CursorRect,
    /// Tappable field rectangle in logical/CSS pixels, when the host knows it.
    /// Browser gestures only refocus the control inside this rectangle.
    pub field_rect: Option<CursorRect>,
    /// Whether the field accepts line breaks.
    pub multiline: bool,
    /// The soft keyboard kind.
    pub keyboard: KeyboardType,
    /// What the Enter key does.
    pub enter: EnterKeyType,
}

/// A committed edit delivered to the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    /// Replace `range` of the old field text with `text`; the new caret or
    /// selection is `selection` (UTF-8 bytes in the resulting text).
    Replace {
        /// The field identity the edit belongs to.
        field: u64,
        /// Byte range in the text before the edit.
        range: Range<usize>,
        /// Inserted text.
        text: String,
        /// Selection after applying the edit.
        selection: Range<usize>,
    },
    /// Only the selection or caret moved.
    Selection {
        /// The field identity.
        field: u64,
        /// New selection in UTF-8 bytes.
        selection: Range<usize>,
    },
    /// Enter submitted the field.
    Submit {
        /// The field identity.
        field: u64,
    },
    /// A visual-line navigation key that the application must apply to its
    /// own text layout (the browser control is unwrapped).
    Navigate {
        /// The field identity.
        field: u64,
        /// Which navigation key was pressed.
        key: TextNavigation,
        /// Whether Shift was held (extend selection).
        shift: bool,
    },
    /// Escape or the platform cancelled editing.
    Cancel {
        /// The field identity.
        field: u64,
    },
}

/// The composition currently shown underlined by the platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextComposition {
    /// The field identity.
    pub field: u64,
    /// Byte range in the document the composition replaces when committed.
    pub range: Range<usize>,
    /// The composition text.
    pub text: String,
}

/// The whole value and selection a native control produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformSnapshot {
    /// The control's full text.
    pub value: String,
    /// Selection in UTF-8 bytes of `value`.
    pub selection: Range<usize>,
    /// Whether an IME composition is in progress.
    pub composing: bool,
}

/// Persistent state for one window's text editing session.
#[derive(Clone, Debug, Default)]
pub struct TextInputSession {
    active: Option<TextSessionRequest>,
    last_app_text: String,
    last_app_selection: Range<usize>,
    doc_text: String,
    doc_selection: Range<usize>,
    events: VecDeque<TextInputEvent>,
    composition: Option<TextComposition>,
    visible_height: Option<f32>,
    viewport_offset_top: f32,
    dom_dirty: bool,
    focus_pending: bool,
    /// App-visible states already superseded by platform edits. A request
    /// carrying one of them is a lagging frame, not a programmatic change.
    stale_states: VecDeque<(String, Range<usize>)>,
}

impl TextInputSession {
    /// Builds an idle session (no field being edited).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The active request, if any.
    #[must_use]
    pub fn request(&self) -> Option<&TextSessionRequest> {
        self.active.as_ref()
    }

    /// The current composition range, when an IME composition is in progress.
    #[must_use]
    pub fn composition(&self) -> Option<&TextComposition> {
        self.composition.as_ref()
    }

    /// The last height reported by the browser's `visualViewport`, in CSS px.
    #[must_use]
    pub fn visible_height(&self) -> Option<f32> {
        self.visible_height
    }

    /// The top offset of the visual viewport (panning while the keyboard is open).
    #[must_use]
    pub fn viewport_offset_top(&self) -> f32 {
        self.viewport_offset_top
    }

    /// The current document text as the platform sees it.
    #[must_use]
    pub fn document_text(&self) -> &str {
        &self.doc_text
    }

    /// The current platform selection in UTF-8 bytes of [`Self::document_text`].
    #[must_use]
    pub fn document_selection(&self) -> Range<usize> {
        self.doc_selection.clone()
    }

    /// Drains committed edits, in the order the platform produced them.
    pub fn drain_events(&mut self) -> Vec<TextInputEvent> {
        self.events.drain(..).collect()
    }

    /// The next committed edit, if any.
    pub fn next_event(&mut self) -> Option<TextInputEvent> {
        self.events.pop_front()
    }

    /// Whether the platform must resync its control from the request.
    #[must_use]
    pub fn dom_dirty(&self) -> bool {
        self.dom_dirty
    }

    /// Marks the platform control as synced.
    pub fn mark_dom_synced(&mut self) {
        self.dom_dirty = false;
    }

    /// Whether the platform must focus its control as soon as possible.
    #[must_use]
    pub fn focus_pending(&self) -> bool {
        self.focus_pending
    }

    /// Clears the pending focus request.
    pub fn take_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.focus_pending)
    }

    /// Requests focus on the next gesture or sync.
    pub fn request_focus(&mut self) {
        self.focus_pending = true;
        self.dom_dirty = true;
    }

    /// Publishes the field being edited this frame, or `None`.
    ///
    /// A request carrying a state already superseded by platform edits (an old
    /// text or caret from a lagging frame) does not roll back the session
    /// document or its selection, nor cancel an ongoing composition. Once the
    /// application applies the reported edits, its text and selection equal
    /// the session document and are acknowledged; then later programmatic
    /// changes are accepted again.
    pub fn set_request(&mut self, request: Option<TextSessionRequest>) {
        let Some(mut request) = request else {
            if let Some(previous) = self.active.take() {
                self.composition = None;
                self.stale_states.clear();
                self.events.push_back(TextInputEvent::Cancel {
                    field: previous.field,
                });
                self.dom_dirty = true;
            }
            return;
        };
        request.selection = clamp_selection(&request.text, request.selection);
        let switching = self
            .active
            .as_ref()
            .is_none_or(|active| active.field != request.field);
        if switching {
            if self.active.is_some() {
                self.composition = None;
            }
            self.doc_text = request.text.clone();
            self.doc_selection = request.selection.clone();
            self.last_app_text = request.text.clone();
            self.last_app_selection = request.selection.clone();
            self.composition = None;
            self.stale_states.clear();
            self.dom_dirty = true;
            self.focus_pending = true;
            self.active = Some(request);
            return;
        }
        if self.is_stale_request(&request) {
            self.last_app_text = request.text.clone();
            self.last_app_selection = request.selection.clone();
            let previous = self.active.replace(request.clone());
            self.mark_metadata_dirty(previous.as_ref(), &request);
            return;
        }
        if request.text == self.doc_text {
            if request.selection == self.doc_selection {
                self.stale_states.clear();
            } else if self.composition.is_none() {
                self.doc_selection = request.selection.clone();
                self.stale_states.clear();
                self.dom_dirty = true;
            }
        } else {
            self.doc_text = request.text.clone();
            self.doc_selection = request.selection.clone();
            self.composition = None;
            self.stale_states.clear();
            self.dom_dirty = true;
        }
        self.last_app_text = request.text.clone();
        self.last_app_selection = request.selection.clone();
        let previous = self.active.replace(request.clone());
        self.mark_metadata_dirty(previous.as_ref(), &request);
    }

    fn is_stale_request(&self, request: &TextSessionRequest) -> bool {
        if request.text == self.doc_text && request.selection == self.doc_selection {
            return false;
        }
        self.stale_states.iter().rev().any(|(text, selection)| {
            text == &request.text
                && (request.text != self.doc_text || selection == &request.selection)
        })
    }

    fn remember_doc_state(&mut self) {
        let current = (self.doc_text.clone(), self.doc_selection.clone());
        if self.stale_states.back() != Some(&current) {
            self.stale_states.push_back(current);
            if self.stale_states.len() > 512 {
                self.stale_states.pop_front();
            }
        }
    }

    fn mark_metadata_dirty(
        &mut self,
        previous: Option<&TextSessionRequest>,
        request: &TextSessionRequest,
    ) {
        let metadata_changed = previous.is_none_or(|previous| {
            previous.cursor != request.cursor
                || previous.multiline != request.multiline
                || previous.keyboard != request.keyboard
                || previous.enter != request.enter
                || previous.field_rect != request.field_rect
        });
        if metadata_changed {
            self.dom_dirty = true;
        }
    }

    /// Applies a whole-value snapshot from the platform control.
    pub fn platform_snapshot(&mut self, snapshot: PlatformSnapshot) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        let field = active.field;
        let multiline = active.multiline;
        let value = if multiline {
            snapshot.value
        } else {
            snapshot.value.replace(['\n', '\r'], "")
        };
        let selection = clamp_selection(&value, snapshot.selection);
        if snapshot.composing {
            let (range, text) = diff(&self.doc_text, &value);
            let next = if text.is_empty() && range.is_empty() {
                None
            } else {
                Some(TextComposition { field, range, text })
            };
            if self.composition != next {
                self.composition = next;
                self.dom_dirty = true;
            }
            return;
        }
        self.composition = None;
        if value == self.doc_text {
            if selection != self.doc_selection {
                self.remember_doc_state();
                self.doc_selection = selection.clone();
                self.events
                    .push_back(TextInputEvent::Selection { field, selection });
                self.dom_dirty = true;
            }
            return;
        }
        let (range, text) = diff(&self.doc_text, &value);
        self.remember_doc_state();
        self.doc_text = value;
        self.doc_selection = selection.clone();
        self.events.push_back(TextInputEvent::Replace {
            field,
            range,
            text,
            selection,
        });
        self.dom_dirty = true;
    }

    /// The platform pressed Enter in a way that submits the field.
    pub fn platform_submit(&mut self) {
        if let Some(active) = self.active.as_ref() {
            self.events.push_back(TextInputEvent::Submit {
                field: active.field,
            });
        }
    }

    /// The platform reported a visual-line navigation key.
    pub fn platform_navigate(&mut self, key: TextNavigation, shift: bool) {
        if let Some(active) = self.active.as_ref() {
            self.events.push_back(TextInputEvent::Navigate {
                field: active.field,
                key,
                shift,
            });
        }
    }

    /// The platform cancelled editing (Escape).
    pub fn platform_cancel(&mut self) {
        if let Some(active) = self.active.as_ref() {
            self.events.push_back(TextInputEvent::Cancel {
                field: active.field,
            });
        }
    }

    /// Reports the browser's visible viewport height and top offset, in CSS px.
    pub fn set_viewport(&mut self, height: f32, offset_top: f32) {
        if height.is_finite() && height > 0.0 {
            self.visible_height = Some(height);
        }
        if offset_top.is_finite() {
            self.viewport_offset_top = offset_top;
        }
    }

    /// Desktop IME: starts or updates a composition at the current selection.
    pub fn native_compose(&mut self, text: impl Into<String>) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        let field = active.field;
        let text = text.into();
        let range = self.doc_selection.clone();
        let next = if text.is_empty() && range.is_empty() {
            None
        } else {
            Some(TextComposition { field, range, text })
        };
        if self.composition != next {
            self.composition = next;
            self.dom_dirty = true;
        }
    }

    /// Desktop IME: commits `text` over the selection or active composition.
    pub fn native_commit(&mut self, text: impl Into<String>) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        let field = active.field;
        let text = text.into();
        let range = self.composition.as_ref().map_or_else(
            || self.doc_selection.clone(),
            |composition| composition.range.clone(),
        );
        let range = clamp_selection(&self.doc_text, range);
        self.composition = None;
        if text.is_empty() && range.is_empty() {
            return;
        }
        let mut next = String::with_capacity(self.doc_text.len() + text.len());
        next.push_str(&self.doc_text[..range.start]);
        next.push_str(&text);
        next.push_str(&self.doc_text[range.end..]);
        let caret = range.start + text.len();
        let selection = caret..caret;
        self.remember_doc_state();
        self.doc_text = next;
        self.doc_selection = selection.clone();
        self.events.push_back(TextInputEvent::Replace {
            field,
            range,
            text,
            selection,
        });
        self.dom_dirty = true;
    }

    /// Desktop IME: cancels the active composition.
    pub fn native_cancel(&mut self) {
        if self.composition.take().is_some() {
            self.dom_dirty = true;
        }
    }
}

/// Converts UTF-16 code-unit offsets (as browsers report them) into UTF-8 byte
/// offsets in `text`.
///
/// Offsets that fall inside a surrogate pair are rounded down to the character
/// boundary, so an invalid browser value can never split a character.
#[must_use]
pub fn utf16_to_bytes(text: &str, start: usize, end: usize) -> Range<usize> {
    let (start, end) = (start.min(end), start.max(end));
    let boundary = |target: usize| {
        let mut units = 0usize;
        for (byte, ch) in text.char_indices() {
            if units >= target {
                return byte;
            }
            units += ch.len_utf16();
            if units > target {
                return byte;
            }
        }
        text.len()
    };
    let first = boundary(start);
    let last = boundary(end);
    first..last
}

fn clamp_selection(text: &str, selection: Range<usize>) -> Range<usize> {
    let first = floor_char_boundary(text, selection.start.min(text.len()));
    let last = floor_char_boundary(text, selection.end.min(text.len()).max(first));
    first..last
}

fn floor_char_boundary(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// The minimal replacement that turns `old` into `new`, on character
/// boundaries.
fn diff(old: &str, new: &str) -> (Range<usize>, String) {
    let limit = old.len().min(new.len());
    let mut prefix = 0;
    while prefix < limit {
        let Some(left) = old[prefix..].chars().next() else {
            break;
        };
        let Some(right) = new[prefix..].chars().next() else {
            break;
        };
        if left != right {
            break;
        }
        prefix += left.len_utf8();
    }
    let old_rest = &old[prefix..];
    let new_rest = &new[prefix..];
    let mut suffix = 0;
    let mut left_chars = old_rest.chars().rev();
    let mut right_chars = new_rest.chars().rev();
    loop {
        let (Some(left), Some(right)) = (left_chars.next(), right_chars.next()) else {
            break;
        };
        if left != right {
            break;
        }
        suffix += left.len_utf8();
    }
    (
        prefix..old.len() - suffix,
        new[prefix..new.len() - suffix].to_owned(),
    )
}

#[cfg(test)]
mod tests;
