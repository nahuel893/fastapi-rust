//! Behavior of the path template parser (critical algorithm C1), through the
//! public API.
//!
//! The vectors marked "shared" are also checked in Lean, in
//! `proofs/RastapiProofs/PathTemplate.lean`.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use rastapi::{PathTemplate, PathTemplateError, Segment};

fn lit(text: &str) -> Segment {
    Segment::Literal(text.to_owned())
}

fn param(name: &str) -> Segment {
    Segment::Param(name.to_owned())
}

/// Parses `text`, checks the segments, and checks that printing gives the
/// text back.
fn assert_parses(text: &str, expected: &[Segment]) {
    let template = PathTemplate::parse(text).unwrap();

    assert_eq!(template.segments(), expected, "{text}");
    assert_eq!(template.to_string(), text);
}

fn assert_rejects(text: &str, expected: &PathTemplateError) {
    assert_eq!(PathTemplate::parse(text).as_ref(), Err(expected), "{text}");
}

// Grammar: what is accepted.

#[test]
fn root_is_one_empty_literal() {
    // shared vector
    assert_parses("/", &[lit("")]);
}

#[test]
fn literal_segments_are_split_on_slash() {
    assert_parses("/items/all", &[lit("items"), lit("all")]);
}

#[test]
fn a_parameter_fills_its_whole_segment() {
    // shared vector
    assert_parses("/items/{id}", &[lit("items"), param("id")]);
}

#[test]
fn empty_segments_are_kept() {
    // shared vector
    assert_parses("/a//b", &[lit("a"), lit(""), lit("b")]);
    assert_parses("/items/", &[lit("items"), lit("")]);
}

#[test]
fn parameter_names_may_use_letters_digits_and_underscores() {
    assert_parses(
        "/{_}/{A}/{item_id9}",
        &[param("_"), param("A"), param("item_id9")],
    );
}

#[test]
fn literals_may_use_every_allowed_punctuation_character() {
    assert_parses("/a-b._~!$&'()*+,;=:@", &[lit("a-b._~!$&'()*+,;=:@")]);
}

#[test]
fn colon_and_star_are_allowed_after_the_first_character() {
    assert_parses("/a:b/c*d", &[lit("a:b"), lit("c*d")]);
}

#[test]
fn param_names_lists_parameters_in_order() {
    let template = PathTemplate::parse("/users/{user_id}/items/{item_id}").unwrap();

    let names: Vec<&str> = template.param_names().collect();

    assert_eq!(names, ["user_id", "item_id"]);
}

#[test]
fn a_template_without_parameters_has_no_names() {
    let template = PathTemplate::parse("/items").unwrap();

    assert_eq!(template.param_names().count(), 0);
}

// Grammar: one test per rejected case, each with its own error variant.

#[test]
fn a_template_must_start_with_a_slash() {
    assert_rejects("", &PathTemplateError::MissingLeadingSlash);
    assert_rejects("items", &PathTemplateError::MissingLeadingSlash);
    assert_rejects("{id}", &PathTemplateError::MissingLeadingSlash);
}

#[test]
fn an_unclosed_brace_is_unbalanced() {
    assert_rejects(
        "/items/{id",
        &PathTemplateError::UnbalancedBrace {
            segment: "{id".to_owned(),
        },
    );
}

#[test]
fn a_closing_brace_without_opening_is_unbalanced() {
    assert_rejects(
        "/items/id}",
        &PathTemplateError::UnbalancedBrace {
            segment: "id}".to_owned(),
        },
    );
}

#[test]
fn nested_braces_are_unbalanced() {
    assert_rejects(
        "/{{id}}",
        &PathTemplateError::UnbalancedBrace {
            segment: "{{id}}".to_owned(),
        },
    );
}

#[test]
fn empty_braces_have_no_name() {
    assert_rejects("/items/{}", &PathTemplateError::EmptyParamName);
}

