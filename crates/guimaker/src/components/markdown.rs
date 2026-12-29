//! Markdown blocks as elements.
//!
//! [`markdown_block`] turns one parsed [`Block`] into an element, so a list of
//! messages builds only the blocks in view. Text blocks accept a byte range to
//! paint as selected; the offsets are those of [`Block::plain_text`].

use std::ops::Range;

use crate::style::{Align, SizeSpec, Span, Tone};
use crate::text::markdown::{Block, Inline};
use crate::theme::{BorderWidth, ColorRole, Radius, Spacing, TypeRole};
use crate::view::{text_spans, Element};

/// One block of a document. `selected` is a byte range of its plain text.
#[must_use]
pub fn markdown_block<Msg>(block: &Block, selected: Option<Range<usize>>) -> Element<Msg> {
    let body = |runs: &[Inline], role, tone| line(runs, role, tone, selected.clone());
    match block {
        Block::Paragraph(runs) => body(runs, TypeRole::Body, Tone::Default),
        Block::Heading(level, runs) => {
            let role = if *level <= 2 {
                TypeRole::Heading
            } else {
                TypeRole::Subheading
            };
            let strong: Vec<Inline> = runs
                .iter()
                .map(|run| Inline {
                    strong: true,
                    ..run.clone()
                })
                .collect();
            body(&strong, role, Tone::Default)
        }
        Block::Item {
            depth,
            number,
            text,
        } => {
            let mark = number.map_or_else(|| "\u{2022}".to_owned(), |number| format!("{number}."));
            let mut row = Element::row()
                .width(SizeSpec::Fill)
                .align(Align::Start)
                .gap(Spacing::S2);
            for _ in 0..*depth {
                row = row.child(Element::row().min_width(Spacing::S4).shrink(0.0));
            }
            row.child(
                line(&[plain(mark)], TypeRole::Body, Tone::Muted, None)
                    .width(SizeSpec::Hug)
                    .shrink(0.0),
            )
            .child(body(text, TypeRole::Body, Tone::Default).grow())
        }
        Block::Quote(runs) => Element::row()
            .width(SizeSpec::Fill)
            .pad_x(Spacing::S3)
            .border(ColorRole::BorderStrong)
            .border_sides([
                BorderWidth::None,
                BorderWidth::None,
                BorderWidth::None,
                BorderWidth::Regular,
            ])
            .child(body(runs, TypeRole::Body, Tone::Muted)),
        Block::Code { text, .. } => code(text, selected.clone()),
        Block::Table(rows) => table(rows),
        Block::Rule => Element::divider(),
    }
}

fn plain(text: String) -> Inline {
    Inline {
        text,
        ..Inline::default()
    }
}

fn line<Msg>(
    runs: &[Inline],
    role: TypeRole,
    tone: Tone,
    selected: Option<Range<usize>>,
) -> Element<Msg> {
    let spans = runs.iter().map(|run| Span {
        strong: run.strong,
        italic: run.emphasis,
        mono: run.code,
        link: run.link.is_some(),
        tone: run.link.is_some().then_some(Tone::Accent),
        ..Span::new(run.text.as_str())
    });
    let element = text_spans(spans)
        .text_role(role)
        .tone(tone)
        .width(SizeSpec::Fill);
    match selected {
        Some(range) => element.selection(range.start, range.end),
        None => element,
    }
}

/// Code keeps its line breaks; a long line wraps, so a phone shows all of it.
fn code<Msg>(text: &str, selected: Option<Range<usize>>) -> Element<Msg> {
    let run = Inline {
        code: true,
        ..plain(text.to_owned())
    };
    Element::column()
        .width(SizeSpec::Fill)
        .bg(ColorRole::SurfaceSunken)
        .border(ColorRole::Border)
        .radius(Radius::Md)
        .pad(Spacing::S3)
        .child(line(&[run], TypeRole::Code, Tone::Default, selected))
}

fn table<Msg>(rows: &[Vec<Vec<Inline>>]) -> Element<Msg> {
    let last = rows.len().saturating_sub(1);
    let rows = rows.iter().enumerate().map(|(index, cells)| {
        let cells = cells.iter().map(|cell| {
            let runs: Vec<Inline> = cell
                .iter()
                .map(|run| Inline {
                    strong: run.strong || index == 0,
                    ..run.clone()
                })
                .collect();
            Element::column()
                .grow()
                .width(SizeSpec::Px(0.0))
                .pad_x(Spacing::S2)
                .pad_y(Spacing::S1)
                .child(line(&runs, TypeRole::Body, Tone::Default, None))
        });
        let row = Element::row().width(SizeSpec::Fill).children(cells);
        let column = Element::column().width(SizeSpec::Fill).child(row);
        if index < last {
            column.child(Element::divider())
        } else {
            column
        }
    });
    Element::column()
        .width(SizeSpec::Fill)
        .border(ColorRole::Border)
        .radius(Radius::Md)
        .clip()
        .children(rows)
}
