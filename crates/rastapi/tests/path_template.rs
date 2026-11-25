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
