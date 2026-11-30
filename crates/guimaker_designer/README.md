# guimaker_designer

The `GUIMaker` visual designer. It edits a small design model — a tree of
columns, rows, cards, text and buttons that holds **tokens, never geometry** —
and shows the component palette, a live preview rendered by the library itself,
an inspector for the selected node, and the `GUIMaker` builder code the model
emits.

```text
cargo run -p guimaker_designer --features window
```

## The model is the single source

`design::Design` and `design::Node` are the only document. `Node::to_element`
builds the preview and `codegen::node` writes the same builder calls, so what the
designer shows and what it emits cannot diverge.

```rust
use guimaker_designer::design::{Design, Kind, Node};
use guimaker_designer::codegen;

let design = Design::new(
    Node::container(Kind::Column, guimaker::theme::Spacing::S6, guimaker::theme::Spacing::S4)
        .with_child(Node::text("Hello").with_role(guimaker::theme::TypeRole::Title)),
);
let source = codegen::node(&design.root); // Element::column().pad(Spacing::S6)...
```

## Generated views

`codegen::module` wraps the three `design::reference_designs` in `view_0`,
`view_1`, `view_2` and `views()`. `src/generated_views.rs` is exactly that
output and is compiled twice: as a library module and by
`examples/generated_views.rs`. Regenerate it with

```text
cargo run -p guimaker_designer --example gen -- crates/guimaker_designer/src/generated_views.rs
```

The tests assert the checked-in file is byte-equal to `codegen::module`, that
each generated view renders identically to its `Design`, and that the designer's
own screen passes the design lint (no blocking findings).

## Scope

The palette covers the component kinds the library proves today, and the
inspector edits spacing and tone tokens. The remaining component catalogue,
click-selection on the canvas (the canvas itself is next), multi-element
documents and per-node text editing are recorded in
[the roadmap](../guimaker/docs/roadmap.md).
