//! Session tests: Unicode, composition event orders and stale requests.

use super::{
    utf16_to_bytes, CursorRect, EnterKeyType, KeyboardType, PlatformSnapshot, TextComposition,
    TextInputEvent, TextInputSession, TextNavigation, TextSessionRequest,
};

fn request(field: u64, text: &str, selection: std::ops::Range<usize>) -> TextSessionRequest {
    TextSessionRequest {
        field,
        text: text.to_owned(),
        selection,
        cursor: CursorRect {
            x: 10.0,
            y: 20.0,
            width: 2.0,
            height: 20.0,
        },
        field_rect: None,
        multiline: true,
        keyboard: KeyboardType::Text,
        enter: EnterKeyType::Send,
    }
}

fn snapshot(value: &str, start: usize, end: usize, composing: bool) -> PlatformSnapshot {
    PlatformSnapshot {
        value: value.to_owned(),
        selection: start..end,
        composing,
    }
}

fn snapshot_bytes(
    value: &str,
    selection: std::ops::Range<usize>,
    composing: bool,
) -> PlatformSnapshot {
    PlatformSnapshot {
        value: value.to_owned(),
        selection,
        composing,
    }
}

#[test]
fn a_typed_multibyte_character_replaces_an_empty_range_at_the_caret() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(7, "casa", 4..4)));
    session.platform_snapshot(snapshot("casañ", 6, 6, false));
    assert_eq!(
        session.drain_events(),
        vec![TextInputEvent::Replace {
            field: 7,
            range: 4..4,
            text: "ñ".into(),
            selection: 6..6,
        }]
    );
    assert_eq!(session.document_text(), "casañ");
}

#[test]
fn composed_emoji_and_combining_accents_are_never_split() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(1, "👩‍👩‍👧‍👦e\u{0301}", 0..0)));
    let emoji = "👩‍👩‍👧‍👦".len();
    let accent = "e\u{0301}".len();
    session.platform_snapshot(snapshot("ñ👩‍👩‍👧‍👦e\u{0301}", "ñ".len(), "ñ".len(), false));
    let events = session.drain_events();
    assert_eq!(events.len(), 1);
    let TextInputEvent::Replace {
        range,
        text,
        selection,
        ..
    } = &events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(range, &(0..0));
    assert_eq!(text, "ñ");
    assert_eq!(selection, &("ñ".len().."ñ".len()));
    assert_eq!(session.document_text().len(), "ñ".len() + emoji + accent);
}

#[test]
fn reverse_selection_snapshots_keep_the_resulting_document_intact() {
    let mut session = TextInputSession::new();
    let text = "ñandú 👩‍👩‍👧‍👦";
    session.set_request(Some(request(2, text, text.len()..text.len())));
    // Delete the emoji from its end with a backwards selection in the DOM.
    let without = "ñandú ";
    session.platform_snapshot(snapshot_bytes(without, 0..without.len(), false));
    let events = session.drain_events();
    let TextInputEvent::Replace {
        range,
        text,
        selection,
        ..
    } = &events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(&without[..range.start], "ñandú ");
    assert_eq!(text, "");
    assert_eq!(selection, &(0..without.len()));
    assert_eq!(session.document_text(), without);
}

#[test]
fn composition_is_reported_underlined_and_commits_once_in_chromium_order() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(3, "ab", 2..2)));
    // compositionstart (empty), compositionupdate("n"), compositionupdate("ñ")
    session.platform_snapshot(snapshot("abn", 3, 3, true));
    assert_eq!(
        session.composition(),
        Some(&TextComposition {
            field: 3,
            range: 2..2,
            text: "n".into(),
        })
    );
    session.platform_snapshot(snapshot("abñ", 4, 4, true));
    assert_eq!(session.composition().map(|c| c.text.as_str()), Some("ñ"));
    assert!(
        session.drain_events().is_empty(),
        "composition does not commit"
    );
    // compositionend sets composing=false; a following input with the same value.
    session.platform_snapshot(snapshot("abñ", 4, 4, false));
    session.platform_snapshot(snapshot("abñ", 4, 4, false));
    assert_eq!(session.composition(), None);
    let events = session.drain_events();
    assert_eq!(
        events,
        vec![TextInputEvent::Replace {
            field: 3,
            range: 2..2,
            text: "ñ".into(),
            selection: 4..4,
        }],
        "exactly one commit, no duplicate letter"
    );
    assert_eq!(session.document_text(), "abñ");
}

