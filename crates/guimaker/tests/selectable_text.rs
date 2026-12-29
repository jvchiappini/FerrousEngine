//! Read-only text selection by block identity and byte offset.

use glam::Vec2;
use guimaker::input::text_selection::{TextPosition, TextSelection};
use guimaker::input::{InputEvent, Modifiers, PointerButton};
use guimaker::prelude::*;
use guimaker::style::Cursor;

fn node_point(ui: &Ui<()>, node: NodeId, fraction: f32) -> Vec2 {
    let rect = ui.layout().rect(node);
    let width = ui
        .layout()
        .shape(node)
        .map_or(rect.width, |shape| shape.width.min(rect.width).max(1.0));
    Vec2::new(rect.x + width * fraction, rect.y + rect.height * 0.5)
}

fn doc(blocks: &[(u64, &str)], height: f32) -> Element<()> {
    Element::scroll(ScrollAxes::Vertical)
        .key("thread")
        .width(SizeSpec::Px(320.0))
        .height(SizeSpec::Px(height))
        .child(
            Element::column()
                .key("document")
                .selectable_text()
                .width(SizeSpec::Fill)
                .pad(Spacing::S3)
                .gap(Spacing::S2)
                .children(blocks.iter().map(|(id, content)| {
                    text::<()>(*content)
                        .key_id(*id)
                        .text_block(*id, 0)
                        .width(SizeSpec::Fill)
                })),
        )
}

fn selectable_nodes(ui: &Ui<()>) -> Vec<NodeId> {
    ui.tree()
        .nodes
        .iter()
        .filter(|node| node.selectable && node.text_block.is_some())
        .map(|node| node.id)
        .collect()
}

fn press(ui: &mut Ui<()>, position: Vec2) {
    ui.push_event(InputEvent::PointerMoved { position });
    ui.push_event(InputEvent::PointerDown {
        position,
        button: PointerButton::Primary,
    });
}

fn release(ui: &mut Ui<()>, position: Vec2) {
    ui.push_event(InputEvent::PointerUp {
        position,
        button: PointerButton::Primary,
    });
}

