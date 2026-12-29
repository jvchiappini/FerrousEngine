//! Renders a chat reply: every Markdown block, at a phone and a panel width.
//!
//! `cargo run -p guimaker_gallery --example markdown_shot -- <folder>`

use guimaker::components::markdown_block;
use guimaker::geom::Size;
use guimaker::prelude::*;
use guimaker::text::markdown::MarkdownStream;
use guimaker::theme::{ColorRole, Theme};
use guimaker_ferrous::FerrousTextSystem;
use guimaker_gallery::shot::{render_display_list, write_png};

const REPLY: &str =
    "## Planta lista\nDibujé **4 muros** de *0,15 m* y un ambiente de **12,5 m²**. \
El muro `w12` quedó sobre el eje; mirá [la guía](https://koncreta.app/guia) si querés moverlo.\n\n\
- Dormitorio: **3,50 × 3,60 m**\n- Baño: 1,60 × 2,40 m\n  - ventana en el muro norte\n\n\
1. Revisá las medidas\n2. Confirmá la altura\n\n> Falta definir la puerta.\n\n\
| Ambiente | Superficie |\n|---|---|\n| Dormitorio | 12,60 m² |\n| Baño | 3,84 m² |\n\n\
```\nmuro w12: a=(0.00, 0.00) b=(3.50, 0.00)\n```\n\n---\n\nÑandú, acción, coração — “listo”…";

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".to_owned());
    let document = MarkdownStream::complete(REPLY);
    for (name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for width in [300.0_f32, 460.0] {
            let blocks = document.blocks().iter().enumerate();
            let view: Element<()> = Element::column()
                .width(SizeSpec::Fill)
                .height(SizeSpec::Fill)
                .pad(Spacing::S4)
                .gap(Spacing::S3)
                .bg(ColorRole::Surface)
                .children(
                    blocks
                        .map(|(index, block)| markdown_block(block, (index == 1).then_some(8..15))),
                );
            let viewport = Size::new(width, 720.0);
            let mut ui: Ui<()> = Ui::new(theme.clone());
            ui.set_viewport(viewport, 2.0);
            let _ = ui.set_time_ms(0.0);
            let mut frame = Frame::new();
            ui.paint(&view, &mut frame, &mut FerrousTextSystem::new());
            let start = std::time::Instant::now();
            let image =
                render_display_list(&frame.display_list, &theme, viewport, 2.0).expect("render");
            let path =
                std::path::PathBuf::from(&folder).join(format!("markdown-{name}-{width}.png"));
            write_png(&path, &image).expect("png");
            println!("{} ({} ms)", path.display(), start.elapsed().as_millis());
        }
    }
}
