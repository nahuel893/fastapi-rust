//! The path grammar is the same file in this crate and in `fastapi-rust`.

#[test]
fn the_two_copies_are_identical() {
    assert!(
        include_str!("../src/path_template.rs")
            == include_str!("../../fastapi-rust/src/path_template.rs"),
        "copy crates/fastapi-rust/src/path_template.rs over \
         crates/fastapi-rust-macros/src/path_template.rs, or the other way round"
    );
}
