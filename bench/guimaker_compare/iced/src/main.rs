//! iced side of the Phase 9B comparison: the start-screen recipe on iced 0.13.
//! Run with `--seconds N` (default 8); `frames N` is printed to stdout on exit.
//!
//! DPI: no forced scale. The window is 1280x800 *logical* and iced follows the
//! monitor. `WGPU_BACKEND` selects the wgpu backend per tier, and iced's own
//! `WGPU_PRESENT_MODE` env controls the present mode (the harness leaves it at
//! Fifo). `--fonts default` keeps iced's bundled default font; `--fonts roboto`
//! registers the shared Roboto bytes and makes it the default family.
//! The process is stopped with `std::process::exit` because iced 0.13 no longer
//! exposes a global exit and the bench only needs the counter on stdout.

use std::io::Write;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use iced::widget::{
    button, column, container, horizontal_space, row, stack, text, text_input, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Task, Theme};

const ROBOTO: &[u8] = include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf");

const PAGE: Color = Color {
    r: 6.0 / 255.0,
    g: 8.0 / 255.0,
    b: 13.0 / 255.0,
    a: 1.0,
};
const CARD: Color = Color {
    r: 15.0 / 255.0,
    g: 18.0 / 255.0,
    b: 23.0 / 255.0,
    a: 1.0,
};
const WELL: Color = Color {
    r: 11.0 / 255.0,
    g: 13.0 / 255.0,
    b: 19.0 / 255.0,
    a: 1.0,
};
const RAISED: Color = Color {
    r: 24.0 / 255.0,
    g: 27.0 / 255.0,
    b: 32.0 / 255.0,
    a: 1.0,
};
const BORDER: Color = Color {
    r: 38.0 / 255.0,
    g: 41.0 / 255.0,
    b: 47.0 / 255.0,
    a: 1.0,
};
const TEXT: Color = Color {
    r: 241.0 / 255.0,
    g: 245.0 / 255.0,
    b: 254.0 / 255.0,
    a: 1.0,
};
const MUTED: Color = Color {
    r: 173.0 / 255.0,
    g: 177.0 / 255.0,
    b: 185.0 / 255.0,
    a: 1.0,
};
const FAINT: Color = Color {
    r: 113.0 / 255.0,
    g: 117.0 / 255.0,
    b: 124.0 / 255.0,
    a: 1.0,
};
const ACCENT: Color = Color {
    r: 39.0 / 255.0,
    g: 80.0 / 255.0,
    b: 199.0 / 255.0,
    a: 1.0,
};

/// A 1x1 transparent widget whose `draw` runs once per real redraw.
///
/// iced calls `view()` only after a message, not after a resize (it re-lays out
/// the cached tree), so counting `view()` calls missed every resize redraw and
/// reported 1 frame for a window that did repaint. This counts what iced draws.
struct FrameProbe {
    drawn: Arc<AtomicU64>,
    started: Instant,
}

impl<Message, Theme, Renderer> iced::advanced::Widget<Message, Theme, Renderer> for FrameProbe
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fixed(1.0), Length::Fixed(1.0))
    }

    fn layout(
        &self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &Renderer,
        _limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(iced::Size::new(1.0, 1.0))
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        _renderer: &mut Renderer,
        _theme: &Theme,
        _style: &iced::advanced::renderer::Style,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
        if self.drawn.fetch_add(1, Ordering::Relaxed) == 0 {
            // Startup (PROTOCOL 1.7): iced has no hook after its present, so
            // the latest point the bench can see is the first real draw, after
            // layout and before the present. The other apps stop the clock
            // once the first present returns; this is recorded in PROTOCOL.md.
            println!(
                "startup_ms {}",
                self.started.elapsed().as_secs_f64() * 1000.0
            );
            println!("bench_ready");
            let _ = std::io::stdout().flush();
        }
    }
}

impl<'a, Message, Theme, Renderer> From<FrameProbe> for Element<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(probe: FrameProbe) -> Self {
        Element::new(probe)
    }
}

struct App {
    started: Instant,
    /// `view()` calls, reported as `bench_views`.
    frames: Arc<AtomicU64>,
    /// Real redraws, counted by `FrameProbe`; reported as `frames`.
    drawn: Arc<AtomicU64>,
    bench_input: String,
    menu_open: bool,
    show_fallback_text: bool,
}

