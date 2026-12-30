//! `ApiRouter`: prefixes, options and what they document. The expected
//! documents and answers were measured on FastAPI 0.165.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used, clippy::used_underscore_items)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use fastapi_rust::{
    ApiRouter, FastApi, Json, Path, PathTemplateError, PrefixError, RouteError, Schema, get, post,
};
use http_body_util::BodyExt;
use serde::Serialize;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn ask(router: &Router, method: &str, path: &str) -> (StatusCode, String) {
    let request = Request::builder().method(method).uri(path);
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response.headers().get(header::LOCATION).cloned();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    match location {
        Some(location) => (status, location.to_str().unwrap().to_owned()),
        None => (status, String::from_utf8(body.to_vec()).unwrap()),
    }
}

async fn text(router: &Router, path: &str) -> String {
    let (status, body) = ask(router, "GET", path).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

async fn document(app: FastApi) -> Value {
    let router = app.into_router().unwrap();
    serde_json::from_str(&text(&router, "/openapi.json").await).unwrap()
}

fn errors(app: FastApi) -> Vec<String> {
    let error = app.into_router().unwrap_err();
    error.errors().iter().map(ToString::to_string).collect()
}

#[get("")]
async fn list_users() -> &'static str {
    "list"
}

#[get("/")]
async fn slash_users() -> &'static str {
    "slash"
}

#[get("/{id}")]
async fn read_user(Path(id): Path<u32>) -> String {
    format!("user {id}")
}

fn users() -> ApiRouter {
    ApiRouter::new()
        .add_route::<list_users>()
        .add_route::<read_user>()
        // After the routes: it applies to them too.
        .prefix("/users")
}

mod paths {
    use super::*;

    #[tokio::test]
    async fn prefixes_go_from_the_outside_in() {
        let app = FastApi::new()
            .include_router(ApiRouter::new().prefix("/v1").include_router(users()))
            .include_router(users())
            .get("/own", || async { "own" });
        let router = app.into_router().unwrap();

        assert_eq!(text(&router, "/v1/users").await, "list");
        assert_eq!(text(&router, "/v1/users/3").await, "user 3");
        assert_eq!(text(&router, "/users/4").await, "user 4");
        assert_eq!(text(&router, "/own").await, "own");
        assert_eq!(ask(&router, "GET", "/v1").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_empty_path_and_the_slash_are_two_routes() {
        let router = FastApi::new()
            .include_router(users().add_route::<slash_users>())
            .into_router()
            .unwrap();

        assert_eq!(text(&router, "/users").await, "list");
        assert_eq!(text(&router, "/users/").await, "slash");
    }

    #[tokio::test]
    async fn a_trailing_slash_redirects_on_the_whole_path() {
        let router = FastApi::new()
            .include_router(ApiRouter::new().prefix("/u").add_route::<slash_users>())
            .into_router()
            .unwrap();

        let (status, location) = ask(&router, "GET", "/u").await;
        assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
        assert!(location.ends_with("/u/"), "{location}");
    }

    #[tokio::test]
    async fn a_prefix_may_have_parameters() {
        let orgs = ApiRouter::new().prefix("/orgs/{org}").get(
            "/users/{id}",
            |Path((org, id)): Path<(String, u32)>| async move { format!("{org} {id}") },
        );
        let router = FastApi::new().include_router(orgs).into_router().unwrap();

        assert_eq!(text(&router, "/orgs/acme/users/7").await, "acme 7");
    }

    #[tokio::test]
    async fn every_method_can_be_registered_by_hand() {
        let router = ApiRouter::new()
            .prefix("/x")
            .get("", || async { "get" })
            .post("", || async { "post" })
            .put("", || async { "put" })
            .patch("", || async { "patch" })
            .delete("", || async { "delete" });
        let router = FastApi::new().include_router(router).into_router().unwrap();

        for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
            let (_, body) = ask(&router, method, "/x").await;
            assert_eq!(body, method.to_lowercase());
        }
    }

    #[test]
    fn an_invalid_prefix_is_the_only_error_of_its_routes() {
        let bad = |prefix: &str| {
            let routes = ApiRouter::new()
                .prefix(prefix)
                .get("{", || async { "" })
                .get("ok", || async { "" });
            FastApi::new()
                .include_router(routes)
                .into_router()
                .unwrap_err()
                .errors()
                .to_vec()
        };
        let missing = PrefixError::Path(PathTemplateError::MissingLeadingSlash);
        for (prefix, error) in [
            ("users", missing),
            ("/users/", PrefixError::TrailingSlash),
            ("/", PrefixError::TrailingSlash),
            ("/{}", PrefixError::Path(PathTemplateError::EmptyParamName)),
        ] {
            let prefix = prefix.to_owned();
            assert_eq!(bad(&prefix), [RouteError::InvalidPrefix { prefix, error }]);
        }
    }

    #[test]
    fn each_router_reports_its_own_prefix_in_order() {
        let inner = ApiRouter::new().prefix("b").get("/x", || async { "" });
        let app = FastApi::new()
            .get("first", || async { "" })
            .include_router(ApiRouter::new().prefix("a").include_router(inner))
            .get("last", || async { "" });

        assert_eq!(
            errors(app),
            [
                "GET `first`: a path must start with `/`",
                "router prefix `a`: a path must start with `/`",
                "router prefix `b`: a path must start with `/`",
                "GET `last`: a path must start with `/`",
            ]
        );
    }

    #[test]
    fn a_path_without_a_slash_is_not_glued_to_the_prefix() {
        let app = FastApi::new()
            .include_router(ApiRouter::new().prefix("/a").get("items", || async { "" }));
        assert_eq!(errors(app), ["GET `items`: a path must start with `/`"]);
    }

    #[test]
    fn the_empty_path_needs_a_prefix() {
        let alone = FastApi::new().add_route::<list_users>();
        assert_eq!(errors(alone), ["GET ``: a path must start with `/`"]);
        let nested = FastApi::new().include_router(ApiRouter::new().add_route::<list_users>());
        assert_eq!(errors(nested), ["GET ``: a path must start with `/`"]);
    }

    #[test]
    fn what_depends_on_the_whole_path_is_checked_on_it() {
        let app = FastApi::new()
            .get("/a/b", || async { "" })
            .include_router(
                ApiRouter::new()
                    .prefix("/a")
                    .get("/b", || async { "" })
                    .include_router(
                        ApiRouter::new()
                            .prefix("/{id}")
                            .get("/{id}", || async { "" }),
                    ),
            )
            .include_router(
                ApiRouter::new()
                    .prefix("/openapi.json")
                    .get("", || async { "" }),
            );
        assert_eq!(
            errors(app),
            [
                "GET `/a/b`: this route is already registered",
                "GET `/a/{id}/{id}`: parameter `id` appears more than once",
                "GET `/openapi.json`: this path is reserved for the OpenAPI document",
            ]
        );
    }
}

mod options {
    use super::*;

