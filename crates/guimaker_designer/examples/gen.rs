//! Writes the generated reference views to a file.
//!
//! ```text
//! cargo run -p guimaker_designer --example gen -- crates/guimaker_designer/src/generated_views.rs
//! ```

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "src/generated_views.rs".to_owned());
    let source =
        guimaker_designer::codegen::module(&guimaker_designer::design::reference_designs());
    std::fs::write(&path, source).expect("write the generated module");
    eprintln!("wrote {path}");
}