#[derive(Debug, Clone)]
enum Message {
    Settings,
    Docs,
    Create,
    Browse,
    BenchInput(String),
    BenchButton,
    ToggleMenu,
}

fn update(state: &mut App, message: Message) {
    match message {
        Message::BenchInput(value) => state.bench_input = value,
        Message::ToggleMenu => state.menu_open = !state.menu_open,
        Message::Settings
        | Message::Docs
        | Message::Create
        | Message::Browse
        | Message::BenchButton => {}
    }
}

fn tc(color: Color) -> impl Fn(&Theme) -> text::Style {
    move |_| text::Style { color: Some(color) }
}

fn page_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PAGE)),
        ..Default::default()
    }
}

fn card_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(CARD)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn well_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(WELL)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

fn divider_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER)),
        ..Default::default()
    }
}

fn accent_button(_: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(ACCENT)),
        text_color: TEXT,
        border: Border {
            color: ACCENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn raised_button(_: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(RAISED)),
        text_color: TEXT,
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn bench_button(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => BORDER,
        _ => RAISED,
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: TEXT,
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

/// Bench-only control strip: the same logical coordinates in every app, so the
/// harness can park the pointer on a known point.
fn bench_label() -> Element<'static, Message> {
    container(text("Bench input").size(12).style(tc(MUTED)))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 704.0,
            right: 0.0,
            bottom: 0.0,
            left: 40.0,
        })
        .into()
}

fn bench_strip(state: &App) -> Element<'_, Message> {
    container(
        row![
            container(
                text_input("", &state.bench_input)
                    .on_input(Message::BenchInput)
                    .width(Length::Fill)
                    .padding(10),
            )
            .width(Length::Fixed(320.0))
            .height(Length::Fixed(36.0))
            .style(well_style),
            button(text("Bench button").size(14))
                .width(Length::Fixed(140.0))
                .height(Length::Fixed(36.0))
                .style(bench_button)
                .on_press(Message::BenchButton),
            button(text("Bench menu").size(14))
                .width(Length::Fixed(140.0))
                .height(Length::Fixed(36.0))
                .style(bench_button)
                .on_press(Message::ToggleMenu),
        ]
        .spacing(20),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Start)
    .align_y(Alignment::End)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 40.0,
        left: 40.0,
    })
    .into()
}

fn bench_fallback() -> Element<'static, Message> {
    container(text("漢字 🎬 ✨").size(13).style(tc(MUTED)))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 676.0,
            right: 0.0,
            bottom: 0.0,
            left: 40.0,
        })
        .into()
}

fn bench_menu() -> Element<'static, Message> {
    let entries = column![
        text("Bench item 1").size(14).style(tc(TEXT)),
        text("Bench item 2").size(14).style(tc(TEXT)),
        text("Bench item 3").size(14).style(tc(TEXT)),
    ]
    .spacing(8);

    container(container(entries).padding(10).style(card_style))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 600.0,
            right: 0.0,
            bottom: 0.0,
            left: 540.0,
        })
        .into()
}

fn divider() -> Element<'static, Message> {
    container(Space::new(Length::Fill, Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(divider_style)
        .into()
}

fn header() -> Element<'static, Message> {
    container(
        row![
            column![
                text("Motioner").size(24).style(tc(TEXT)),
                text("Code-driven motion graphics")
                    .size(13)
                    .style(tc(MUTED)),
            ]
            .spacing(2),
            horizontal_space(),
            row![
                text("Settings").size(14).style(tc(MUTED)),
                text("Docs").size(14).style(tc(MUTED)),
            ]
            .spacing(18),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .into()
}

fn card(n: usize) -> Element<'static, Message> {
    container(
        row![
            column![
                text(format!("Project {n}")).size(15).style(tc(TEXT)),
                text("Edited recently").size(12).style(tc(MUTED)),
            ]
            .spacing(2),
            horizontal_space(),
            text("11:42").size(12).style(tc(FAINT)),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(14)
    .style(card_style)
    .into()
}

fn field(label: &'static str, value: &'static str) -> Element<'static, Message> {
    column![
        text(label).size(12).style(tc(MUTED)),
        container(text(value).size(14).style(tc(TEXT)))
            .width(Length::Fill)
            .padding(10)
            .style(well_style),
    ]
    .spacing(5)
    .into()
}

fn actions() -> Element<'static, Message> {
    row![
        button(text("Create").size(14))
            .padding(10)
            .style(accent_button)
            .on_press(Message::Create),
        button(text("Browse").size(14))
            .padding(10)
            .style(raised_button)
            .on_press(Message::Browse),
    ]
    .spacing(12)
    .into()
}

fn recent_projects() -> Element<'static, Message> {
    column![
        text("Recent projects").size(18).style(tc(TEXT)),
        card(1),
        card(2),
        card(3),
        card(4),
        card(5),
    ]
    .spacing(10)
    .into()
}

