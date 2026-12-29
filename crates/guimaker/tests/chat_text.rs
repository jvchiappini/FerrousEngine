//! The pieces a chat needs: streamed Markdown, uneven rows, wide selections.
#![allow(clippy::cast_precision_loss)] // reason: test row heights are bounded pixels

use guimaker::input::flow_list::FlowList;
use guimaker::input::text_selection::{TextPosition, TextSelection};
use guimaker::text::markdown::{Block, Inline, MarkdownStream};

const REPLY: &str = "# Casa de dos dormitorios\n\nCreé **4 muros** de `0.20` m y _dos_ pilares.\nSigue igual.\n\n- Estar: 20 m²\n- Cocina con **isla**\n  - Mesada\n1. Primero\n\n> Falta la puerta.\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\n| Ambiente | Área |\n|---|---|\n| Estar | **20** |\n\n---\n\nMás en [la guía](https://koncreta.app/guia).";

fn run(text: &str) -> Inline {
    Inline {
        text: text.into(),
        ..Inline::default()
    }
}

fn strong(text: &str) -> Inline {
    Inline {
        strong: true,
        ..run(text)
    }
}

fn paragraph(text: &str) -> Vec<Inline> {
    match MarkdownStream::complete(text).blocks() {
        [Block::Paragraph(runs)] => runs.clone(),
        other => panic!("{text:?} -> {other:?}"),
    }
}

#[test]
fn reads_every_kind_of_block() {
    let doc = MarkdownStream::complete(REPLY);
    let kinds: Vec<&str> = doc
        .blocks()
        .iter()
        .map(|block| match block {
            Block::Heading(1, _) => "h1",
            Block::Heading(..) => "h",
            Block::Paragraph(_) => "p",
            Block::Item {
                depth: 0,
                number: None,
                ..
            } => "item",
            Block::Item { depth: 1, .. } => "subitem",
            Block::Item {
                number: Some(1), ..
            } => "numbered",
            Block::Item { .. } => "item?",
            Block::Quote(_) => "quote",
            Block::Code { .. } => "code",
            Block::Table(_) => "table",
            Block::Rule => "rule",
        })
        .collect();
    assert_eq!(
        kinds,
        ["h1", "p", "item", "item", "subitem", "numbered", "quote", "code", "table", "rule", "p"]
    );
    assert_eq!(doc.blocks()[7].plain_text(), "let a = 1;\n\nlet b = 2;");
    assert_eq!(doc.blocks()[8].plain_text(), "Ambiente\tÁrea\nEstar\t20");
}

#[test]
fn any_split_ends_in_the_same_document() {
    let whole = MarkdownStream::complete(REPLY);
    for (cut, _) in REPLY.char_indices() {
        let mut stream = MarkdownStream::new();
        stream.push(&REPLY[..cut]);
        let settled = stream.blocks()[..stream.settled()].to_vec();
        assert_eq!(
            settled,
            whole.blocks()[..settled.len()],
            "a settled block changed at {cut}"
        );
        stream.push(&REPLY[cut..]);
        stream.finish();
        assert_eq!(stream.blocks(), whole.blocks(), "cut at {cut}");
    }
    let mut slow = MarkdownStream::new();
    for ch in REPLY.chars() {
        slow.push(ch.encode_utf8(&mut [0; 4]));
    }
    slow.finish();
    assert_eq!(slow.blocks(), whole.blocks());
}

#[test]
fn markers_do_not_flash_while_they_arrive() {
    let mut stream = MarkdownStream::new();
    for (fragment, expected) in [
        ("Creé ", vec![run("Creé")]),
        ("**", vec![run("Creé ")]),
        ("4 mu", vec![run("Creé "), strong("4 mu")]),
        ("ros*", vec![run("Creé "), strong("4 muros")]),
        ("*", vec![run("Creé "), strong("4 muros")]),
    ] {
        stream.push(fragment);
        assert_eq!(
            stream.blocks(),
            [Block::Paragraph(expected)],
            "after {fragment:?}"
        );
    }
}

