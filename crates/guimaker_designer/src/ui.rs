//! The designer's own screen and its editing model.
//!
//! The view is a pure function of [`Designer`], so the window and the headless
//! tests render the same tree. Editing is token-level: the palette appends a
//! kind, the inspector sets the selected node's spacing and tone.

use guimaker::prelude::*;

use crate::codegen;
use crate::design::{reference_designs, Design, Kind, Node};

/// One designer action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Msg {
    /// Selects the node at this pre-order index.
    Select(usize),
    /// Appends a text node to the selected container.
    AddText,
    /// Appends a button to the selected container.
    AddButton,
    /// Appends a card to the selected container.
    AddCard,
    /// Appends a row to the selected container.
    AddRow,
    /// Sets the selected node's padding.
    Pad(Spacing),
    /// Sets the selected node's gap.
    Gap(Spacing),
    /// Sets the selected text node's tone.
    Tone(Tone),
}

/// The designer's state.
#[derive(Clone, Debug)]
pub struct Designer {
    /// The designed view.
    pub design: Design,
    /// The selected node, as a pre-order index.
    pub selected: usize,
}

impl Default for Designer {
    fn default() -> Self {
        let mut designs = reference_designs();
        let design = designs.remove(0);
        Self {
            design,
            selected: 0,
        }
    }
}

/// A node by pre-order index.
fn find<'n>(node: &'n Node, target: usize, counter: &mut usize) -> Option<&'n Node> {
    if *counter == target {
        return Some(node);
    }
    *counter += 1;
    node.children
        .iter()
        .find_map(|child| find(child, target, counter))
}

/// A mutable node by pre-order index.
fn find_mut<'n>(node: &'n mut Node, target: usize, counter: &mut usize) -> Option<&'n mut Node> {
    if *counter == target {
        return Some(node);
    }
    *counter += 1;
    node.children
        .iter_mut()
        .find_map(|child| find_mut(child, target, counter))
}

/// The number of nodes in the tree.
fn count(node: &Node) -> usize {
    1 + node.children.iter().map(count).sum::<usize>()
}

impl Designer {
    /// The selected node.
    #[must_use]
    pub fn selected_node(&self) -> Option<&Node> {
        find(&self.design.root, self.selected, &mut 0)
    }

    /// Applies one action.
    pub fn apply(&mut self, message: Msg) {
        match message {
            Msg::Select(index) => {
                if index < count(&self.design.root) {
                    self.selected = index;
                }
            }
            Msg::AddText | Msg::AddButton | Msg::AddCard | Msg::AddRow => {
                let child = match message {
                    Msg::AddText => Node::text("New text"),
                    Msg::AddButton => Node::button("Button"),
                    Msg::AddCard => Node::container(Kind::Card, Spacing::S4, Spacing::S3),
                    _ => Node::container(Kind::Row, Spacing::S0, Spacing::S2),
                };
                if let Some(node) = find_mut(&mut self.design.root, self.selected, &mut 0) {
                    if node.kind.is_container() {
                        node.children.push(child);
                        return;
                    }
                }
                self.design.root.children.push(child);
            }
            Msg::Pad(pad) => {
                if let Some(node) = find_mut(&mut self.design.root, self.selected, &mut 0) {
                    node.pad = pad;
                }
            }
            Msg::Gap(gap) => {
                if let Some(node) = find_mut(&mut self.design.root, self.selected, &mut 0) {
                    node.gap = gap;
                }
            }
            Msg::Tone(tone) => {
                if let Some(node) = find_mut(&mut self.design.root, self.selected, &mut 0) {
                    node.tone = tone;
                }
            }
        }
    }

    /// The designer's screen.
    #[must_use]
    pub fn view(&self) -> Element<Msg> {
        designer_view(self)
    }
}

fn button(label: &str, message: Msg) -> Element<Msg> {
    text(label)
        .pad_x(Spacing::S2)
        .pad_y(Spacing::S1)
        .bg(ColorRole::SurfaceRaised)
        .radius(Radius::Sm)
        .tone(Tone::Default)
        .on_click(message)
}

fn spacing_row(make: impl Fn(Spacing) -> Msg) -> Element<Msg> {
    Element::row()
        .gap(Spacing::S1)
        .child(button("S2", make(Spacing::S2)))
        .child(button("S3", make(Spacing::S3)))
        .child(button("S4", make(Spacing::S4)))
        .child(button("S6", make(Spacing::S6)))
}

