//! The route attributes (`#[get]`, `#[post]`, ...), through the public API:
//! a route they declare is the route `FastApi::get` and friends register
//! by hand, in the document and in every answer.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use fastapi_rust::{
    FastApi, Json, Method, Path, RouteError, Schema, delete, get, patch, post, put,
};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tower::ServiceExt;

#[derive(Schema, Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
}

/// Reads one item.
#[get("/items/{id}")]
async fn read_item(Path(id): Path<u32>) -> String {
    format!("item {id}")
}

#[post("/items")]
async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

#[put("/items/{id}")]
async fn replace_item(Path(id): Path<u32>, Json(item): Json<Item>) -> String {
    format!("replaced {id} with {}", item.name)
}

#[patch("/items/{id}")]
async fn update_item(Path(id): Path<u32>) -> String {
    format!("updated {id}")
}

#[delete("/items/{id}")]
async fn delete_item(Path(id): Path<u32>) -> String {
    format!("deleted {id}")
}

/// Handlers in a module of their own, registered from outside it.
mod handlers {
    use fastapi_rust::get;

    #[get("/health")]
    pub(crate) async fn health() -> &'static str {
        "ok"
    }

    /// Named like the argument of the generated `register`.
    #[get("/app")]
    pub(crate) async fn app() -> &'static str {
        "app"
    }
}

fn by_macro() -> FastApi {
    FastApi::new()
        .add_route::<read_item>()
        .add_route::<create_item>()
        .add_route::<replace_item>()
        .add_route::<update_item>()
        .add_route::<delete_item>()
}

fn by_hand() -> FastApi {
    FastApi::new()
        .get("/items/{id}", read_item)
        .post("/items", create_item)
        .put("/items/{id}", replace_item)
        .patch("/items/{id}", update_item)
        .delete("/items/{id}", delete_item)
}

