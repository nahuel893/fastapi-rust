//! `#[derive(Schema)]`, through the public API: the document an app
//! publishes for derived types, and the requests it then accepts.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use fastapi_rust::{FastApi, Json, Method, RouteError, Schema, SchemaError};
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;

/// The FastAPI tutorial's `Item`, with the schema derived.
#[derive(Debug, Schema, Serialize, Deserialize)]
struct Item {
    name: String,
    description: Option<String>,
    price: f64,
    tax: Option<f64>,
}

/// The schema `Item` publishes.
const ITEM: &str = r#"{"type":"object","properties":{"name":{"type":"string"},"description":{"anyOf":[{"type":"string"},{"type":"null"}]},"price":{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308},"tax":{"anyOf":[{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308},{"type":"null"}]}},"required":["name","price"]}"#;

/// Answers the body it reads.
async fn echo<T: Serialize + Send>(Json(value): Json<T>) -> Json<T> {
    Json(value)
}

/// An app with one route, `POST /t`, that reads and answers a `T`.
fn app<T>() -> FastApi
where
    T: Schema + Serialize + DeserializeOwned + Send + 'static,
{
    FastApi::new().post("/t", echo::<T>)
}

/// Sends one request in-process and returns the status and the body.
async fn send(router: Router, request: Request<Body>) -> (StatusCode, String) {
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn post(router: Router, body: &str) -> (StatusCode, String) {
    let request = Request::post("/t")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    send(router, request).await
}

async fn document(router: Router) -> String {
    let request = Request::get("/openapi.json").body(Body::empty()).unwrap();
    let (status, body) = send(router, request).await;
    assert_eq!(status, StatusCode::OK);
    body
}

/// The whole document of `app::<T>()`, whose components are `components`.
fn expected_document(name: &str, components: &str) -> String {
    format!(
        r##"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"/t":{{"post":{{"requestBody":{{"content":{{"application/json":{{"schema":{{"$ref":"#/components/schemas/{name}"}}}}}},"required":true}},"responses":{{"200":{{"description":"Successful Response","content":{{"application/json":{{"schema":{{"$ref":"#/components/schemas/{name}"}}}}}}}},"422":{{"description":"Validation Error"}}}}}}}}}},"components":{{"schemas":{{{components}}}}}}}"##
    )
}

/// Asserts that `app::<T>()` behaves as the schema it publishes under `name`
/// says, with `full` a body that holds every published property, in order:
///
/// - the published properties are exactly the keys of `full`;
/// - `full` is accepted, and the answer holds only published properties,
///   every required one among them;
/// - `full` without one property is accepted exactly when that property is
///   not required.
async fn assert_agrees<T>(name: &str, full: &Value)
where
    T: Schema + Serialize + DeserializeOwned + Send + 'static,
{
    let router = app::<T>().into_router().unwrap();
    let document: Value = serde_json::from_str(&document(router.clone()).await).unwrap();
    let schema = &document["components"]["schemas"][name];
    let properties: Vec<String> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let required: Vec<String> = schema
        .get("required")
        .map(|required| serde_json::from_value(required.clone()).unwrap())
        .unwrap_or_default();
    let full = full.as_object().unwrap();
    assert_eq!(
        properties,
        full.keys().cloned().collect::<Vec<_>>(),
        "published properties"
    );

    let (status, body) = post(router.clone(), &Value::Object(full.clone()).to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    for key in answer.as_object().unwrap().keys() {
        assert!(
            properties.contains(key),
            "`{key}` is answered but not published"
        );
    }
    for key in &required {
        assert!(
            answer.get(key).is_some(),
            "required `{key}` is not answered"
        );
    }

    for key in &properties {
        let mut partial = full.clone();
        partial.remove(key);
        let (status, body) = post(router.clone(), &Value::Object(partial).to_string()).await;
        let accepted = status == StatusCode::OK;
        assert_eq!(
            accepted,
            !required.contains(key),
            "without `{key}`: {status} {body}"
        );
    }
}

// The design's phase B shape, as written there.

mod phase_b {
    use fastapi_rust::{FastApi, Json, Path, Schema};

    #[derive(Schema, serde::Deserialize, serde::Serialize)]
    struct Item {
        name: String,
        price: f64,
    }

    async fn read_item(Path(id): Path<u32>) -> Json<Item> {
        Json(Item {
            name: format!("Item {id}"),
            price: 9.5,
        })
    }

    pub(super) fn app() -> FastApi {
        FastApi::new().get("/items/{id}", read_item)
    }
}

#[tokio::test]
async fn the_phase_b_shape_of_the_design_serves_and_documents_the_item() {
    let router = phase_b::app().into_router().unwrap();

    let request = Request::get("/items/3").body(Body::empty()).unwrap();
    let (status, body) = send(router.clone(), request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"name":"Item 3","price":9.5}"#);

    let document: Value = serde_json::from_str(&document(router).await).unwrap();
    assert_eq!(
        document["paths"]["/items/{id}"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"],
        json!({"$ref": "#/components/schemas/Item"})
    );
    assert_eq!(
        document["components"]["schemas"]["Item"]["required"],
        json!(["name", "price"])
    );
}

// The generated code names everything by its full path.

mod no_imports {
    #[derive(fastapi_rust::Schema, serde::Serialize, serde::Deserialize)]
    pub(super) struct Tag {
        pub(super) label: String,
    }
}

#[tokio::test]
async fn the_derive_needs_no_import_but_the_macro_itself() {
    let body = document(app::<no_imports::Tag>().into_router().unwrap()).await;

    assert_eq!(
        body,
        expected_document(
            "Tag",
            r#""Tag":{"type":"object","properties":{"label":{"type":"string"}},"required":["label"]}"#
        )
    );
}

// A named-field struct.

#[tokio::test]
async fn a_derived_struct_is_published_once_under_components() {
    let body = document(app::<Item>().into_router().unwrap()).await;

    assert_eq!(
        body,
        expected_document("Item", &format!(r#""Item":{ITEM}"#))
    );
}

#[tokio::test]
async fn a_derived_struct_reads_what_its_schema_publishes() {
    let router = app::<Item>().into_router().unwrap();

    let (status, body) = post(router.clone(), r#"{"name":"Widget","price":9.99}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        r#"{"name":"Widget","description":null,"price":9.99,"tax":null}"#
    );

    let (status, body) = post(router, r#"{"name":"Widget"}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"detail":[{"type":"missing","loc":["body","price"],"msg":"Field required","input":{"name":"Widget"}}]}"#
    );

    assert_agrees::<Item>(
        "Item",
        &json!({"name": "Widget", "description": "A thing", "price": 9.99, "tax": 0.5}),
    )
    .await;
}

#[derive(Schema, Serialize, Deserialize)]
struct Empty {}

#[tokio::test]
async fn a_struct_without_fields_is_an_object_without_properties() {
    let router = app::<Empty>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document("Empty", r#""Empty":{"type":"object","properties":{}}"#)
    );
    assert_eq!(post(router, "{}").await, (StatusCode::OK, "{}".to_owned()));
}

// The derived impl is the impl a user writes by hand.

mod hand_written {
    use fastapi_rust::{Definitions, JsonSchema, ObjectSchema, Schema};
    use serde::{Deserialize, Serialize};

    /// The same struct as the derived `Item`, with the impl of step 6.
    #[derive(Serialize, Deserialize)]
    pub(super) struct Item {
        name: String,
        description: Option<String>,
        price: f64,
        tax: Option<f64>,
    }

    impl Schema for Item {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Item")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("Item", |definitions| {
                JsonSchema::Object(
                    ObjectSchema::new()
                        .required("name", definitions.schema_of::<String>())
                        .optional("description", definitions.schema_of::<Option<String>>())
                        .required("price", definitions.schema_of::<f64>())
                        .optional("tax", definitions.schema_of::<Option<f64>>()),
                )
            });
        }
    }
}

#[tokio::test]
async fn a_derived_impl_publishes_what_the_hand_written_impl_publishes() {
    use fastapi_rust::Definitions;

    let derived = document(app::<Item>().into_router().unwrap()).await;
    let hand_written = document(app::<hand_written::Item>().into_router().unwrap()).await;
    assert_eq!(derived, hand_written);

    let mut derived = Definitions::new();
    let mut hand_written = Definitions::new();
    assert_eq!(
        derived.schema_of::<Item>(),
        hand_written.schema_of::<hand_written::Item>()
    );
    assert_eq!(derived.finish(), hand_written.finish());
}

// Nested and recursive types: references, defined once.

#[derive(Schema, Serialize, Deserialize)]
struct Order {
    items: Vec<Item>,
    gift: Option<Item>,
}

#[tokio::test]
async fn a_field_of_a_derived_type_is_a_reference_to_its_definition() {
    let body = document(app::<Order>().into_router().unwrap()).await;

    assert_eq!(
        body,
        expected_document(
            "Order",
            &format!(
                r##""Item":{ITEM},"Order":{{"type":"object","properties":{{"items":{{"type":"array","items":{{"$ref":"#/components/schemas/Item"}}}},"gift":{{"anyOf":[{{"$ref":"#/components/schemas/Item"}},{{"type":"null"}}]}}}},"required":["items"]}}"##
            )
        )
    );
}

#[derive(Schema, Serialize, Deserialize)]
struct Node {
    name: String,
    children: Vec<Node>,
}

/// Two types that refer to each other.
#[derive(Schema, Serialize, Deserialize)]
struct Folder {
    files: Vec<File>,
}

#[derive(Schema, Serialize, Deserialize)]
struct File {
    parent: Option<Vec<Folder>>,
}

#[tokio::test]
async fn a_recursive_type_refers_to_its_own_definition() {
    let router = app::<Node>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document(
            "Node",
            r##""Node":{"type":"object","properties":{"name":{"type":"string"},"children":{"type":"array","items":{"$ref":"#/components/schemas/Node"}}},"required":["name","children"]}"##
        )
    );
    let body = r#"{"name":"a","children":[{"name":"b","children":[]}]}"#;
    assert_eq!(post(router, body).await, (StatusCode::OK, body.to_owned()));
}

#[tokio::test]
async fn types_that_refer_to_each_other_are_defined_once_each() {
    let body = document(app::<Folder>().into_router().unwrap()).await;

    assert_eq!(
        body,
        expected_document(
            "Folder",
            r##""File":{"type":"object","properties":{"parent":{"anyOf":[{"type":"array","items":{"$ref":"#/components/schemas/Folder"}},{"type":"null"}]}}},"Folder":{"type":"object","properties":{"files":{"type":"array","items":{"$ref":"#/components/schemas/File"}}},"required":["files"]}"##
        )
    );
}

// C3: two different types never share a name.

mod billing {
    #[derive(fastapi_rust::Schema, serde::Serialize, serde::Deserialize)]
    pub(super) struct Address {
        street: String,
    }
}

mod shipping {
    #[derive(fastapi_rust::Schema, serde::Serialize, serde::Deserialize)]
    pub(super) struct Address {
        city: String,
    }
}

#[derive(Schema, Serialize, Deserialize)]
struct Customer {
    billing: billing::Address,
    shipping: shipping::Address,
}

#[test]
fn two_derived_types_of_one_name_in_two_routes_reject_the_second_route() {
    let error = FastApi::new()
        .post("/billing", echo::<billing::Address>)
        .post("/shipping", echo::<shipping::Address>)
        .into_router()
        .unwrap_err();

    assert_eq!(
        error.errors(),
        [RouteError::InvalidSchema {
            method: Method::Post,
            path: "/shipping".to_owned(),
            error: SchemaError::NameConflict {
                name: "Address".to_owned()
            },
        }]
    );
}

#[test]
fn two_derived_types_of_one_name_in_one_type_reject_its_route() {
    let error = app::<Customer>().into_router().unwrap_err();

    assert_eq!(
        error.errors(),
        [RouteError::InvalidSchema {
            method: Method::Post,
            path: "/t".to_owned(),
            error: SchemaError::NameConflict {
                name: "Address".to_owned()
            },
        }]
    );
}

#[test]
fn a_derived_and_a_hand_written_type_of_one_name_clash_too() {
    let error = FastApi::new()
        .post("/derived", echo::<Item>)
        .post("/hand", echo::<hand_written::Item>)
        .into_router()
        .unwrap_err();

    assert_eq!(
        error.errors(),
        [RouteError::InvalidSchema {
            method: Method::Post,
            path: "/hand".to_owned(),
            error: SchemaError::NameConflict {
                name: "Item".to_owned()
            },
        }]
    );
}
