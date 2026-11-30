#![cfg(feature = "window")]
//! The `GUIMaker` designer window, and a headless `--shot` mode.
//!
//! ```text
//! cargo run -p guimaker_designer --features window
//! cargo run -p guimaker_designer --features window -- --shot out/designer.png
//! ```

use ferrous_engine::{App, AppMode};
use guimaker::geom::Size;
use guimaker::prelude::{Element, Theme};
use guimaker::text::MetricsTextSystem;
use guimaker::{Frame, Ui};
use guimaker_designer::ui::{Designer, Msg};
use guimaker_gallery::host::{GuiApp, GuiHost};
use guimaker_gallery::shot::{write_png, StoryTarget};

const ROBOTO: &[u8] = include_bytes!("../../../assets/fonts/Roboto-Regular.ttf");
const LOGICAL: Size = Size {
    width: 1440.0,
    height: 900.0,
};

/// The designer behind the gallery host.
struct DesignerApp {
    model: Designer,
    theme: Theme,
}

impl GuiApp for DesignerApp {
    type Msg = Msg;

    fn view(&self) -> Element<Msg> {
        self.model.view()
    }

    fn update(&mut self, message: Msg) {
        self.model.apply(message);
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }
}

/// Renders the designer's screen to `path` without a window.
fn screenshot(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let theme = Theme::dark();
    let view = Designer::default().view();
    let mut ui = Ui::<Msg>::new(theme.clone());
    ui.set_viewport(LOGICAL, 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(&view, &mut frame, &mut text);
    let mut target = StoryTarget::new(LOGICAL, 1.0)?;
    let image = target.render(&frame.display_list, &theme, LOGICAL, 1.0, None)?;
    write_png(path, &image)?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(position) = args.iter().position(|arg| arg == "--shot") {
        let path = args
            .get(position + 1)
            .cloned()
            .unwrap_or_else(|| "out/guimaker-designer.png".to_owned());
        if let Err(error) = screenshot(&path) {
            eprintln!("designer shot failed: {error}");
            std::process::exit(1);
        }
        println!("wrote {path}");
        return;
    }
    App::new(GuiHost::new(DesignerApp {
        model: Designer::default(),
        theme: Theme::dark(),
    }))
    .with_title("GUIMaker designer")
    .with_size(1440, 900)
    .with_mode(AppMode::Flat2D)
    .with_font_bytes(ROBOTO)
    .run();
}