    /// Lists.
    ///
    /// Longer *text*.
    #[get("", tags = ["route", "r"])]
    async fn list_all() -> &'static str {
        ""
    }

    #[get(
        "/{id}",
        summary = "S",
        description = "D",
        deprecated = true,
        operation_id = "mine"
    )]
    /// Not this one.
    async fn read_one(Path(id): Path<u32>) -> String {
        id.to_string()
    }

    #[get("/hidden", include_in_schema = false)]
    async fn hidden() -> &'static str {
        "hidden"
    }

    #[tokio::test]
    async fn a_documented_route_is_fastapis() {
        let r = ApiRouter::new()
            .prefix("/users")
            .tag("r")
            .add_route::<list_all>()
            .add_route::<read_one>()
            .add_route::<hidden>();
        // FastAPI's `outer.include_router(r, prefix="/in", tags=["inc"])`.
        let outer = ApiRouter::new()
            .prefix("/v1")
            .tag("outer")
            .include_router(ApiRouter::new().prefix("/in").tag("inc").include_router(r));
        let app = FastApi::new().include_router(outer);
        let document = document(app).await;

        let paths = document["paths"].as_object().unwrap();
        assert_eq!(
            paths.keys().collect::<Vec<_>>(),
            ["/v1/in/users", "/v1/in/users/{id}"]
        );
        let list = &paths["/v1/in/users"]["get"];
        assert_eq!(
            list.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["tags", "summary", "description", "operationId", "responses"]
        );
        assert_eq!(list["tags"], json!(["outer", "inc", "r", "route", "r"]));
        assert_eq!(list["summary"], "List All");
        assert_eq!(list["description"], "Lists.\n\nLonger *text*.");
        assert_eq!(list["operationId"], "list_all_v1_in_users_get");
        let read = &paths["/v1/in/users/{id}"]["get"];
        assert_eq!(
            read.as_object().unwrap().keys().collect::<Vec<_>>(),
            [
                "tags",
                "summary",
                "description",
                "operationId",
                "deprecated",
                "parameters",
                "responses"
            ]
        );
        assert_eq!(read["tags"], json!(["outer", "inc", "r"]));
        assert_eq!(read["summary"], "S");
        assert_eq!(read["description"], "D");
        assert_eq!(read["operationId"], "mine");
        assert_eq!(read["deprecated"], true);
    }

    #[tokio::test]
    async fn a_hidden_route_still_answers() {
        let router = FastApi::new().add_route::<hidden>().into_router().unwrap();
        assert_eq!(text(&router, "/hidden").await, "hidden");
    }

    #[allow(non_snake_case)]
    #[get("/a")]
    async fn get_HTTPUser_2x() {}

    #[get("/b-c/{x_y}/", summary = "", description = "", tags = [])]
    /**   One line.
            indented
          back
    */
    async fn _p(Path(_): Path<String>) {}

    #[get(
        "/{org}/x",
        operation_id = "",
        deprecated = false,
        include_in_schema = true
    )]
    async fn x(Path(_): Path<String>) {}

    #[get("/raw")]
    async fn r#type() {}

    #[tokio::test]
    async fn names_are_derived_as_fastapi_does() {
        let app = FastApi::new()
            .add_route::<get_HTTPUser_2x>()
            .add_route::<_p>()
            .add_route::<x>()
            .add_route::<r#type>();
        let paths = document(app).await["paths"].clone();
        let of = |path: &str| {
            let operation = &paths[path]["get"];
            (
                operation["summary"].as_str().unwrap().to_owned(),
                operation["operationId"].as_str().unwrap().to_owned(),
            )
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());

        assert_eq!(of("/a"), pair("Get Httpuser 2X", "get_HTTPUser_2x_a_get"));
        assert_eq!(of("/b-c/{x_y}/"), pair(" P", "_p_b_c__x_y___get"));
        assert_eq!(of("/{org}/x"), pair("X", "x__org__x_get"));
        assert_eq!(of("/raw"), pair("Type", "type_raw_get"));
        assert_eq!(
            paths["/b-c/{x_y}/"]["get"]["description"],
            "One line.\n  indented\nback"
        );
        for field in ["tags", "deprecated"] {
            assert!(paths["/b-c/{x_y}/"]["get"].get(field).is_none());
            assert!(paths["/{org}/x"]["get"].get(field).is_none());
        }
        assert!(paths["/a"]["get"].get("description").is_none());
    }

    #[tokio::test]
    async fn a_route_by_hand_has_no_name() {
        let app = FastApi::new()
            .include_router(ApiRouter::new().tag("t").get("/x", || async { "" }))
            .get("/y", || async { "" });
        let paths = document(app).await["paths"].clone();
        let keys = |path: &str| {
            let operation = paths[path]["get"].as_object().unwrap();
            operation.keys().cloned().collect::<Vec<_>>()
        };
        assert_eq!(keys("/x"), ["tags", "responses"]);
        assert_eq!(keys("/y"), ["responses"]);
    }

    #[tokio::test]
    async fn a_router_deprecates_and_hides_what_is_in_it() {
        let inner = || ApiRouter::new().add_route::<x>();
        let old = ApiRouter::new()
            .prefix("/old")
            .deprecated(true)
            .include_router(inner().deprecated(false));
        let secret = ApiRouter::new()
            .prefix("/secret")
            .include_in_schema(false)
            .include_router(inner().include_in_schema(true));
        let app = FastApi::new().include_router(old).include_router(secret);
        let paths = document(app).await["paths"].clone();

        assert_eq!(paths.as_object().unwrap().len(), 1);
        assert_eq!(paths["/old/{org}/x"]["get"]["deprecated"], true);
    }

    #[derive(Serialize, Schema)]
    struct Secret {
        a: u8,
    }

    #[derive(Serialize, Schema)]
    #[serde(rename = "Secret")]
    struct Other {
        b: u8,
    }

    #[get("/secret", include_in_schema = false)]
    async fn secret() -> Json<Secret> {
        Json(Secret { a: 1 })
    }

    #[get("/other")]
    async fn other() -> Json<Other> {
        Json(Other { b: 1 })
    }

    #[tokio::test]
    async fn the_schemas_of_a_hidden_route_are_checked_but_not_published() {
        let alone = document(FastApi::new().add_route::<secret>()).await;
        assert_eq!(alone["paths"], json!({}));
        assert!(alone.get("components").is_none(), "{alone}");

        let clash = FastApi::new().add_route::<secret>().add_route::<other>();
        assert_eq!(errors(clash).len(), 1);
    }

    #[post("/same", operation_id = "mine")]
    async fn also_mine() {}

    #[post("/derived", operation_id = "x__org__x_get")]
    async fn as_derived() {}

    #[test]
    fn a_repeated_operation_id_is_refused() {
        let app = FastApi::new()
            .add_route::<read_one>()
            .add_route::<also_mine>();
        assert_eq!(
            app.into_router().unwrap_err().errors(),
            [RouteError::DuplicateOperationId {
                method: fastapi_rust::Method::Post,
                path: "/same".to_owned(),
                operation_id: "mine".to_owned(),
            }]
        );
        // Explicit against derived, in both orders.
        let after = FastApi::new().add_route::<x>().add_route::<as_derived>();
        let before = FastApi::new().add_route::<as_derived>().add_route::<x>();
        assert_eq!(errors(after).len(), 1);
        assert_eq!(errors(before).len(), 1);
        // One router in two places repeats an explicit id.
        let twice = FastApi::new()
            .include_router(ApiRouter::new().prefix("/a").add_route::<also_mine>())
            .include_router(ApiRouter::new().prefix("/b").add_route::<also_mine>());
        assert_eq!(errors(twice).len(), 1);
    }

    #[tokio::test]
    async fn derived_ids_that_coincide_and_hidden_ones_are_let_be() {
        let app = FastApi::new()
            .include_router(ApiRouter::new().prefix("/a-b").add_route::<list_users>())
            .include_router(ApiRouter::new().prefix("/a_b").add_route::<list_users>())
            .add_route::<read_one>()
            .include_router(
                ApiRouter::new()
                    .include_in_schema(false)
                    .add_route::<also_mine>(),
            );
        let paths = document(app).await["paths"].clone();
        assert_eq!(paths["/a-b"]["get"]["operationId"], "list_users_a_b_get");
        assert_eq!(paths["/a_b"]["get"]["operationId"], "list_users_a_b_get");
    }
}