fn palette() -> Element<Msg> {
    Element::column()
        .width(SizeSpec::Px(220.0))
        .height(SizeSpec::Fill)
        .shrink(0.0)
        .gap(Spacing::S1)
        .pad(Spacing::S2)
        .bg(ColorRole::Surface)
        .child(
            text("Palette")
                .text_role(TypeRole::Overline)
                .tone(Tone::Muted),
        )
        .child(button("Text", Msg::AddText))
        .child(button("Button", Msg::AddButton))
        .child(button("Card", Msg::AddCard))
        .child(button("Row", Msg::AddRow))
        .child(
            text("Adds to selection.")
                .text_role(TypeRole::Caption)
                .tone(Tone::Faint)
                .width(SizeSpec::Fill),
        )
}

fn inspector(model: &Designer) -> Element<Msg> {
    let selected = model
        .selected_node()
        .map_or("none", |node| node.kind.label());
    let mut column = Element::column()
        .width(SizeSpec::Px(300.0))
        .height(SizeSpec::Fill)
        .shrink(0.0)
        .gap(Spacing::S2)
        .pad(Spacing::S2)
        .bg(ColorRole::Surface)
        .child(
            text("Inspector")
                .text_role(TypeRole::Overline)
                .tone(Tone::Muted),
        )
        .child(
            text(format!("Selected: {selected}"))
                .text_role(TypeRole::Label)
                .width(SizeSpec::Fill),
        );
    column = column
        .child(
            text("Padding")
                .text_role(TypeRole::Caption)
                .tone(Tone::Muted),
        )
        .child(spacing_row(Msg::Pad))
        .child(text("Gap").text_role(TypeRole::Caption).tone(Tone::Muted))
        .child(spacing_row(Msg::Gap))
        .child(text("Tone").text_role(TypeRole::Caption).tone(Tone::Muted))
        .child(
            Element::row()
                .gap(Spacing::S1)
                .child(button("Default", Msg::Tone(Tone::Default)))
                .child(button("Muted", Msg::Tone(Tone::Muted)))
                .child(button("Faint", Msg::Tone(Tone::Faint))),
        );
    column
}

fn code_panel(code: &str) -> Element<Msg> {
    Element::column()
        .height(SizeSpec::Fraction(0.24))
        .gap(Spacing::S1)
        .pad(Spacing::S2)
        .bg(ColorRole::Bg)
        .child(
            text("GUIMaker code")
                .text_role(TypeRole::Overline)
                .tone(Tone::Muted),
        )
        .child(
            Element::scroll(ScrollAxes::Both).child(
                text(code.to_owned())
                    .text_role(TypeRole::Code)
                    .tone(Tone::Default),
            ),
        )
}

/// The designer's screen for `model`.
#[must_use]
pub fn designer_view(model: &Designer) -> Element<Msg> {
    let code = codegen::node(&model.design.root);
    Element::column()
        .bg(ColorRole::Bg)
        .pad(Spacing::S2)
        .gap(Spacing::S2)
        .child(
            Element::row()
                .gap(Spacing::S2)
                .align(Align::Center)
                .child(
                    text("GUIMaker designer")
                        .text_role(TypeRole::Heading)
                        .tone(Tone::Default),
                )
                .child(Element::spacer())
                .child(
                    text("live preview · builder code")
                        .text_role(TypeRole::Caption)
                        .tone(Tone::Muted),
                ),
        )
        .child(
            Element::row()
                .grow()
                .gap(Spacing::S2)
                .child(palette())
                .child(
                    Element::column()
                        .grow()
                        .height(SizeSpec::Fill)
                        .gap(Spacing::S2)
                        .pad(Spacing::S4)
                        .bg(ColorRole::SurfaceSunken)
                        .child(model.design.to_element::<Msg>()),
                )
                .child(inspector(model)),
        )
        .child(code_panel(&code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inspector_edits_the_selected_node() {
        let mut designer = Designer::default();
        designer.apply(Msg::Pad(Spacing::S6));
        designer.apply(Msg::Gap(Spacing::S2));
        let root = &designer.design.root;
        assert_eq!(root.pad, Spacing::S6);
        assert_eq!(root.gap, Spacing::S2);
    }

    #[test]
    fn the_palette_appends_to_the_selected_container() {
        let mut designer = Designer::default();
        let before = designer.design.root.children.len();
        designer.apply(Msg::AddText);
        assert_eq!(designer.design.root.children.len(), before + 1);
    }

    #[test]
    fn selection_is_clamped_to_the_tree() {
        let mut designer = Designer::default();
        designer.apply(Msg::Select(usize::MAX));
        assert_eq!(designer.selected, 0);
    }
}
