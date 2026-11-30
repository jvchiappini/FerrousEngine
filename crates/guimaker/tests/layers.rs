//! Z-order across stack layers: content in front opens a layer, so a backend
//! that batches text after shapes cannot draw the text behind over it.

use guimaker::display_list::DrawCommand;
use guimaker::prelude::*;
use guimaker::text::MetricsTextSystem;

fn commands(view: &Element<()>) -> Vec<DrawCommand> {
    let mut ui: Ui<()> = Ui::new(Theme::dark());
    ui.set_viewport(Size::new(400.0, 300.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(view, &mut frame, &mut text);
    frame.display_list.commands.clone()
}

fn index_of(commands: &[DrawCommand], test: impl Fn(&DrawCommand) -> bool) -> usize {
    commands.iter().position(test).expect("command present")
}

#[test]
fn a_front_stack_layer_paints_after_a_layer_boundary() {
    let view: Element<()> = Element::stack()
        .key("root")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .child(
            Element::column()
                .key("behind")
                .child(text::<()>("Behind the dialog")),
        )
        .child(
            Element::row()
                .key("front")
                .width(SizeSpec::Fill)
                .height(SizeSpec::Fill)
                .bg(ColorRole::SurfaceRaised),
        );
    let list = commands(&view);
    let behind = index_of(&list, |command| matches!(command, DrawCommand::Text { .. }));
    let push = index_of(
        &list,
        |command| matches!(command, DrawCommand::LayerPush { opacity, .. } if (*opacity - 1.0).abs() < f32::EPSILON),
    );
    let pop = index_of(&list, |command| {
        matches!(command, DrawCommand::LayerPop { .. })
    });
    assert!(behind < push, "the back layer's text comes first");
    let front = list[push..pop].iter().any(|command| {
        !matches!(
            command,
            DrawCommand::LayerPush { .. } | DrawCommand::LayerPop { .. }
        )
    });
    assert!(front, "the front surface is painted inside the layer");
}

#[test]
fn a_plain_column_opens_no_layer() {
    let view: Element<()> = Element::column()
        .key("root")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .bg(ColorRole::Bg)
        .child(text::<()>("One"))
        .child(text::<()>("Two"));
    let list = commands(&view);
    assert!(
        !list
            .iter()
            .any(|command| matches!(command, DrawCommand::LayerPush { .. })),
        "only a stack layer or an overlay pays for a layer"
    );
}