#[test]
fn android_enter_with_key_code_229_is_driven_by_snapshots_and_submit() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(4, "hola", 4..4)));
    // Android order: keydown 229 -> compositionstart -> compositionupdate(" ")
    // -> input -> compositionend -> input; keydown never reaches the session.
    session.platform_snapshot(snapshot("hola ", 5, 5, true));
    assert_eq!(session.composition().map(|c| c.text.as_str()), Some(" "));
    session.platform_snapshot(snapshot("hola ", 5, 5, false));
    assert_eq!(
        session.drain_events(),
        vec![TextInputEvent::Replace {
            field: 4,
            range: 4..4,
            text: " ".into(),
            selection: 5..5,
        }]
    );
    // Enter arrives as insertLineBreak/paragraph handled by the bridge.
    session.platform_submit();
    assert_eq!(
        session.drain_events(),
        vec![TextInputEvent::Submit { field: 4 }]
    );
    assert_eq!(session.document_text(), "hola ");
}

#[test]
fn dictation_autocorrect_word_delete_and_paste_are_single_replacements() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(5, "hola mundo", 5..11)));
    // Autocorrect replaces "mundo" with "mundo." and places the caret at the end.
    session.platform_snapshot(snapshot("hola mundo.", 11, 11, false));
    let event = session.drain_events().pop().unwrap();
    let TextInputEvent::Replace {
        range,
        text,
        selection,
        ..
    } = event
    else {
        panic!("{event:?}");
    };
    assert_eq!(range, 10..10);
    assert_eq!(text, ".");
    assert_eq!(selection, 11..11);

    // Delete word backwards: from "hola mundo." to "hola ".
    session.set_request(Some(request(5, "hola mundo.", 11..11)));
    session.platform_snapshot(snapshot("hola ", 5, 5, false));
    let TextInputEvent::Replace {
        range,
        text,
        selection,
        ..
    } = session.drain_events().pop().unwrap()
    else {
        panic!("expected replace");
    };
    assert_eq!(range, 5..11);
    assert_eq!(text, "");
    assert_eq!(selection, 5..5);

    // Paste over a selection.
    session.set_request(Some(request(5, "hola ", 0..5)));
    session.platform_snapshot(snapshot("adiós ", 7, 7, false));
    let TextInputEvent::Replace {
        range,
        text,
        selection,
        ..
    } = session.drain_events().pop().unwrap()
    else {
        panic!("expected replace");
    };
    assert_eq!((range, text.as_str(), selection), (0..4, "adiós", 7..7));
    assert_eq!(session.document_text(), "adiós ");
}

#[test]
fn swipe_typing_and_selection_moves_do_not_replay_old_letters() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(6, "", 0..0)));
    for word in ["H", "Ho", "Hol", "Hola"] {
        session.platform_snapshot(snapshot(word, word.len(), word.len(), false));
        // The application has not applied the edit yet: the next frame still
        // sends the previous text. It must not roll the document back.
        session.set_request(Some(request(6, "", 0..0)));
    }
    let events = session.drain_events();
    let text: String = events
        .iter()
        .map(|event| match event {
            TextInputEvent::Replace { text, .. } => text.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(text, "Hola");
    assert_eq!(session.document_text(), "Hola");
    // Now the application acknowledges the final state.
    session.set_request(Some(request(6, "Hola", 4..4)));
    assert_eq!(session.document_text(), "Hola");
    // Moving the caret with the native arrows reports selection only.
    session.platform_snapshot(snapshot("Hola", 1, 1, false));
    assert_eq!(
        session.drain_events(),
        vec![TextInputEvent::Selection {
            field: 6,
            selection: 1..1,
        }]
    );
}

#[test]
fn a_programmatic_reset_replaces_the_platform_value() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(8, "hola", 4..4)));
    session.platform_snapshot(snapshot("hola!", 5, 5, false));
    assert_eq!(session.drain_events().len(), 1);
    // The app acknowledges and then sends the message: it clears the field.
    session.set_request(Some(request(8, "hola!", 5..5)));
    session.set_request(Some(request(8, "", 0..0)));
    assert_eq!(session.document_text(), "");
    assert!(session.dom_dirty());
    assert!(session.drain_events().is_empty());
    session.platform_snapshot(snapshot("", 0, 0, false));
    assert!(session.drain_events().is_empty());
}

#[test]
fn switching_field_resets_state_and_asks_for_focus() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(9, "uno", 3..3)));
    assert!(session.take_focus_request());
    session.platform_snapshot(snapshot("uno!", 4, 4, false));
    let _ = session.drain_events();
    session.set_request(Some(request(10, "dos", 0..0)));
    assert_eq!(session.document_text(), "dos");
    assert_eq!(session.composition(), None);
    assert!(session.take_focus_request());
    assert!(session.dom_dirty());
}

