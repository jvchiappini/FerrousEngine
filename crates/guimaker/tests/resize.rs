//! A resized window lays out exactly like a window opened at the new size.

use guimaker::prelude::*;
use guimaker::text::MetricsTextSystem;

fn commands<Msg: Clone>(ui: &mut Ui<Msg>, view: &Element<Msg>) -> Vec<String> {
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(view, &mut frame, &mut text);
    frame
        .display_list
        .commands
        .iter()
        .map(|command| format!("{command:?}"))
        .collect()
}

fn fresh<Msg: Clone>(view: &Element<Msg>, size: Size) -> Vec<String> {
    let mut ui: Ui<Msg> = Ui::new(Theme::dark());
    ui.set_viewport(size, 1.0);
    commands(&mut ui, view)
}

fn resized<Msg: Clone>(view: &Element<Msg>, from: Size, to: Size) -> Vec<String> {
    let mut ui: Ui<Msg> = Ui::new(Theme::dark());
    ui.set_viewport(from, 1.0);
    let _ = commands(&mut ui, view);
    ui.set_viewport(to, 1.0);
    commands(&mut ui, view)
}

fn screen() -> Element<()> {
    Element::column()
        .bg(ColorRole::Surface)
        .pad(Spacing::S6)
        .gap(Spacing::S4)
        .child(guimaker::view::text("Title"))
        .child(
            Element::row()
                .grow()
                .gap(Spacing::S4)
                .child(Element::column().grow().bg(ColorRole::SurfaceRaised))
                .child(Element::column().grow().bg(ColorRole::SurfaceRaised)),
        )
}

#[test]
fn growing_the_window_matches_a_fresh_layout() {
    let view = screen();
    let big = Size::new(1920.0, 1080.0);
    assert_eq!(
        resized(&view, Size::new(1600.0, 900.0), big),
        fresh(&view, big)
    );
}

#[test]
fn shrinking_the_window_matches_a_fresh_layout() {
    let view = screen();
    let small = Size::new(800.0, 600.0);
    assert_eq!(
        resized(&view, Size::new(1600.0, 900.0), small),
        fresh(&view, small)
    );
}
