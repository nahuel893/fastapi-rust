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

/// A type that holds one optional value of itself, behind a `Box`.
#[derive(Schema, Serialize, Deserialize)]
struct Link {
    name: String,
    next: Option<Box<Link>>,
}

#[tokio::test]
async fn a_type_that_boxes_itself_refers_to_its_own_definition() {
    let router = app::<Link>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document(
            "Link",
            r##""Link":{"type":"object","properties":{"name":{"type":"string"},"next":{"anyOf":[{"$ref":"#/components/schemas/Link"},{"type":"null"}]}},"required":["name"]}"##
        )
    );
    let body = r#"{"name":"a","next":{"name":"b","next":null}}"#;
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

// serde attributes: each supported one, checked against serde itself.

#[derive(Schema, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    first_name: String,
    #[serde(rename = "family")]
    surname: String,
    middle_name: Option<String>,
}

#[tokio::test]
async fn rename_and_rename_all_name_the_properties_as_serde_does() {
    let router = app::<Profile>().into_router().unwrap();

    assert_eq!(
        document(router).await,
        expected_document(
            "Profile",
            r#""Profile":{"type":"object","properties":{"firstName":{"type":"string"},"family":{"type":"string"},"middleName":{"anyOf":[{"type":"string"},{"type":"null"}]}},"required":["firstName","family"]}"#
        )
    );
    assert_agrees::<Profile>(
        "Profile",
        &json!({"firstName": "Ada", "family": "Lovelace", "middleName": "King"}),
    )
    .await;
}