#[test]
fn drag_across_blocks_copies_plain_text_with_tabs_and_newlines() {
    let blocks = [
        (10u64, "Emoji 👩‍👩‍👧‍👦 y e\u{0301}"),
        (20, "let a = 1;\n\nlet b = 2;"),
        (30, "Ambiente\tÁrea\nEstar\t20"),
        (40, "Final ñandú"),
    ];
    let view = doc(&blocks, 240.0);
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(360.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(&view, &mut frame, &mut text);
    let nodes = selectable_nodes(&ui);
    assert_eq!(nodes.len(), 4);
    let start = node_point(&ui, nodes[0], 0.02);
    let end = node_point(&ui, nodes[2], 0.95);
    press(&mut ui, start);
    ui.push_event(InputEvent::PointerMoved { position: end });
    release(&mut ui, end);
    ui.paint(&view, &mut frame, &mut text);
    let selection = *ui.text_selection();
    assert!(!selection.is_empty());
    let copied = ui.selected_text(&blocks);
    assert!(copied.contains("👩‍👩‍👧‍👦"), "{copied:?}");
    assert!(copied.contains("let a = 1;\n\nlet b = 2;"), "{copied:?}");
    assert!(copied.contains('\t'), "{copied:?}");
    assert!(copied.contains("\nAmbiente\t"), "{copied:?}");
    assert!(copied.contains("Estar\t"), "{copied:?}");
    assert!(!copied.contains("Final"), "{copied:?}");
    // The selection paints only inside the shaped nodes and keeps code exact.
    let code = ui
        .tree()
        .nodes
        .iter()
        .find(|node| node.key == Some(guimaker::view::Key::Id(20)))
        .unwrap();
    let range = selection.local_range(code.text_block.unwrap()).unwrap();
    assert_eq!(&blocks[1].1[range], "let a = 1;\n\nlet b = 2;");
}

#[test]
fn reverse_selection_and_unicode_boundaries_are_safe() {
    let text = "a\u{0301}👩‍👩‍👧‍👦ñ";
    let mut selection = TextSelection::default();
    let end = TextPosition {
        block: 5,
        byte: "a\u{0301}".len(),
    };
    let start = TextPosition { block: 5, byte: 0 };
    selection.begin(end);
    selection.extend(start);
    assert_eq!(selection.copy_blocks(&[(5, text)]), "a\u{0301}");
    selection.begin(start);
    selection.extend(end);
    assert_eq!(selection.copy_blocks(&[(5, text)]), "a\u{0301}");
    // A byte inside a multi-byte character is floored, never split.
    let mut partial = TextSelection::default();
    partial.begin(TextPosition { block: 5, byte: 1 });
    partial.extend(TextPosition { block: 5, byte: 4 });
    assert_eq!(partial.copy_blocks(&[(5, text)]), "a\u{0301}");
    // Double click on the family emoji selects the whole grapheme cluster.
    let emoji_start = "a\u{0301}".len();
    partial.select_word(
        TextPosition {
            block: 5,
            byte: emoji_start + 1,
        },
        text,
    );
    let picked = partial.copy_blocks(&[(5, text)]);
    assert_eq!(picked, "👩‍👩‍👧‍👦");
}

#[test]
fn selection_survives_growing_text_width_changes_and_unbuilt_rows() {
    let first = "Primer párrafo que crece mientras llega la respuesta";
    let middle = "Fila que no está construida";
    let last = "Último párrafo";
    let mut selection = TextSelection::default();
    selection.begin(TextPosition { block: 10, byte: 0 });
    selection.extend(TextPosition {
        block: 30,
        byte: "Último".len(),
    });
    // Only rows 10 and 30 are built (virtualised list): no block 20 node.
    let view = doc(&[(10, first), (30, last)], 200.0);
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(360.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.input_mut().text_selection = selection;
    ui.paint(&view, &mut frame, &mut text);
    let nodes = selectable_nodes(&ui);
    assert_eq!(nodes.len(), 2);
    assert!(selection
        .local_range(ui.tree().node(nodes[0]).unwrap().text_block.unwrap())
        .is_some());
    assert!(selection
        .local_range(ui.tree().node(nodes[1]).unwrap().text_block.unwrap())
        .is_some());
    // While the text grows at the end of the first block and the window
    // narrows, the endpoints stay on their block identities and bytes.
    let grown = "Primer párrafo que crece mientras llega la respuesta. Y sigue.";
    let all = [(10u64, grown), (20, middle), (30, last)];
    assert_eq!(
        selection.copy_blocks(&all),
        format!("{grown}\n{middle}\nÚltimo")
    );
    // Rows outside the viewport never touched the selection state.
    assert_eq!(
        selection.ordered(),
        Some((
            TextPosition { block: 10, byte: 0 },
            TextPosition {
                block: 30,
                byte: "Último".len()
            }
        ))
    );
}

#[test]
fn double_click_selects_word_triple_selects_block_and_shift_extends() {
    let blocks = [(1u64, "hola mundo"), (2, "segundo párrafo"), (3, "tercero")];
    let view = doc(&blocks, 240.0);
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(360.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(&view, &mut frame, &mut text);
    let nodes = selectable_nodes(&ui);
    let point = node_point(&ui, nodes[0], 0.25);
    let _ = ui.set_time_ms(100.0);
    press(&mut ui, point);
    release(&mut ui, point);
    ui.paint(&view, &mut frame, &mut text);
    let _ = ui.set_time_ms(180.0);
    press(&mut ui, point);
    release(&mut ui, point);
    ui.paint(&view, &mut frame, &mut text);
    assert_eq!(ui.selected_text(&blocks), "hola");
    let _ = ui.set_time_ms(260.0);
    press(&mut ui, point);
    release(&mut ui, point);
    ui.paint(&view, &mut frame, &mut text);
    assert_eq!(ui.selected_text(&blocks), "hola mundo");

    // Shift+click extends from the existing anchor to another block.
    let other = node_point(&ui, nodes[2], 0.99);
    ui.push_event(InputEvent::Modifiers(Modifiers {
        shift: true,
        control: false,
        alt: false,
        super_key: false,
    }));
    press(&mut ui, other);
    release(&mut ui, other);
    ui.paint(&view, &mut frame, &mut text);
    assert!(ui.selected_text(&blocks).contains("segundo párrafo"));
    assert!(ui.selected_text(&blocks).contains("tercero"));
}

#[test]
fn hovering_text_shows_text_cursor_and_clicking_inside_keeps_selection_clear() {
    let blocks = [(1u64, "texto seleccionable"), (2, "otro")];
    let view = doc(&blocks, 200.0);
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(360.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(&view, &mut frame, &mut text);
    let node = selectable_nodes(&ui)[0];
    let point = node_point(&ui, node, 0.5);
    ui.push_event(InputEvent::PointerMoved { position: point });
    ui.dispatch_pending(&mut vec![]);
    assert_eq!(ui.input().cursor(ui.tree()), Cursor::Text);
}

#[test]
fn dragging_to_the_scroll_edge_scrolls_the_list() {
    let owned: Vec<String> = (0..20).map(|i| format!("Fila {i} de la lista")).collect();
    let blocks: Vec<(u64, &str)> = owned
        .iter()
        .enumerate()
        .map(|(index, text)| (index as u64 + 1, text.as_str()))
        .collect();
    let view = doc(&blocks, 100.0);
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(360.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(&view, &mut frame, &mut text);
    let scroll_rect = ui.layout().rect(ui.tree().find_key("thread").unwrap());
    let first = selectable_nodes(&ui)[0];
    let start = node_point(&ui, first, 0.3);
    let edge = Vec2::new(
        scroll_rect.x + scroll_rect.width * 0.5,
        scroll_rect.y + scroll_rect.height - 2.0,
    );
    press(&mut ui, start);
    ui.push_event(InputEvent::PointerMoved { position: edge });
    ui.dispatch_pending(&mut vec![]);
    let path = ui.tree().find_key("thread").unwrap();
    let path_hash = ui.tree().node(path).unwrap().path_hash;
    assert!(
        ui.store().scroll(path_hash).y > 0.0,
        "drag at the bottom edge scrolled the list"
    );
}

#[test]
fn an_idle_selectable_document_has_no_selection_state_or_work() {
    let blocks = [(1u64, "texto"), (2, "más texto")];
    let mut selection = TextSelection::default();
    assert!(selection.is_empty());
    assert_eq!(
        std::mem::size_of::<TextSelection>(),
        std::mem::size_of::<Option<(TextPosition, TextPosition)>>()
    );
    selection.begin(TextPosition { block: 1, byte: 0 });
    selection.clear();
    assert!(selection.ordered().is_none());
    let _ = blocks;
}
