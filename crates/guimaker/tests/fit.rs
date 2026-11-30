//! Components fit their host: a dialog shrinks to a short window and scrolls
//! its body, a callout is lint-clean, and a tooltip can carry run-time text.

use guimaker::lint::{lint, Rule};
use guimaker::prelude::*;
use guimaker::text::MetricsTextSystem;

fn paint<Msg: Clone>(view: &Element<Msg>, size: Size) -> Ui<Msg> {
    let mut ui: Ui<Msg> = Ui::new(Theme::dark());
    ui.set_viewport(size, 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(view, &mut frame, &mut text);
    ui
}

fn tall_form() -> Element<()> {
    let mut form = Element::column().align(Align::Stretch).gap(Spacing::S4);
    for index in 0..12u64 {
        form = form.child(
            form_row(
                "Field",
                text_field(
                    None,
                    "",
                    "value",
                    false,
                    None,
                    false,
                    None,
                    None,
                    None,
                    None,
                    (),
                ),
                Some("A hint under the label"),
                false,
            )
            .key_id(index),
        );
    }
    form
}

fn tall_dialog() -> Element<()> {
    dialog(
        "Settings",
        tall_form(),
        [
            button("Cancel", ButtonVariant::Secondary, ()).key("cancel"),
            button("Save", ButtonVariant::Primary, ()).key("save"),
        ],
        DialogSize::Md,
    )
}

#[test]
fn a_dialog_taller_than_the_window_keeps_its_actions_on_screen() {
    let window = Size::new(900.0, 420.0);
    let ui = paint(&tall_dialog(), window);
    let save = ui.tree().find_key("save").expect("save");
    let rect = ui.layout().rect(save);
    assert!(
        rect.y >= 0.0 && rect.bottom() <= window.height,
        "the Save button must stay inside the window, got {rect:?}"
    );
    let card = ui
        .layout()
        .rect(ui.tree().find_key("dialog_card").expect("card"));
    assert!(card.bottom() <= window.height + 0.5, "card {card:?}");
    let findings = lint(&ui);
    assert!(
        !findings
            .iter()
            .any(|finding| finding.rule == Rule::Overflow),
        "{findings:#?}"
    );
}

#[test]
fn a_dialog_that_fits_keeps_its_content_height() {
    let view = dialog(
        "Rename",
        text::<()>("Layer"),
        [button("Save", ButtonVariant::Primary, ()).key("save")],
        DialogSize::Sm,
    );
    let ui = paint(&view, Size::new(900.0, 800.0));
    let card = ui
        .layout()
        .rect(ui.tree().find_key("dialog_card").expect("card"));
    assert!(
        card.height < 400.0,
        "a short dialog hugs its content: {card:?}"
    );
    assert!(card.y > 0.0, "and is centred: {card:?}");
}

#[test]
fn a_callout_is_lint_clean() {
    let view: Element<()> = Element::column()
        .key("root")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .bg(ColorRole::Bg)
        .pad(Spacing::S6)
        .align(Align::Stretch)
        .child(callout(
            Status::Danger,
            "That did not work",
            "The folder is gone",
            std::iter::empty(),
        ));
    let findings = lint(&paint(&view, Size::new(800.0, 400.0)));
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn a_tooltip_takes_run_time_text() {
    let path = format!("C:/work/{}.motioner", "demo");
    let element: Element<()> = text::<()>("demo").tooltip(path.clone());
    assert_eq!(
        element.style.tooltip.as_ref().map(|tip| &*tip.text),
        Some(path.as_str())
    );
}