/// One struct per rule of `rename_all`, with field names that tell the
/// rules apart, a raw identifier among them.
macro_rules! renamed {
    ($($ident:ident => $rule:literal,)*) => {$(
        #[derive(Schema, Serialize, Deserialize)]
        #[serde(rename_all = $rule)]
        struct $ident {
            user_id: bool,
            x: bool,
            r#type: bool,
            http2_ok_: bool,
        }

        impl $ident {
            fn sample() -> Self {
                Self { user_id: true, x: true, r#type: true, http2_ok_: true }
            }
        }
    )*};
}

renamed! {
    Lower => "lowercase",
    Upper => "UPPERCASE",
    Pascal => "PascalCase",
    Camel => "camelCase",
    Snake => "snake_case",
    ScreamingSnake => "SCREAMING_SNAKE_CASE",
    Kebab => "kebab-case",
    ScreamingKebab => "SCREAMING-KEBAB-CASE",
}

/// What serde writes for `value`: the body the schema must describe.
fn written(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[tokio::test]
async fn every_rename_all_rule_names_the_properties_as_serde_does() {
    assert_agrees::<Lower>("Lower", &written(&Lower::sample())).await;
    assert_agrees::<Upper>("Upper", &written(&Upper::sample())).await;
    assert_agrees::<Pascal>("Pascal", &written(&Pascal::sample())).await;
    assert_agrees::<Camel>("Camel", &written(&Camel::sample())).await;
    assert_agrees::<Snake>("Snake", &written(&Snake::sample())).await;
    assert_agrees::<ScreamingSnake>("ScreamingSnake", &written(&ScreamingSnake::sample())).await;
    assert_agrees::<Kebab>("Kebab", &written(&Kebab::sample())).await;
    assert_agrees::<ScreamingKebab>("ScreamingKebab", &written(&ScreamingKebab::sample())).await;

    // The names themselves, so that a rule both sides get wrong is caught.
    assert_eq!(
        written(&Camel::sample()),
        json!({"userId": true, "x": true, "type": true, "http2Ok": true})
    );
    assert_eq!(
        written(&ScreamingKebab::sample()),
        json!({"USER-ID": true, "X": true, "TYPE": true, "HTTP2-OK-": true})
    );
}

mod invoice {
    /// Named after the container's `rename`, so it does not clash with
    /// `billing::Address`.
    #[derive(fastapi_rust::Schema, serde::Serialize, serde::Deserialize)]
    #[serde(rename = "InvoiceAddress")]
    pub(super) struct Address {
        street: String,
    }
}

#[tokio::test]
async fn the_container_rename_is_the_component_name() {
    assert_eq!(
        document(app::<invoice::Address>().into_router().unwrap()).await,
        expected_document(
            "InvoiceAddress",
            r#""InvoiceAddress":{"type":"object","properties":{"street":{"type":"string"}},"required":["street"]}"#
        )
    );

    let router = FastApi::new()
        .post("/billing", echo::<billing::Address>)
        .post("/invoice", echo::<invoice::Address>)
        .into_router()
        .unwrap();
    let document: Value = serde_json::from_str(&document(router).await).unwrap();
    let names: Vec<&String> = document["components"]["schemas"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(names, ["Address", "InvoiceAddress"]);
}

fn ten() -> u8 {
    10
}

#[derive(Schema, Serialize, Deserialize)]
struct Settings {
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default = "ten")]
    limit: u8,
}

#[tokio::test]
async fn a_field_with_a_default_is_optional() {
    let router = app::<Settings>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document(
            "Settings",
            r#""Settings":{"type":"object","properties":{"name":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}},"limit":{"type":"integer","minimum":0,"maximum":255}},"required":["name"]}"#
        )
    );
    assert_eq!(
        post(router, r#"{"name":"a"}"#).await,
        (
            StatusCode::OK,
            r#"{"name":"a","tags":[],"limit":10}"#.to_owned()
        )
    );
    assert_agrees::<Settings>("Settings", &json!({"name": "a", "tags": ["b"], "limit": 3})).await;
}

#[derive(Default, Schema, Serialize, Deserialize)]
#[serde(default)]
struct Filters {
    query: String,
    archived: bool,
}

#[tokio::test]
async fn a_container_default_makes_every_field_optional() {
    let router = app::<Filters>().into_router().unwrap();

    assert_eq!(
        document(router).await,
        expected_document(
            "Filters",
            r#""Filters":{"type":"object","properties":{"query":{"type":"string"},"archived":{"type":"boolean"}}}"#
        )
    );
    assert_agrees::<Filters>("Filters", &json!({"query": "a", "archived": true})).await;
}

#[derive(Schema, Serialize, Deserialize)]
struct Session {
    user: String,
    #[serde(skip)]
    #[allow(dead_code)]
    cache: Vec<u8>,
}

#[tokio::test]
async fn a_skipped_field_is_not_published() {
    let router = app::<Session>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document(
            "Session",
            r#""Session":{"type":"object","properties":{"user":{"type":"string"}},"required":["user"]}"#
        )
    );
    // Sent anyway, it is ignored, as any key the schema does not list.
    assert_eq!(
        post(router, r#"{"user":"a","cache":[1]}"#).await,
        (StatusCode::OK, r#"{"user":"a"}"#.to_owned())
    );
    assert_agrees::<Session>("Session", &json!({"user": "a"})).await;
}

#[derive(Schema, Serialize, Deserialize)]
struct Note {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
}

#[tokio::test]
async fn skip_serializing_if_is_accepted_on_an_optional_field() {
    let router = app::<Note>().into_router().unwrap();

    assert_eq!(
        document(router.clone()).await,
        expected_document(
            "Note",
            r#""Note":{"type":"object","properties":{"text":{"type":"string"},"author":{"anyOf":[{"type":"string"},{"type":"null"}]}},"required":["text"]}"#
        )
    );
    assert_eq!(
        post(router, r#"{"text":"a"}"#).await,
        (StatusCode::OK, r#"{"text":"a"}"#.to_owned())
    );
    assert_agrees::<Note>("Note", &json!({"text": "a", "author": "b"})).await;
}

// Optional or required: decided by the field's type, as serde decides it,
// whatever the spelling.

/// A type named `Option` that is not `std`'s: serde requires it.
mod fake_option {
    use fastapi_rust::{JsonSchema, Schema};
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize)]
    pub(super) struct Option<T>(pub(super) T);

    impl<T: Schema> Schema for Option<T> {
        fn schema() -> JsonSchema {
            T::schema()
        }
    }
}

/// Aliases, one of `Option` under another name, one of `Vec` named `Option`.
mod aliases {
    pub(super) type Maybe<T> = std::option::Option<T>;
    pub(super) type Option<T> = Vec<T>;
}

// serde's derive copies the parentheses into its own code, so the lint is
// allowed for the module, not only the struct. The double box is on purpose.
#[allow(unused_parens, clippy::redundant_allocation)]
mod spellings {
    use super::{Deserialize, Schema, Serialize, aliases, fake_option};

    #[derive(Schema, Serialize, Deserialize)]
    pub(super) struct Spellings {
        boxed: Box<Option<String>>,
        boxed_twice: Box<Box<Option<u8>>>,
        parenthesized: ((Option<String>)),
        raw: std::option::r#Option<String>,
        maybe: aliases::Maybe<bool>,
        fake: fake_option::Option<String>,
        vec_named_option: aliases::Option<bool>,
    }
}
use spellings::Spellings;

/// A field whose type a `macro_rules!` passes in, which reaches the derive
/// wrapped in an invisible group.
macro_rules! with_field {
    ($name:ident, $ty:ty) => {
        #[derive(Schema, Serialize, Deserialize)]
        pub(super) struct $name {
            note: $ty,
        }
    };
}

#[allow(unused_parens)]
mod from_macro {
    use super::{Deserialize, Schema, Serialize};

    with_field!(FromMacro, (Option<String>));
}
use from_macro::FromMacro;

#[tokio::test]
async fn a_field_is_optional_exactly_when_serde_reads_it_missing() {
    let router = app::<Spellings>().into_router().unwrap();
    let document: Value = serde_json::from_str(&document(router).await).unwrap();

    assert_eq!(
        document["components"]["schemas"]["Spellings"]["required"],
        json!(["fake", "vec_named_option"])
    );
    assert_agrees::<Spellings>(
        "Spellings",
        &json!({
            "boxed": "a",
            "boxed_twice": 1,
            "parenthesized": "b",
            "raw": "c",
            "maybe": true,
            "fake": "d",
            "vec_named_option": [true],
        }),
    )
    .await;
    assert_agrees::<FromMacro>("FromMacro", &json!({"note": "a"})).await;
}

#[derive(Schema, Serialize, Deserialize)]
struct BoxedNote {
    #[serde(skip_serializing_if = "is_boxed_none")]
    note: Box<Option<String>>,
}

#[allow(clippy::borrowed_box)]
fn is_boxed_none(value: &Box<Option<String>>) -> bool {
    value.is_none()
}

#[tokio::test]
async fn skip_serializing_if_is_accepted_on_any_optional_type() {
    let router = app::<BoxedNote>().into_router().unwrap();

    assert_eq!(post(router, "{}").await, (StatusCode::OK, "{}".to_owned()));
    assert_agrees::<BoxedNote>("BoxedNote", &json!({"note": "a"})).await;
}

/// A struct with one field of type `T`, to ask serde whether it reads `{}`.
#[derive(Deserialize)]
struct Holder<T> {
    #[allow(dead_code)]
    field: T,
}

/// True when serde reads an object without the field as a `Holder<T>`.
fn serde_reads_missing<T: DeserializeOwned>() -> bool {
    serde_json::from_str::<Holder<T>>("{}").is_ok()
}

#[test]
fn the_optional_constant_of_every_built_in_type_agrees_with_serde() {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {$(
            assert_eq!(
                <$ty as Schema>::OPTIONAL,
                serde_reads_missing::<$ty>(),
                "{}",
                stringify!($ty)
            );
        )*};
    }

    check!(
        bool,
        i8,
        i16,
        i32,
        i64,
        isize,
        u8,
        u16,
        u32,
        u64,
        usize,
        f32,
        f64,
        String,
        Value,
        Vec<u8>,
        Vec<Option<u8>>,
        Option<u8>,
        Option<Option<u8>>,
        Option<Vec<u8>>,
        Box<u8>,
        Box<Option<u8>>,
        Box<Box<Option<u8>>>,
        Option<Box<u8>>,
        Item,
        Option<Item>,
    );
}

/// A deprecated model, and one that holds it under `#[allow(deprecated)]`
/// on the field: both derive without a warning. `Holds` derives only
/// `Schema`, because serde's derive allows `deprecated` only when the struct
/// itself mentions it.
#[deny(deprecated)]
mod deprecated {
    #[deprecated(since = "0.1.0")]
    #[derive(fastapi_rust::Schema, serde::Serialize, serde::Deserialize)]
    pub(super) struct Old {
        pub(super) name: String,
    }

    #[derive(fastapi_rust::Schema)]
    pub(super) struct Holds {
        #[allow(deprecated, dead_code)]
        pub(super) old: Old,
    }
}

#[test]
fn a_deprecated_model_derives_without_a_warning() {
    let mut definitions = fastapi_rust::Definitions::new();

    assert_eq!(
        definitions.schema_of::<deprecated::Holds>(),
        fastapi_rust::JsonSchema::reference("Holds")
    );
    let components: Vec<(String, String)> = definitions
        .finish()
        .unwrap()
        .into_iter()
        .map(|(name, schema)| (name, schema.to_value().to_string()))
        .collect();
    assert_eq!(
        components,
        [
            (
                "Holds".to_owned(),
                r##"{"type":"object","properties":{"old":{"$ref":"#/components/schemas/Old"}},"required":["old"]}"##.to_owned()
            ),
            (
                "Old".to_owned(),
                r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}"#.to_owned()
            ),
        ]
    );
}

