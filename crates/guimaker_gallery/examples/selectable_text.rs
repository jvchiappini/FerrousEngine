//! Selectable read-only text: drag across paragraphs, lists, code and tables.
//!
//! `cargo run -p guimaker_gallery --example selectable_text -- <folder>`
//!
//! The example builds a chat-like Markdown document inside a scroll container
//! marked `.selectable_text()`, selects from the first paragraph to a table
//! cell with real pointer events, copies the selected text through the public
//! `Ui::selected_text` API and writes light and dark screenshots.

use glam::Vec2;
use guimaker::components::markdown_block_selectable;
use guimaker::geom::Size;
use guimaker::input::InputEvent;
use guimaker::input::PointerButton;
use guimaker::prelude::*;
use guimaker::text::markdown::MarkdownStream;
use guimaker::theme::{ColorRole, Theme};
use guimaker_ferrous::FerrousTextSystem;
use guimaker_gallery::shot::{render_display_list, write_png};

const REPLY: &str =
    "## Planta lista\nDibujé **4 muros** de *0,15 m* y un ambiente de **12,5 m²**. \
Mirá [la guía](https://koncreta.app/guia) si querés moverlo.\n\n\
- Dormitorio: **3,50 × 3,60 m**\n- Baño: 1,60 × 2,40 m\n\n\
```\nmuro w12: a=(0.00, 0.00) b=(3.50, 0.00)\n```\n\n\
| Ambiente | Superficie |\n|---|---|\n| Dormitorio | 12,60 m² |\n| Baño | 3,84 m² |";

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".to_owned());
    let document = MarkdownStream::complete(REPLY);
    let texts: Vec<(u64, String)> = document
        .blocks()
        .iter()
        .enumerate()
        .map(|(index, block)| (index as u64 + 1, block.plain_text()))
        .collect();
    let blocks: Vec<(u64, &str)> = texts
        .iter()
        .map(|(id, text)| (*id, text.as_str()))
        .collect();
    for (name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let view: Element<()> = Element::scroll(ScrollAxes::Vertical)
            .key("thread")
            .width(SizeSpec::Fill)
            .height(SizeSpec::Fill)
            .child(
                Element::column()
                    .key("document")
                    .selectable_text()
                    .width(SizeSpec::Fill)
                    .pad(Spacing::S4)
                    .gap(Spacing::S3)
                    .bg(ColorRole::Surface)
                    .children(document.blocks().iter().enumerate().map(|(index, block)| {
                        markdown_block_selectable::<()>(block, index as u64 + 1)
                    })),
            );
        let viewport = Size::new(460.0, 720.0);
        let mut ui: Ui<()> = Ui::new(theme.clone());
        ui.set_viewport(viewport, 2.0);
        let _ = ui.set_time_ms(0.0);
        let mut frame = Frame::new();
        let mut text = FerrousTextSystem::new();
        ui.paint(&view, &mut frame, &mut text);

        let selectable: Vec<NodeId> = ui
            .tree()
            .nodes
            .iter()
            .filter(|node| node.selectable && node.text_block.is_some())
            .map(|node| node.id)
            .collect();
        let first = selectable[1];
        let last = selectable[selectable.len() - 2];
        let start_rect = ui.layout().rect(first);
        let end_rect = ui.layout().rect(last);
        let start = Vec2::new(
            start_rect.x + start_rect.width * 0.35,
            start_rect.y + start_rect.height * 0.5,
        );
        let end = Vec2::new(
            end_rect.x + end_rect.width * 0.65,
            end_rect.y + end_rect.height * 0.5,
        );
        ui.push_event(InputEvent::PointerMoved { position: start });
        ui.push_event(InputEvent::PointerDown {
            position: start,
            button: PointerButton::Primary,
        });
        ui.push_event(InputEvent::PointerMoved { position: end });
        ui.push_event(InputEvent::PointerUp {
            position: end,
            button: PointerButton::Primary,
        });
        ui.paint(&view, &mut frame, &mut text);
        let copied = ui.selected_text(&blocks);
        println!(
            "{name}: selected {:?} -> {:?}",
            ui.text_selection().ordered(),
            copied
        );

        let image =
            render_display_list(&frame.display_list, &theme, viewport, 2.0).expect("render");
        let path = std::path::PathBuf::from(&folder).join(format!("selection-{name}.png"));
        write_png(&path, &image).expect("png");
        println!("{}", path.display());
    }
}
