//! `NamedPath`: path parameters by name, in handlers and in the dependencies
//! of routers.

#![allow(clippy::unwrap_used, clippy::panic)]

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use fastapi_rust::{
    ApiRouter, Depends, Endpoint, FastApi, Field, HttpError, NamedPath, OperationError,
    ParamValues, Params, Path, RouteError, dependency,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

macro_rules! one {
    ($name:ident, $ty:ty, $field:expr) => {
        // Some are only described.
        #[allow(dead_code)]
        struct $name($ty);

        impl Params for $name {
            type Values = ($ty,);

            fn fields() -> <Self::Values as ParamValues>::Fields {
                ($field,)
            }

            fn from_values((value,): Self::Values) -> Self {
                Self(value)
            }
        }
    };
}

one!(Org, u32, Field::new("org"));
one!(OrgText, String, Field::new("org"));
one!(Id, u8, Field::new("id"));
one!(Maybe, Option<u32>, Field::new("org"));
one!(Many, Vec<u32>, Field::new("org"));
one!(Defaulted, u32, Field::new("org").default(3));
one!(Big, u32, Field::new("org").gt(10));

const PATH: &str = "/orgs/{org}/users/{id}";

#[dependency]
async fn org(NamedPath(Org(org)): NamedPath<Org>) -> Result<u32, HttpError> {
    Ok(org)
}

async fn answer(app: FastApi, path: &str) -> (StatusCode, Value) {
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body).into_owned();
    let body = serde_json::from_slice(&body).unwrap_or(Value::from(text));
    (status, body)
}

fn refused(app: FastApi) -> OperationError {
    match app.into_router().unwrap_err().errors() {
        [RouteError::InvalidHandler { error, .. }] => error.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn one_of_several_parameters_is_read() {
    let app = || {
        FastApi::new().get(PATH, |NamedPath(Id(id)): NamedPath<Id>| async move {
            id.to_string()
        })
    };

    assert_eq!(answer(app(), "/orgs/x/users/7").await.1, json!(7));
    let (status, body) = answer(app(), "/orgs/x/users/300").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["detail"][0]["loc"], json!(["path", "id"]));

    // The one nobody reads is a string.
    let document = answer(app(), "/openapi.json").await.1;
    let parameters = &document["paths"][PATH]["get"]["parameters"];
    assert_eq!(parameters[0]["name"], "org");
    assert_eq!(parameters[0]["schema"], json!({"type": "string"}));
    assert_eq!(parameters[1]["name"], "id");
    assert_eq!(parameters[1]["in"], "path");
    assert_eq!(parameters[1]["required"], true);
    assert_eq!(parameters[1]["schema"]["maximum"], 255);
}

#[tokio::test]
async fn a_dependency_of_a_router_reads_its_prefix() {
    let app = || {
        let orgs = ApiRouter::new()
            .prefix("/orgs/{org}")
            .depends::<org>()
            .get(
                "",
                |Depends(org): Depends<org>| async move { org.to_string() },
            )
            .get(
                "/users/{id}",
                |Path((org, id)): Path<(u32, u8)>| async move { format!("{org} {id}") },
            );
        FastApi::new().include_router(orgs)
    };

    assert_eq!(answer(app(), "/orgs/5").await.1, json!(5));
    assert_eq!(answer(app(), "/orgs/5/users/6").await.1, json!("5 6"));
    // Read by both: the error is in the answer twice, as FastAPI does.
    let (status, body) = answer(app(), "/orgs/x/users/y").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let details = body["detail"].as_array().unwrap();
    let names: Vec<_> = details.iter().map(|d| d["loc"][1].clone()).collect();
    assert_eq!(names, ["org", "org", "id"]);

    let document = answer(app(), "/openapi.json").await.1;
    let parameters = document["paths"][PATH]["get"]["parameters"].clone();
    assert_eq!(parameters.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn text_is_decoded_as_path_does() {
    let app = || {
        FastApi::new().get(
            PATH,
            |NamedPath(OrgText(org)): NamedPath<OrgText>| async move { org },
        )
    };

    assert_eq!(answer(app(), "/orgs/a%20b/users/1").await.1, json!("a b"));
    // Not UTF-8, in the parameter that is read and in the other.
    assert_eq!(answer(app(), "/orgs/ok/users/%FF").await.1, json!("ok"));
    let (status, body) = answer(app(), "/orgs/%FF/users/1").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["detail"],
        json!([{
            "type": "string_unicode",
            "loc": ["path", "org"],
            "msg": "Input should be a valid string, unable to parse raw data as a unicode string",
            "input": "%FF",
        }])
    );
}

#[tokio::test]
async fn the_constraints_of_a_field_hold() {
    let app = || {
        FastApi::new().get(PATH, |NamedPath(Big(org)): NamedPath<Big>| async move {
            org.to_string()
        })
    };
    assert_eq!(answer(app(), "/orgs/11/users/1").await.1, json!(11));
    let body = answer(app(), "/orgs/10/users/1").await.1;
    assert_eq!(body["detail"][0]["type"], "greater_than");
}

#[test]
fn what_no_path_can_give_is_refused() {
    let unknown = FastApi::new().get("/x/{id}", |_: NamedPath<Org>| async { "" });
    let name = "org".to_owned();
    assert_eq!(
        refused(unknown),
        OperationError::UnknownPathParameter { name: name.clone() }
    );
    let expected = OperationError::PathParameterNotRequired { name };
    let maybe = FastApi::new().get(PATH, |_: NamedPath<Maybe>| async { "" });
    assert_eq!(refused(maybe), expected);
    let many = FastApi::new().get(PATH, |_: NamedPath<Many>| async { "" });
    assert_eq!(refused(many), expected);
    let defaulted = FastApi::new().get(PATH, |_: NamedPath<Defaulted>| async { "" });
    assert_eq!(refused(defaulted), expected);
}

#[test]
fn two_readers_must_agree() {
    let two = FastApi::new().get(PATH, |_: NamedPath<Org>, _: NamedPath<Id>| async { "" });
    assert!(two.into_router().is_ok());

    let twice = |app: FastApi| match refused(app) {
        OperationError::DuplicateParameter { name, .. } => assert_eq!(name, "org"),
        other => assert_eq!(other, OperationError::DuplicatePathExtractor),
    };
    twice(FastApi::new().get(PATH, |_: NamedPath<Org>, _: NamedPath<Org>| async { "" }));
    twice(FastApi::new().get(PATH, |_: Path<(u32, u8)>, _: NamedPath<Org>| async { "" }));
    twice(FastApi::new().get(PATH, |_: NamedPath<Org>, _: Path<(u32, u8)>| async { "" }));

    let by_name = FastApi::new().get(PATH, |_: Depends<org>, _: NamedPath<OrgText>| async { "" });
    assert!(matches!(
        refused(by_name),
        OperationError::ConflictingParameter { .. }
    ));
    let whole = FastApi::new().get(PATH, |_: Depends<org>, _: Path<(String, u8)>| async { "" });
    assert_eq!(refused(whole), OperationError::ConflictingPathParameters);
}

#[tokio::test]
async fn outside_the_router_it_is_a_500() {
    let handler = |NamedPath(Org(org)): NamedPath<Org>| async move { org.to_string() };
    let response = handler.call(Request::new(Body::empty())).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