/// A line of a basket, written by hand: its quantity is 1 to 10.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Line {
    qty: u8,
}

impl Line {
    fn qty_rules() -> fastapi_rust::Constraints {
        fastapi_rust::Constraints::new().ge(1).le(10)
    }
}

impl Schema for Line {
    fn schema() -> fastapi_rust::JsonSchema {
        fastapi_rust::JsonSchema::reference("Line")
    }

    fn definitions(definitions: &mut fastapi_rust::Definitions) {
        definitions.define::<Self>("Line", |definitions| {
            fastapi_rust::JsonSchema::Object(fastapi_rust::ObjectSchema::new().required(
                "qty",
                Self::qty_rules().apply(definitions.schema_of::<u8>()),
            ))
        });
    }

    fn validate(&self, at: fastapi_rust::At<'_>, errors: &mut Vec<fastapi_rust::ErrorDetail>) {
        Self::qty_rules().check(&self.qty, at.key("qty"), errors);
    }
}

/// A derived struct holding constrained values, under renamed keys, inside
/// a `Vec`, an `Option` and a `Box`; and a skipped one, never read.
#[derive(Debug, Schema, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Basket {
    #[serde(rename = "lines")]
    items: Vec<Line>,
    best_line: Option<Box<Line>>,
    // Never read: the point is that it is not checked either.
    #[allow(dead_code)]
    #[serde(skip)]
    scratch: Line,
}

#[tokio::test]
async fn a_derived_struct_checks_the_constraints_of_its_fields() {
    let router = || app::<Basket>().into_router().unwrap();

    assert_eq!(
        post(
            router(),
            r#"{"lines": [{"qty": 1}, {"qty": 0}], "bestLine": {"qty": 11}}"#
        )
        .await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"detail":[{"type":"greater_than_equal","loc":["body","lines",1,"qty"],"msg":"Input should be greater than or equal to 1","input":0,"ctx":{"ge":1}},{"type":"less_than_equal","loc":["body","bestLine","qty"],"msg":"Input should be less than or equal to 10","input":11,"ctx":{"le":10}}]}"#
                .to_owned()
        )
    );
    // The skipped field holds a `Line` of quantity 0, which is not checked.
    assert_eq!(
        post(router(), r#"{"lines": [{"qty": 1}], "bestLine": null}"#).await,
        (
            StatusCode::OK,
            r#"{"lines":[{"qty":1}],"bestLine":null}"#.to_owned()
        )
    );
}
