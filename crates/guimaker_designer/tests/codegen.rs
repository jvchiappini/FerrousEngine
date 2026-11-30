//! The designer's guarantees: deterministic codegen, the checked-in generated
//! module is exactly the codegen output, every generated view renders like the
//! live preview, and the designer's own screen passes the design lint.

use guimaker::lint::{assert_clean, Severity};
use guimaker::prelude::{Element, Size, Theme};
use guimaker::text::MetricsTextSystem;
use guimaker::{Frame, Ui};
use guimaker_designer::design::reference_designs;
use guimaker_designer::generated_views;
use guimaker_designer::ui::{designer_view, Designer};

/// The stable text dump of a view, so two trees can be compared exactly.
fn inspect(element: &Element<()>) -> String {
    let mut ui = Ui::<()>::new(Theme::dark());
    ui.set_viewport(Size::new(1280.0, 800.0), 1.0);
    let mut text = MetricsTextSystem::new();
    let mut frame = Frame::new();
    ui.paint(element, &mut frame, &mut text);
    ui.inspect()
}

#[test]
fn the_generated_module_is_the_checked_in_file() {
    let expected = guimaker_designer::codegen::module(&reference_designs());
    let actual = include_str!("../src/generated_views.rs").replace("\r\n", "\n");
    assert_eq!(
        actual.trim_end(),
        expected.trim_end(),
        "run `cargo run -p guimaker_designer --example gen -- crates/guimaker_designer/src/generated_views.rs`"
    );
}

#[test]
fn every_reference_view_renders_like_the_preview() {
    let designs = reference_designs();
    assert_eq!(
        inspect(&designs[0].to_element()),
        inspect(&generated_views::view_0()),
        "view 0"
    );
    assert_eq!(
        inspect(&designs[1].to_element()),
        inspect(&generated_views::view_1()),
        "view 1"
    );
    assert_eq!(
        inspect(&designs[2].to_element()),
        inspect(&generated_views::view_2()),
        "view 2"
    );
}

#[test]
fn the_designer_view_is_lint_clean() {
    let findings = assert_clean(&designer_view(&Designer::default()), &Theme::dark());
    let blocking: Vec<_> = findings
        .iter()
        .filter(|finding| !matches!(finding.severity, Severity::Info))
        .collect();
    assert!(blocking.is_empty(), "{blocking:?}");
}