#[test]
fn a_fastapi_converter_is_an_invalid_name() {
    // shared vector
    assert_rejects(
        "/files/{file_path:path}",
        &PathTemplateError::InvalidParamName {
            name: "file_path:path".to_owned(),
        },
    );
}

#[test]
fn a_name_cannot_start_with_a_digit() {
    assert_rejects(
        "/{1st}",
        &PathTemplateError::InvalidParamName {
            name: "1st".to_owned(),
        },
    );
}

#[test]
fn a_name_cannot_hold_a_dash_or_a_space() {
    assert_rejects(
        "/{item-id}",
        &PathTemplateError::InvalidParamName {
            name: "item-id".to_owned(),
        },
    );
    assert_rejects(
        "/{item id}",
        &PathTemplateError::InvalidParamName {
            name: "item id".to_owned(),
        },
    );
}

#[test]
fn two_parameters_in_one_segment_are_mixed() {
    // shared vector
    assert_rejects(
        "/items/{a}-{b}",
        &PathTemplateError::MixedSegment {
            segment: "{a}-{b}".to_owned(),
        },
    );
}

#[test]
fn a_parameter_with_a_prefix_or_suffix_is_mixed() {
    assert_rejects(
        "/items/item-{id}",
        &PathTemplateError::MixedSegment {
            segment: "item-{id}".to_owned(),
        },
    );
    assert_rejects(
        "/items/{id}.json",
        &PathTemplateError::MixedSegment {
            segment: "{id}.json".to_owned(),
        },
    );
}

#[test]
fn a_parameter_name_cannot_repeat() {
    assert_rejects(
        "/{id}/items/{id}",
        &PathTemplateError::DuplicateParamName {
            name: "id".to_owned(),
        },
    );
}

#[test]
fn question_mark_and_hash_are_forbidden() {
    // shared vector
    assert_rejects("/x?y", &PathTemplateError::ForbiddenChar { character: '?' });
    assert_rejects("/x#y", &PathTemplateError::ForbiddenChar { character: '#' });
}

#[test]
fn percent_space_and_non_ascii_are_forbidden() {
    assert_rejects(
        "/a%20b",
        &PathTemplateError::ForbiddenChar { character: '%' },
    );
    assert_rejects("/a b", &PathTemplateError::ForbiddenChar { character: ' ' });
    assert_rejects(
        "/café",
        &PathTemplateError::ForbiddenChar { character: 'é' },
    );
}

#[test]
fn a_segment_cannot_start_with_colon_or_star() {
    // shared vector
    assert_rejects(
        "/:x",
        &PathTemplateError::ReservedPrefix {
            segment: ":x".to_owned(),
        },
    );
    assert_rejects(
        "/files/*rest",
        &PathTemplateError::ReservedPrefix {
            segment: "*rest".to_owned(),
        },
    );
}

#[test]
fn the_first_bad_segment_decides_the_error() {
    assert_rejects(
        "/x?y/{a",
        &PathTemplateError::ForbiddenChar { character: '?' },
    );
}

