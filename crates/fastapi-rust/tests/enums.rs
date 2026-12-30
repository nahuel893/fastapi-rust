//! `#[derive(Schema)]` on enums without data, in every place a value comes
//! from. The errors were measured on FastAPI 0.165.

#![allow(clippy::unwrap_used, clippy::needless_pass_by_value)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use fastapi_rust::{
    Definitions, FastApi, Field, FromParam, Header, Json, ParamError, ParamValues, Params, Path,
    Query, Schema,
};
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Debug, Clone, Copy, PartialEq, Schema, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Color {
    Red,
    Green,
}

#[derive(Schema, Serialize, Deserialize)]
struct Item {
    color: Color,
    more: Vec<Color>,
    other: Option<Color>,
    count: u8,
}

struct Search {
    color: Color,
    colors: Vec<Color>,
    maybe: Option<Color>,
}

impl Params for Search {
    type Values = (Color, Vec<Color>, Option<Color>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("color").default(Color::Green),
            Field::new("colors"),
            Field::new("maybe"),
        )
    }

    fn from_values((color, colors, maybe): Self::Values) -> Self {
        Self {
            color,
            colors,
            maybe,
        }
    }
}

struct Shade(Color);

impl Params for Shade {
    type Values = (Color,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-color"),)
    }

    fn from_values((color,): Self::Values) -> Self {
        Self(color)
    }
}

fn app() -> Router {
    FastApi::new()
        .get("/path/{color}", |Path(color): Path<Color>| async move {
            Json(color)
        })
        .get("/query", |Query(search): Query<Search>| async move {
            Json(vec![
                Some(search.color),
                search.colors.first().copied(),
                search.maybe,
            ])
        })
        .get(
            "/header",
            |Header(Shade(color)): Header<Shade>| async move { Json(color) },
        )
        .post("/body", |Json(item): Json<Item>| async move { Json(item) })
        .into_router()
        .unwrap()
}

async fn send(request: Request<Body>) -> (StatusCode, Value) {
    let response = app().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

async fn get(path: &str) -> (StatusCode, Value) {
    send(Request::get(path).body(Body::empty()).unwrap()).await
}

fn refused(loc: Value, input: Value) -> Value {
    let expected = "'red' or 'green'";
    json!({
        "type": "enum",
        "loc": loc,
        "msg": format!("Input should be {expected}"),
        "input": input,
        "ctx": {"expected": expected},
    })
}

#[tokio::test]
async fn it_is_a_component_wherever_it_is_used() {
    let (_, document) = get("/openapi.json").await;
    let reference = json!({"$ref": "#/components/schemas/Color"});

    assert_eq!(
        document["components"]["schemas"]["Color"],
        json!({"type": "string", "enum": ["red", "green"]})
    );
    let item = &document["components"]["schemas"]["Item"]["properties"];
    assert_eq!(item["color"], reference);
    assert_eq!(item["more"]["items"], reference);
    let schema = |path: &str, index: usize| {
        document["paths"][path]["get"]["parameters"][index]["schema"].clone()
    };
    assert_eq!(schema("/path/{color}", 0), reference);
    assert_eq!(schema("/header", 0), reference);
    assert_eq!(schema("/query", 0)["default"], "green");
    assert_eq!(schema("/query", 1)["items"], reference);
}

#[tokio::test]
async fn it_is_read_from_every_place() {
    assert_eq!(get("/path/red").await, (StatusCode::OK, json!("red")));
    assert_eq!(
        get("/query?colors=red&maybe=green").await.1,
        json!(["green", "red", "green"])
    );
    assert_eq!(get("/query?color=red").await.1, json!(["red", null, null]));
    let header = Request::get("/header").header("x-color", "green");
    assert_eq!(
        send(header.body(Body::empty()).unwrap()).await.1,
        json!("green")
    );
}

#[tokio::test]
async fn any_other_text_is_the_error_of_fastapi() {
    let detail = |(status, body): (StatusCode, Value)| {
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        body["detail"].clone()
    };
    assert_eq!(
        detail(get("/path/Red").await),
        json!([refused(json!(["path", "color"]), json!("Red"))])
    );
    assert_eq!(
        detail(get("/query?color=x&colors=red&colors=&maybe=y").await),
        json!([
            refused(json!(["query", "color"]), json!("x")),
            refused(json!(["query", "colors", 1]), json!("")),
            refused(json!(["query", "maybe"]), json!("y")),
        ])
    );
}

#[tokio::test]
async fn a_body_reports_it_with_its_other_errors() {
    let body = json!({"color": 3, "more": ["red", null, {}], "other": "blue", "count": "x"});
    let request = Request::post("/body").header("content-type", "application/json");

    let (status, answer) = send(request.body(Body::from(body.to_string())).unwrap()).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let details = answer["detail"].as_array().unwrap();
    assert_eq!(
        details[..4],
        [
            refused(json!(["body", "color"]), json!(3)),
            refused(json!(["body", "more", 1]), Value::Null),
            refused(json!(["body", "more", 2]), json!({})),
            refused(json!(["body", "other"]), json!("blue")),
        ]
    );
    assert_eq!(details[4]["type"], "int_parsing");
    assert_eq!(details.len(), 5);
}

#[test]
fn the_values_are_written_as_python_does() {
    let expected = |values: &[&str]| {
        let error = ParamError::one_of(values);
        error.context().unwrap()["expected"].clone()
    };
    assert_eq!(expected(&["a"]), "'a'");
    assert_eq!(expected(&["a", "b", "c"]), "'a', 'b' or 'c'");
    assert_eq!(expected(&["it's"]), "\"it's\"");
    assert_eq!(expected(&["a'b\"c"]), "'a\\'b\"c'");
    assert_eq!(
        expected(&["a\\b\n\u{7f}é\u{2028}"]),
        "'a\\\\b\\n\\x7fé\\u2028'"
    );
}

/// The published values, the parser, the conversion to JSON and `serde`.
fn agree<T>(values: &[T])
where
    T: Schema + FromParam + Clone + Into<Value> + Serialize + DeserializeOwned + PartialEq,
{
    let mut definitions = Definitions::new();
    let _ = definitions.schema_of::<T>();
    let published = definitions.finish().unwrap()[0].1.to_value()["enum"].clone();
    let written: Vec<Value> = values
        .iter()
        .map(|value| serde_json::to_value(value).unwrap())
        .collect();
    assert_eq!(published, Value::from(written.clone()));
    for (value, written) in values.iter().zip(written) {
        assert_eq!(value.clone().into(), written);
        assert!(T::from_param(written.as_str().unwrap()).unwrap() == *value);
        assert!(serde_json::from_value::<T>(written).unwrap() == *value);
    }
}

macro_rules! rule {
    ($($rule:literal),*) => {$({
        #[derive(Clone, PartialEq, Schema, Serialize, Deserialize)]
        #[serde(rename_all = $rule)]
        enum Named {
            Red,
            DarkGreen,
            HTTPCode2,
            X_Y,
            r#Self_,
            #[serde(rename = "own Näme")]
            Own,
        }
        agree(&[
            Named::Red,
            Named::DarkGreen,
            Named::HTTPCode2,
            Named::X_Y,
            Named::Self_,
            Named::Own,
        ]);
    })*};
}

#[test]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
fn every_rename_rule_is_the_one_of_serde() {
    rule!(
        "lowercase",
        "UPPERCASE",
        "PascalCase",
        "camelCase",
        "snake_case",
        "SCREAMING_SNAKE_CASE",
        "kebab-case",
        "SCREAMING-KEBAB-CASE"
    );
    agree(&[Color::Red, Color::Green]);
}
