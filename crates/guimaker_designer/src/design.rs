//! The designer's document: a small tree of containers, text and buttons.
//!
//! The tree holds design tokens only — spacing, type roles, tones — never a
//! rectangle. The preview and the codegen both read this one model, so what the
//! designer shows and what it emits cannot diverge.

use guimaker::prelude::{text, ColorRole, Element, Radius, Spacing, Tone, TypeRole};

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A vertical stack with the page background.
    Column,
    /// A horizontal stack.
    Row,
    /// A raised surface with the card radius.
    Card,
    /// A measured text run in a type role and tone.
    Text,
    /// A filled accent action.
    Button,
}

impl Kind {
    /// The name shown in the palette and the inspector.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Column => "Column",
            Self::Row => "Row",
            Self::Card => "Card",
            Self::Text => "Text",
            Self::Button => "Button",
        }
    }

    /// Whether this node can hold children.
    #[must_use]
    pub fn is_container(self) -> bool {
        matches!(self, Self::Column | Self::Row | Self::Card)
    }
}

/// One node of the designed view.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What the node is.
    pub kind: Kind,
    /// The text of a text or button node; empty for containers.
    pub text: String,
    /// The type role of a text node.
    pub role: TypeRole,
    /// The colour tone of a text node.
    pub tone: Tone,
    /// Padding around a container.
    pub pad: Spacing,
    /// Gap between a container's children.
    pub gap: Spacing,
    /// Children, in draw order.
    pub children: Vec<Node>,
}

impl Node {
    /// A container of `kind` with spacing tokens.
    #[must_use]
    pub fn container(kind: Kind, pad: Spacing, gap: Spacing) -> Self {
        Self {
            kind,
            text: String::new(),
            role: TypeRole::Body,
            tone: Tone::Default,
            pad,
            gap,
            children: Vec::new(),
        }
    }

    /// A body text run.
    #[must_use]
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            kind: Kind::Text,
            text: content.into(),
            role: TypeRole::Body,
            tone: Tone::Default,
            pad: Spacing::S0,
            gap: Spacing::S0,
            children: Vec::new(),
        }
    }

    /// An accent-filled button.
    #[must_use]
    pub fn button(label: impl Into<String>) -> Self {
        Self {
            kind: Kind::Button,
            text: label.into(),
            role: TypeRole::Body,
            tone: Tone::OnAccentFill,
            pad: Spacing::S0,
            gap: Spacing::S0,
            children: Vec::new(),
        }
    }

    /// Appends a child.
    #[must_use]
    pub fn with_child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    /// Sets the text node's type role.
    #[must_use]
    pub fn with_role(mut self, role: TypeRole) -> Self {
        self.role = role;
        self
    }

    /// Sets the text node's tone.
    #[must_use]
    pub fn with_tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Builds this node as a `GUIMaker` element in an arbitrary message type.
    ///
    /// The mapping is the same one [`crate::codegen`] writes out, so the
    /// preview and the generated source draw the same tree.
    #[must_use]
    pub fn to_element<Msg: Clone>(&self) -> Element<Msg> {
        match self.kind {
            Kind::Column => {
                let mut element = Element::column()
                    .pad(self.pad)
                    .gap(self.gap)
                    .bg(ColorRole::Bg);
                for child in &self.children {
                    element = element.child(child.to_element());
                }
                element
            }
            Kind::Card => {
                let mut element = Element::column()
                    .pad(self.pad)
                    .gap(self.gap)
                    .bg(ColorRole::Surface)
                    .radius(Radius::Md);
                for child in &self.children {
                    element = element.child(child.to_element());
                }
                element
            }
            Kind::Row => {
                let mut element = Element::row().gap(self.gap);
                for child in &self.children {
                    element = element.child(child.to_element());
                }
                element
            }
            Kind::Text => text(self.text.clone()).text_role(self.role).tone(self.tone),
            Kind::Button => text(self.text.clone())
                .pad_x(Spacing::S4)
                .pad_y(Spacing::S2)
                .bg(ColorRole::AccentFill)
                .radius(Radius::Sm)
                .tone(Tone::OnAccentFill),
        }
    }
}

/// A designed view.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    /// The root node.
    pub root: Node,
}

impl Design {
    /// A design rooted at `root`.
    #[must_use]
    pub fn new(root: Node) -> Self {
        Self { root }
    }

    /// Builds the view as a `GUIMaker` element.
    #[must_use]
    pub fn to_element<Msg: Clone>(&self) -> Element<Msg> {
        self.root.to_element()
    }
}

/// Three reference views: the codegen tests and `src/generated_views.rs` use
/// them, and the designer opens on the first.
#[must_use]
pub fn reference_designs() -> Vec<Design> {
    let settings = Design::new(
        Node::container(Kind::Column, Spacing::S6, Spacing::S4)
            .with_child(Node::text("Settings").with_role(TypeRole::Title))
            .with_child(
                Node::container(Kind::Card, Spacing::S4, Spacing::S3)
                    .with_child(Node::text("Body").with_tone(Tone::Muted))
                    .with_child(Node::button("Save")),
            ),
    );
    let toolbar = Design::new(
        Node::container(Kind::Row, Spacing::S0, Spacing::S2)
            .with_child(Node::text("A"))
            .with_child(Node::text("B").with_tone(Tone::Muted))
            .with_child(Node::button("OK")),
    );
    let empty = Design::new(
        Node::container(Kind::Column, Spacing::S4, Spacing::S2)
            .with_child(Node::text("Empty state").with_role(TypeRole::Title))
            .with_child(Node::text("Nothing here yet").with_tone(Tone::Faint)),
    );
    vec![settings, toolbar, empty]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reference_design_has_a_root() {
        let designs = reference_designs();
        assert_eq!(designs.len(), 3);
        assert!(designs.iter().all(|design| design.root.kind.is_container()));
    }

    #[test]
    fn a_container_keeps_its_children_in_order() {
        let node = Node::container(Kind::Row, Spacing::S0, Spacing::S2)
            .with_child(Node::text("first"))
            .with_child(Node::text("second"));
        assert_eq!(node.children[0].text, "first");
        assert_eq!(node.children[1].text, "second");
    }
}
