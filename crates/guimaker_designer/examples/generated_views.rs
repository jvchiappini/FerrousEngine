//! The generated reference views, compiled as an example target.
//!
//! The source below is included verbatim from `src/generated_views.rs`, so a
//! compiler error here is a codegen error.

include!("../src/generated_views.rs");

fn main() {
    let views = views();
    assert_eq!(views.len(), 3);
    println!("{} generated reference views compile", views.len());
}