/// Sends one request in-process and returns the status and the body.
async fn send(router: Router, request: Request<Body>) -> (StatusCode, String) {
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn request(method: &str, uri: &str, body: Option<&str>) -> Request<Body> {
    let builder = Request::builder().method(method).uri(uri);
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

/// The operations of a document without what comes from the name and the
/// comments of the function, which a route by hand does not have.
fn unnamed(document: &str) -> Value {
    let mut document: Value = serde_json::from_str(document).unwrap();
    let paths = document["paths"].as_object_mut().unwrap();
    for operation in paths
        .values_mut()
        .flat_map(|path| path.as_object_mut().unwrap().values_mut())
    {
        for field in ["summary", "description", "operationId"] {
            operation.as_object_mut().unwrap().remove(field);
        }
    }
    document
}

#[tokio::test]
async fn a_declared_route_publishes_the_document_of_the_hand_written_route() {
    let by_macro = send(
        by_macro().into_router().unwrap(),
        request("GET", "/openapi.json", None),
    )
    .await;
    let by_hand = send(
        by_hand().into_router().unwrap(),
        request("GET", "/openapi.json", None),
    )
    .await;

    assert_eq!(unnamed(&by_macro.1), unnamed(&by_hand.1));
    let document: Value = serde_json::from_str(&by_macro.1).unwrap();
    let methods = |path: &str| -> Vec<String> {
        document["paths"][path]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(methods("/items"), ["post"]);
    assert_eq!(methods("/items/{id}"), ["get", "put", "delete", "patch"]);
}

#[tokio::test]
async fn a_declared_route_answers_as_the_hand_written_route() {
    let item = r#"{"name":"Foo","price":3.5}"#;
    let cases = [
        ("GET", "/items/3", None, StatusCode::OK),
        ("GET", "/items/abc", None, StatusCode::UNPROCESSABLE_ENTITY),
        ("HEAD", "/items/3", None, StatusCode::OK),
        ("POST", "/items", Some(item), StatusCode::OK),
        (
            "POST",
            "/items",
            Some(r#"{"name":"Foo"}"#),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        ("PUT", "/items/3", Some(item), StatusCode::OK),
        (
            "PUT",
            "/items/abc",
            Some("{}"),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        ("PATCH", "/items/3", None, StatusCode::OK),
        ("DELETE", "/items/3", None, StatusCode::OK),
        ("DELETE", "/items", None, StatusCode::METHOD_NOT_ALLOWED),
    ];

    for (method, uri, body, status) in cases {
        let by_macro = send(
            by_macro().into_router().unwrap(),
            request(method, uri, body),
        )
        .await;
        let by_hand = send(by_hand().into_router().unwrap(), request(method, uri, body)).await;

        assert_eq!(by_macro.0, status, "{method} {uri}: {}", by_macro.1);
        assert_eq!(by_macro, by_hand, "{method} {uri}");
    }
}

#[tokio::test]
async fn the_annotated_function_stays_an_ordinary_function() {
    assert_eq!(read_item(Path(3)).await, "item 3");
    assert_eq!(delete_item(Path(4)).await, "deleted 4");
}

#[tokio::test]
async fn a_route_declared_in_a_module_is_registered_by_its_path() {
    let router = FastApi::new()
        .add_route::<handlers::health>()
        .add_route::<handlers::app>()
        .into_router()
        .unwrap();

    assert_eq!(
        send(router.clone(), request("GET", "/health", None)).await,
        (StatusCode::OK, "ok".to_owned())
    );
    assert_eq!(
        send(router, request("GET", "/app", None)).await,
        (StatusCode::OK, "app".to_owned())
    );
}

#[test]
fn the_engine_still_reports_what_it_checks_at_build_time() {
    let errors = FastApi::new()
        .add_route::<read_item>()
        .get("/items/{id}", read_item)
        .add_route::<reserved>()
        .into_router()
        .unwrap_err();

    assert_eq!(
        errors.errors(),
        [
            RouteError::DuplicateRoute {
                method: Method::Get,
                path: "/items/{id}".to_owned(),
            },
            RouteError::ReservedPath {
                method: Method::Get,
                path: "/docs".to_owned(),
            },
        ]
    );
}

/// A valid template the app reserves: the macro leaves that to the app.
#[get("/docs")]
async fn reserved() -> &'static str {
    "mine"
}

/// A `where` clause with no generic parameter: one concrete function.
#[get("/bounded/{id}")]
async fn bounded(Path(id): Path<u32>) -> String
where
    String: Clone,
{
    format!("bounded {id}")
}

#[tokio::test]
async fn a_handler_with_a_where_clause_is_the_hand_written_route() {
    let by_macro = || FastApi::new().add_route::<bounded>().into_router().unwrap();
    let by_hand = || {
        FastApi::new()
            .get("/bounded/{id}", bounded)
            .into_router()
            .unwrap()
    };

    let document = |router| send(router, request("GET", "/openapi.json", None));
    assert_eq!(
        unnamed(&document(by_macro()).await.1),
        unnamed(&document(by_hand()).await.1)
    );
    for uri in ["/bounded/3", "/bounded/abc"] {
        assert_eq!(
            send(by_macro(), request("GET", uri, None)).await,
            send(by_hand(), request("GET", uri, None)).await,
            "{uri}"
        );
    }
    assert_eq!(
        send(by_macro(), request("GET", "/bounded/3", None)).await,
        (StatusCode::OK, "bounded 3".to_owned())
    );
}

// Dependencies.

mod dependencies {
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use fastapi_rust::{
        Cleanup, Depends, FastApi, HttpError, Json, Outcome, Path, State, StatusError, dependency,
        get,
    };
    use serde_json::json;

    #[derive(Clone, Default)]
    pub(crate) struct Pool(Arc<Mutex<Vec<&'static str>>>);

    #[derive(Clone)]
    struct Config {
        admin: u32,
    }

    pub(crate) type DbResult = Result<Pool, HttpError>;

    /// The database, through an alias of `Result`.
    #[dependency]
    pub(crate) async fn db(State(pool): State<Pool>, cleanup: Cleanup) -> DbResult {
        let used = pool.clone();
        cleanup.add(|outcome| async move {
            used.0.lock().unwrap().push(match outcome {
                Outcome::Success => "commit",
                Outcome::Failure => "rollback",
            });
            Ok::<_, HttpError>(())
        });
        Ok(pool)
    }

    pub(super) mod users {
        use super::{Depends, Path, StatusError, db, dependency};

        #[dependency]
        pub(crate) async fn current_user(
            Path(id): Path<u32>,
            Depends(db): Depends<db>,
        ) -> Result<u32, StatusError<401>> {
            db.0.lock().unwrap().push("user");
            if id == 0 {
                Err(StatusError::new("nobody"))
            } else {
                Ok(id)
            }
        }
    }

    use users::current_user;

    #[get("/users/{id}")]
    async fn read_user(
        Depends(user): Depends<current_user>,
        Depends(db): Depends<db>,
        State(config): State<Config>,
    ) -> Json<bool> {
        db.0.lock().unwrap().push("handler");
        Json(user == config.admin)
    }

    fn app() -> FastApi {
        FastApi::new()
            .state(Config { admin: 1 })
            .add_route::<read_user>()
    }

    async fn get(app: FastApi, path: &str) -> (StatusCode, String) {
        let request = Request::get(path).body(Body::empty()).unwrap();
        super::send(app.into_router().unwrap(), request).await
    }

    #[tokio::test]
    async fn a_route_uses_a_database_a_user_and_a_config() {
        let pool = Pool::default();
        let log = || std::mem::take(&mut *pool.0.lock().unwrap());

        let answer = get(app().state(pool.clone()), "/users/1").await;
        assert_eq!(answer, (StatusCode::OK, "true".to_owned()));
        assert_eq!(log(), ["user", "handler", "commit"]);

        let answer = get(app().state(pool.clone()), "/users/0").await;
        assert_eq!(answer.0, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.1, json!({"detail": "nobody"}).to_string());
        assert_eq!(log(), ["user", "rollback"]);
    }

    #[tokio::test]
    async fn a_dependency_is_overridden_by_its_name() {
        let app = app()
            .override_dependency::<current_user, _>(|| async { Ok::<_, HttpError>(1) })
            .override_dependency::<db, _>(|| async { Ok::<_, HttpError>(Pool::default()) });

        assert_eq!(get(app, "/users/0").await.1, "true");
    }
}
