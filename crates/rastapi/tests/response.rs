//! Responses: what a route answers, documented from its handler's return
//! type, through the public API.
//!
//! Documents are compared as exact text, so the order of statuses and keys is
//! part of what is checked.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use rastapi::{JsonSchema, Operation, OperationError, ResponseDoc, Schema};

/// The rendering of an operation that documents nothing: the bytes every
/// route had before responses were documented.
const OK: &str = r#"{"responses":{"200":{"description":"Successful Response"}}}"#;

fn json_u32() -> ResponseDoc {
    ResponseDoc::content("application/json", u32::schema())
}

const JSON_U32: &str = r#""content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":4294967295}}}"#;

// The `Operation` building blocks.

#[test]
fn an_operation_that_documents_nothing_renders_as_before() {
    assert_eq!(Operation::default().to_value().to_string(), OK);
}

#[test]
fn an_empty_200_renders_like_the_default() {
    let mut operation = Operation::default();
    operation.add_response(200, ResponseDoc::empty()).unwrap();

    assert_eq!(operation.to_value().to_string(), OK);
}

#[test]
fn a_documented_status_replaces_the_default_200() {
    let mut operation = Operation::default();
    operation.add_response(201, json_u32()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        format!(r#"{{"responses":{{"201":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
}

#[test]
fn statuses_render_in_ascending_order_with_their_descriptions() {
    let mut operation = Operation::default();
    operation
        .add_response(
            404,
            ResponseDoc::content("text/plain; charset=utf-8", JsonSchema::String),
        )
        .unwrap();
    operation.add_response(299, ResponseDoc::empty()).unwrap();
    operation.add_response(200, json_u32()).unwrap();
    operation.add_response(599, ResponseDoc::empty()).unwrap();
    operation.add_response(101, ResponseDoc::empty()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        concat!(
            r#"{"responses":{"#,
            r#""101":{"description":"Switching Protocols"},"#,
            r#""200":{"description":"Successful Response","content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":4294967295}}}},"#,
            r#""299":{"description":"Successful Response"},"#,
            r#""404":{"description":"Not Found","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}},"#,
            r#""599":{"description":"Additional Response"}}}"#,
        )
    );
}

#[test]
fn the_validation_entry_is_unchanged_and_sorted_among_the_others() {
    let mut operation = Operation::default();
    operation.may_fail_validation();
    operation.add_response(500, ResponseDoc::empty()).unwrap();
    operation.add_response(201, ResponseDoc::empty()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        concat!(
            r#"{"responses":{"#,
            r#""201":{"description":"Successful Response"},"#,
            r#""422":{"description":"Validation Error"},"#,
            r#""500":{"description":"Internal Server Error"}}}"#,
        )
    );
}

#[test]
fn a_422_the_handler_documents_is_kept_over_the_validation_entry() {
    let mut operation = Operation::default();
    operation.may_fail_validation();
    operation.add_response(422, json_u32()).unwrap();

    assert_eq!(
        operation.to_value()["responses"]["422"]["description"],
        "Unprocessable Entity"
    );
}

#[test]
fn the_same_response_documented_twice_is_accepted_once() {
    let mut operation = Operation::default();
    operation.add_response(200, json_u32()).unwrap();
    operation.add_response(200, json_u32()).unwrap();

    let expected =
        format!(r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}}}}}}"#);
    assert_eq!(operation.to_value().to_string(), expected);
}

#[test]
fn the_same_status_with_other_content_is_an_error_and_changes_nothing() {
    let mut operation = Operation::default();
    operation.add_response(200, json_u32()).unwrap();
    let before = operation.clone();

    assert_eq!(
        operation.add_response(200, ResponseDoc::content("text/plain", JsonSchema::String)),
        Err(OperationError::ConflictingResponse { status: 200 })
    );
    assert_eq!(
        operation.add_response(200, ResponseDoc::empty()),
        Err(OperationError::ConflictingResponse { status: 200 })
    );
    assert_eq!(operation, before);
}

#[test]
fn content_under_a_body_less_status_is_an_error() {
    for status in [100, 101, 199, 204, 205, 304] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.add_response(status, json_u32()),
            Err(OperationError::ResponseContentNotAllowed { status }),
            "status {status}"
        );
        assert_eq!(operation, Operation::default());
        operation
            .add_response(status, ResponseDoc::empty())
            .unwrap();
    }
}

#[test]
fn a_status_outside_100_to_999_is_an_error() {
    for status in [0, 99, 1000, u16::MAX] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.add_response(status, ResponseDoc::empty()),
            Err(OperationError::InvalidStatus { status })
        );
    }
    let mut operation = Operation::default();
    operation.add_response(100, ResponseDoc::empty()).unwrap();
    operation.add_response(999, ResponseDoc::empty()).unwrap();
}

#[test]
fn an_empty_response_content_type_is_an_error() {
    let mut operation = Operation::default();

    assert_eq!(
        operation.add_response(200, ResponseDoc::content("", JsonSchema::String)),
        Err(OperationError::EmptyResponseContentType { status: 200 })
    );
}

#[test]
fn with_status_moves_every_response_described_inside_to_the_status() {
    let mut operation = Operation::default();
    operation.add_response(404, ResponseDoc::empty()).unwrap();

    operation
        .with_status(201, |inner| {
            inner.add_response(200, json_u32())?;
            inner.may_fail_validation();
            Ok(())
        })
        .unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        format!(
            concat!(
                r#"{{"responses":{{"#,
                r#""201":{{"description":"Successful Response",{json}}},"#,
                r#""404":{{"description":"Not Found"}},"#,
                r#""422":{{"description":"Validation Error"}}}}}}"#,
            ),
            json = JSON_U32
        )
    );
}

#[test]
fn with_status_that_documents_nothing_adds_nothing() {
    let mut operation = Operation::default();

    operation.with_status(201, |_| Ok(())).unwrap();

    assert_eq!(operation.to_value().to_string(), OK);
}

#[test]
fn with_status_reports_conflicts_and_leaves_the_responses_unchanged() {
    let mut operation = Operation::default();
    operation.add_response(201, ResponseDoc::empty()).unwrap();
    let before = operation.clone();

    assert_eq!(
        operation.with_status(201, |inner| inner.add_response(200, json_u32())),
        Err(OperationError::ConflictingResponse { status: 201 })
    );
    assert_eq!(operation, before);
    assert_eq!(
        operation.with_status(204, |inner| inner.add_response(200, json_u32())),
        Err(OperationError::ResponseContentNotAllowed { status: 204 })
    );
    assert_eq!(operation, before);
    assert_eq!(
        operation.with_status(201, |_| Err(OperationError::DuplicateRequestBody)),
        Err(OperationError::DuplicateRequestBody)
    );
    assert_eq!(operation, before);
}

#[test]
fn response_errors_explain_themselves() {
    let messages = [
        OperationError::ConflictingResponse { status: 200 },
        OperationError::ResponseContentNotAllowed { status: 204 },
        OperationError::InvalidStatus { status: 1000 },
        OperationError::EmptyResponseContentType { status: 200 },
    ]
    .map(|error| error.to_string());

    assert_eq!(
        messages,
        [
            "the handler documents the 200 response twice, with different content",
            "the handler documents content for the 204 response, which has no body",
            "the handler documents the status 1000, which is not between 100 and 999",
            "the handler documents the 200 response with an empty content type",
        ]
    );
}