#[test]
fn every_error_explains_itself() {
    let cases = [
        (
            PathTemplateError::MissingLeadingSlash,
            "a path must start with `/`",
        ),
        (
            PathTemplateError::UnbalancedBrace {
                segment: "{id".to_owned(),
            },
            "unbalanced or misplaced brace in segment `{id`",
        ),
        (
            PathTemplateError::EmptyParamName,
            "a parameter needs a name between its braces",
        ),
        (
            PathTemplateError::InvalidParamName {
                name: "file_path:path".to_owned(),
            },
            "invalid parameter name `file_path:path`: a name starts with an ASCII \
             letter or `_` and continues with ASCII letters, digits or `_`",
        ),
        (
            PathTemplateError::MixedSegment {
                segment: "{a}-{b}".to_owned(),
            },
            "segment `{a}-{b}` mixes a parameter with other text; a parameter \
             must fill its whole segment",
        ),
        (
            PathTemplateError::DuplicateParamName {
                name: "id".to_owned(),
            },
            "parameter `id` appears more than once",
        ),
        (
            PathTemplateError::ForbiddenChar { character: ' ' },
            "character ' ' is not allowed in a path; use ASCII letters, digits \
             or -._~!$&'()*+,;=:@",
        ),
        (
            PathTemplateError::ReservedPrefix {
                segment: ":id".to_owned(),
            },
            "segment `:id` starts with `:` or `*`; write a parameter as `{name}`",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

// Property tests. Each one checks, on random inputs, the statement of the Lean
// theorem of the same name in `proofs/RastapiProofs/PathTemplate.lean`.

mod properties {
    use proptest::prelude::*;
    use rastapi::{PathTemplate, Segment};

    /// A valid literal: allowed characters only, not starting with `:` or
    /// `*`; may be empty.
    fn literal() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9._~!$&'()*+,;=:@-]{0,6}".prop_filter("reserved prefix", |text| {
            !text.starts_with(':') && !text.starts_with('*')
        })
    }

    fn segment() -> impl Strategy<Value = Segment> {
        prop_oneof![
            literal().prop_map(Segment::Literal),
            "[A-Za-z_][A-Za-z0-9_]{0,5}".prop_map(Segment::Param),
        ]
    }

    /// A well-formed template, as segments: at least one segment, valid
    /// literals and names, no repeated name.
    fn well_formed() -> impl Strategy<Value = Vec<Segment>> {
        prop::collection::vec(segment(), 1..7).prop_map(|segments| {
            let mut seen: Vec<String> = Vec::new();
            segments
                .into_iter()
                .map(|segment| match segment {
                    Segment::Param(mut name) => {
                        while seen.contains(&name) {
                            name.push('_');
                        }
                        seen.push(name.clone());
                        Segment::Param(name)
                    }
                    literal @ Segment::Literal(_) => literal,
                })
                .collect()
        })
    }

    /// Prints segments the way the Lean `print` does.
    fn print(segments: &[Segment]) -> String {
        let pieces: Vec<String> = segments
            .iter()
            .map(|segment| match segment {
                Segment::Literal(text) => text.clone(),
                Segment::Param(name) => format!("{{{name}}}"),
            })
            .collect();
        format!("/{}", pieces.join("/"))
    }

    /// Any text, text made of the grammar's special characters, and valid
    /// templates, so that both outcomes of `parse` are exercised.
    fn any_template_text() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            "[/a-z_{}:*?#% é0-9]{0,24}",
            well_formed().prop_map(|segments| print(&segments)),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Mirrors the Lean theorem `parse_print`: if `parse s = .ok t` then
        /// `print t = s`.
        #[test]
        fn parse_print(text in any_template_text()) {
            if let Ok(template) = PathTemplate::parse(&text) {
                prop_assert_eq!(template.to_string(), text);
            }
        }

        /// Mirrors the Lean theorem `print_parse`: if `t` is well formed then
        /// `parse (print t) = .ok t`.
        #[test]
        fn print_parse(segments in well_formed()) {
            let text = print(&segments);
            let template = PathTemplate::parse(&text);

            prop_assert_eq!(template.as_ref().map(PathTemplate::segments), Ok(segments.as_slice()));
            // The reference printer above is the one `Display` implements.
            prop_assert_eq!(template.map(|template| template.to_string()), Ok(text));
        }

        /// Mirrors the Lean theorem `parse_params_nodup`: if `parse s = .ok t`
        /// then the parameter names of `t` have no duplicates.
        #[test]
        fn parse_params_nodup(text in "(/(\\{[ab]\\}|[ab]?)){1,6}") {
            if let Ok(template) = PathTemplate::parse(&text) {
                let names: Vec<&str> = template.param_names().collect();
                for (index, name) in names.iter().enumerate() {
                    prop_assert!(!names[index + 1..].contains(name), "{text}");
                }
            }
        }
    }
}