#[test]
fn utf16_offsets_map_to_utf8_bytes_without_splitting_surrogates() {
    let text = "a👩‍👩‍👧‍👦ñ";
    let emoji_units = "👩‍👩‍👧‍👦".encode_utf16().count();
    let text_units = text.encode_utf16().count();
    assert_eq!(utf16_to_bytes(text, 1, 1 + emoji_units), 1..1 + "👩‍👩‍👧‍👦".len());
    assert_eq!(utf16_to_bytes(text, 0, text_units), 0..text.len());
    // Inside a surrogate pair rounds down to the character boundary.
    assert_eq!(utf16_to_bytes(text, 2, 2), 1..1);
    assert_eq!(utf16_to_bytes(text, 2, 3), 1..5);
}

#[test]
fn desktop_ime_composition_uses_the_same_interface() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(11, "ab", 1..2)));
    session.native_compose("に");
    assert_eq!(
        session.composition(),
        Some(&TextComposition {
            field: 11,
            range: 1..2,
            text: "に".into(),
        })
    );
    session.native_commit("に");
    assert_eq!(
        session.drain_events(),
        vec![TextInputEvent::Replace {
            field: 11,
            range: 1..2,
            text: "に".into(),
            selection: 4..4,
        }]
    );
    assert_eq!(session.document_text(), "aに");
    session.set_request(Some(request(11, "aに", 4..4)));
    session.native_compose("x");
    session.native_cancel();
    assert_eq!(session.composition(), None);
}

#[test]
fn visual_viewport_height_is_published() {
    let mut session = TextInputSession::new();
    session.set_viewport(420.0, 12.0);
    assert_eq!(session.visible_height(), Some(420.0));
    assert_eq!(session.viewport_offset_top(), 12.0);
    session.set_viewport(f32::NAN, 0.0);
    assert_eq!(session.visible_height(), Some(420.0));
}

#[test]
fn lagging_app_requests_never_roll_back_document_or_selection() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(12, "", 0..0)));
    let mut produced = String::new();
    let mut lagging = vec![String::new()];
    for index in 0..200 {
        let ch = char::from(b'a' + (index % 26) as u8);
        produced.push(ch);
        let len = produced.len();
        session.platform_snapshot(snapshot(&produced, len, len, false));
        // The application responds two frames late with an old whole text and caret.
        let stale = &lagging[lagging
            .len()
            .saturating_sub(2)
            .min(index.min(lagging.len() - 1))];
        let stale_len = stale.len();
        session.set_request(Some(request(12, stale, stale_len..stale_len)));
        lagging.push(produced.clone());
    }
    assert_eq!(session.document_text(), produced);
    assert_eq!(session.document_selection(), 200..200);
}

#[test]
fn stale_requests_do_not_break_an_ongoing_composition() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(13, "", 0..0)));
    let mut typed = String::new();
    for ch in "hola".chars() {
        typed.push(ch);
        let len = typed.len();
        session.platform_snapshot(snapshot(&typed, len, len, false));
    }
    session.platform_snapshot(snapshot("holan", 5, 5, true));
    assert_eq!(session.composition().map(|c| c.text.as_str()), Some("n"));
    session.set_request(Some(request(13, "hol", 3..3)));
    assert_eq!(session.composition().map(|c| c.text.as_str()), Some("n"));
    session.set_request(Some(request(13, "hola", 0..0)));
    assert_eq!(session.composition().map(|c| c.text.as_str()), Some("n"));
    assert_eq!(session.document_selection(), 4..4);
    session.platform_snapshot(snapshot("holañ", 6, 6, false));
    assert_eq!(session.document_text(), "holañ");
    assert_eq!(session.document_selection(), 6..6);
    session.set_request(Some(request(13, "hola", 4..4)));
    assert_eq!(session.document_text(), "holañ");
    assert_eq!(session.document_selection(), 6..6);
}

#[test]
fn navigation_keys_are_delivered_as_events() {
    let mut session = TextInputSession::new();
    session.set_request(Some(request(14, "hola", 4..4)));
    let _ = session.take_focus_request();
    session.platform_navigate(TextNavigation::Home, false);
    session.platform_navigate(TextNavigation::Down, true);
    assert_eq!(
        session.drain_events(),
        vec![
            TextInputEvent::Navigate {
                field: 14,
                key: TextNavigation::Home,
                shift: false,
            },
            TextInputEvent::Navigate {
                field: 14,
                key: TextNavigation::Down,
                shift: true,
            },
        ]
    );
}