fn new_project_form() -> Element<'static, Message> {
    column![
        text("New project").size(18).style(tc(TEXT)),
        text("Start from a blank canvas or a starter composition,")
            .size(13)
            .style(tc(MUTED)),
        text("then refine every keyframe.")
            .size(13)
            .style(tc(MUTED)),
        field("Name", "Untitled"),
        field("Size", "1920 x 1080"),
        field("Frame rate", "60 fps"),
        field("Engine", "FerrousEngine"),
        actions(),
    ]
    .spacing(8)
    .into()
}

fn footer() -> Element<'static, Message> {
    container(row![
        text("FerrousEngine 0.1").size(12).style(tc(FAINT)),
        horizontal_space(),
        text("Apache-2.0").size(12).style(tc(FAINT)),
    ])
    .width(Length::Fill)
    .into()
}

fn view(state: &App) -> Element<'_, Message> {
    state.frames.fetch_add(1, Ordering::Relaxed);
    let body = row![
        container(recent_projects())
            .width(Length::FillPortion(55))
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start),
        container(new_project_form())
            .width(Length::FillPortion(45))
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start),
    ]
    .spacing(20)
    .height(Length::Fill);

    let page: Element<'_, Message> = container(
        column![header(), divider(), body, footer()]
            .spacing(14)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(24)
    .style(page_style)
    .into();

    let mut layers = vec![page, bench_label(), bench_strip(state)];
    if state.show_fallback_text {
        layers.push(bench_fallback());
    }
    if state.menu_open {
        layers.push(bench_menu());
    }
    // Topmost layer, so the stack always draws it.
    layers.push(
        FrameProbe {
            drawn: Arc::clone(&state.drawn),
            started: state.started,
        }
        .into(),
    );
    stack(layers).into()
}

fn parse_arg(name: &str) -> Option<String> {
    std::env::args().skip_while(|arg| arg != name).nth(1)
}

pub fn main() -> iced::Result {
    // Startup origin: the first line of `main`, like every bench app. iced
    // calls the boot closure below later, so a clock started there would not
    // cover the same work as the other apps and the floors.
    let started = Instant::now();
    let resizable = std::env::args().any(|arg| arg == "--resizable");
    let seconds = parse_arg("--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(8.0);
    let fonts = parse_arg("--fonts").unwrap_or_else(|| "roboto".to_string());
    println!("backend wgpu");
    println!("present_mode fifo");
    println!("fonts {}", fonts);

    let mut application = iced::application("guimaker-compare-iced", update, view)
        .theme(|_| Theme::Dark)
        .window_size(iced::Size::new(1280.0, 800.0))
        .resizable(resizable)
        .antialiasing(true);
    if fonts != "default" {
        application = application
            .font(ROBOTO)
            .default_font(iced::Font::with_name("Roboto"));
    }
    application.run_with(move || {
        let frames = Arc::new(AtomicU64::new(0));
        let drawn = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&drawn);
        let views = Arc::clone(&frames);
        // A watchdog: iced has no global exit, and an idle window must not
        // be kept awake just to observe the clock.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(seconds));
            println!("frames {}", counter.load(Ordering::Relaxed));
            println!("bench_views {}", views.load(Ordering::Relaxed));
            let _ = std::io::stdout().flush();
            std::process::exit(0);
        });
        (
            App {
                started,
                frames,
                drawn,
                bench_input: String::new(),
                menu_open: false,
                show_fallback_text: fonts == "default",
            },
            Task::none(),
        )
    })
}