#[test]
fn plain_text_is_left_alone() {
    for text in [
        "2 * 3 * 4",
        "create_walls y set_wall_props",
        "a ** b",
        "[sin enlace]",
        "5 < 6",
    ] {
        assert_eq!(paragraph(text), [run(text)]);
    }
    assert_eq!(paragraph(r"\*literal\*"), [run("*literal*")]);
    assert_eq!(paragraph("**sin cerrar"), [run("**sin cerrar")]);
}

#[test]
fn only_safe_links_open() {
    let link = |text: &str| paragraph(text)[0].link.clone();
    assert_eq!(link("[a](https://x.com)").as_deref(), Some("https://x.com"));
    assert_eq!(
        link("[a](mailto:a@x.com)").as_deref(),
        Some("mailto:a@x.com")
    );
    for bad in [
        "javascript:alert(1",
        "data:text/html,x",
        "/interno",
        "JavaScript:x",
    ] {
        assert_eq!(link(&format!("[a]({bad})")), None, "{bad}");
    }
}

#[test]
fn hostile_text_does_not_panic_or_hang() {
    for piece in [
        "*", "_", "`", "[", "](", "|", "|-", "> ", "```", "\\", "#", "é", "\n", "**a", "1. ",
    ] {
        let text = piece.repeat(400);
        let mut stream = MarkdownStream::new();
        stream.push(&text);
        stream.finish();
    }
}

#[test]
fn rows_of_any_height_match_a_plain_sum() {
    let mut list = FlowList::new();
    list.set_viewport(100.0);
    list.set_len(37, 20.0);
    let mut heights = [20.0_f32; 37];
    for step in 0..200_usize {
        let index = (step * 7) % 37;
        let height = ((step * 13) % 90) as f32;
        list.set_height(index, height);
        heights[index] = height;
    }
    for index in 0..=37 {
        assert!((list.top(index) - heights[..index].iter().sum::<f32>()).abs() < 0.01);
    }
    for index in (0..37).filter(|index| heights[*index] > 1.0) {
        assert_eq!(list.index_at(list.top(index) + 0.5), Some(index));
    }
    assert_eq!(list.index_at(1e9), Some(36));
    assert_eq!(FlowList::new().window(3), 0..0);
}

#[test]
fn follows_the_end_until_the_reader_leaves() {
    let mut list = FlowList::new();
    list.set_viewport(100.0);
    list.set_len(10, 50.0);
    assert!((list.offset() - 400.0).abs() < 0.01);
    list.set_height(9, 90.0);
    assert!((list.offset() - 440.0).abs() < 0.01, "grows with the reply");

    list.scroll_by(-200.0);
    assert!(!list.follows_end());
    list.set_height(9, 300.0);
    assert!(
        (list.offset() - 240.0).abs() < 0.01,
        "a reader is not dragged down"
    );
    let shown = list.offset() - list.top(4);
    list.set_height(0, 80.0);
    assert!(
        (list.offset() - list.top(4) - shown).abs() < 0.01,
        "text in view stays still"
    );

    list.scroll_by(1e6);
    assert!(list.follows_end());
}

#[test]
fn copies_across_blocks_in_both_directions() {
    let blocks = ["Creé 4 muros", "y dos pilares", "Listo"];
    let (a, b) = (
        TextPosition { block: 0, byte: 6 },
        TextPosition { block: 2, byte: 3 },
    );
    for (from, to) in [(a, b), (b, a)] {
        let mut selection = TextSelection::default();
        selection.begin(from);
        assert!(selection.is_empty());
        selection.extend(to);
        assert_eq!(selection.copy(&blocks), "4 muros\ny dos pilares\nLis");
        assert_eq!(selection.range_in(1, blocks[1]), Some(0..blocks[1].len()));
    }
    let mut selection = TextSelection::default();
    selection.select_word(TextPosition { block: 0, byte: 1 }, blocks[0]);
    assert_eq!(selection.copy(&blocks), "Creé");
    selection.select_all(&blocks);
    assert_eq!(selection.copy(&blocks), blocks.join("\n"));
    selection.begin(TextPosition { block: 0, byte: 0 });
    selection.extend(TextPosition { block: 0, byte: 4 });
    assert_eq!(selection.copy(&blocks), "Cre", "never cuts a character");
}