mod stamped {
    //! Routes written by a `macro_rules!`, whose fragments reach the
    //! attribute inside invisible delimiters.
    use fastapi_rust::{dependency, get};

    #[dependency]
    pub async fn guard() -> Result<(), fastapi_rust::HttpError> {
        Ok(())
    }

    macro_rules! route {
        ($name:ident, $path:literal, $tag:literal, $summary:expr, $deprecated:literal, $guard:path, $all:expr) => {
            #[get($path, tags = [$tag], summary = $summary, deprecated = $deprecated, dependencies = [$guard])]
            pub async fn $name() {}

            pub mod listed {
                #[fastapi_rust::get("/listed", tags = $all)]
                pub async fn $name() {}
            }
        };
    }
    route!(stamped, "/stamped", "t", "S", true, guard, ["x", "y"]);
}

#[tokio::test]
async fn options_take_the_fragments_of_a_macro() {
    let app = FastApi::new()
        .add_route::<stamped::stamped>()
        .add_route::<stamped::listed::stamped>();
    let router = app.into_router().unwrap();
    let document: Value = serde_json::from_str(&text(&router, "/openapi.json").await).unwrap();
    let route = &document["paths"]["/stamped"]["get"];
    assert_eq!(route["tags"], json!(["t"]));
    assert_eq!(route["summary"], "S");
    assert_eq!(route["deprecated"], true);
    let listed = &document["paths"]["/listed"]["get"];
    assert_eq!(listed["tags"], json!(["x", "y"]));
}

#[tokio::test]
async fn a_doc_line_with_an_unusual_space_is_published() {
    #[doc = " one space"]
    #[doc = "\u{a0}no-break"]
    #[doc = "\u{3000}ideographic"]
    #[get("/spaces")]
    async fn spaces() {}

    let router = FastApi::new().add_route::<spaces>().into_router().unwrap();
    let document: Value = serde_json::from_str(&text(&router, "/openapi.json").await).unwrap();
    assert_eq!(
        document["paths"]["/spaces"]["get"]["description"],
        "one space\nno-break\nideographic"
    );
}
