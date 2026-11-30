//! Value constraints (`gt`, `ge`, `lt`, `le`, `min_length`, `max_length`) on
//! query parameters and on a JSON body, in fastapi-rust.
//!
//! Run it with `cargo run -p fastapi-rust --example validation`, then try:
//!
//! - <http://127.0.0.1:8000/items?limit=0&q=a>: a `422` listing both
//!   parameters;
//! - `curl -H 'Content-Type: application/json' -d '{"items":[{"name":"","price":0,"qty":11}],"code":"x"}' http://127.0.0.1:8000/orders`:
//!   a `422` locating every violation inside the body;
//! - the OpenAPI document at <http://127.0.0.1:8000/openapi.json>, where each
//!   constraint is published as its JSON Schema keyword.
//!
//! Each constraint is declared once. A parameter states it on its `Field`;
//! a body type states it in one function per field, used both by
//! `definitions` (the schema) and by `validate` (the check).

use fastapi_rust::{
    At, Constraints, Definitions, ErrorDetail, FastApi, Field, Json, JsonSchema, ObjectSchema,
    ParamValues, Params, Query, Schema, ServeError,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The query parameters of `/items`.
struct Page {
    limit: u32,
    q: Option<String>,
}

impl Params for Page {
    type Values = (u32, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("limit").default(10).ge(1).le(100),
            Field::new("q").min_length(3).max_length(50),
        )
    }

    fn from_values((limit, q): Self::Values) -> Self {
        Self { limit, q }
    }
}

async fn items(Query(page): Query<Page>) -> Json<Value> {
    Json(json!({"limit": page.limit, "q": page.q}))
}

/// One line of an order.
#[derive(Deserialize)]
struct Item {
    name: String,
    price: f64,
    qty: u8,
}

impl Item {
    fn name_rules() -> Constraints {
        Constraints::new().min_length(1).max_length(40)
    }

    fn price_rules() -> Constraints {
        Constraints::new().gt(0)
    }

    fn qty_rules() -> Constraints {
        Constraints::new().ge(1).le(10)
    }
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required(
                        "name",
                        Self::name_rules().apply(definitions.schema_of::<String>()),
                    )
                    .required(
                        "price",
                        Self::price_rules().apply(definitions.schema_of::<f64>()),
                    )
                    .required(
                        "qty",
                        Self::qty_rules().apply(definitions.schema_of::<u8>()),
                    ),
            )
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::name_rules().check(&self.name, at.key("name"), errors);
        Self::price_rules().check(&self.price, at.key("price"), errors);
        Self::qty_rules().check(&self.qty, at.key("qty"), errors);
    }
}

/// An order: its lines, and a discount code.
#[derive(Deserialize)]
struct Order {
    items: Vec<Item>,
    code: String,
}

impl Order {
    fn code_rules() -> Constraints {
        Constraints::new().min_length(2)
    }
}

impl Schema for Order {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Order")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Order", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("items", definitions.schema_of::<Vec<Item>>())
                    .required(
                        "code",
                        Self::code_rules().apply(definitions.schema_of::<String>()),
                    ),
            )
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        // `Vec` visits its items under their index.
        self.items.validate(at.key("items"), errors);
        Self::code_rules().check(&self.code, at.key("code"), errors);
    }
}

async fn create_order(Json(order): Json<Order>) -> Json<Value> {
    let total: f64 = order
        .items
        .iter()
        .map(|item| item.price * f64::from(item.qty))
        .sum();
    Json(json!({"lines": order.items.len(), "code": order.code, "total": total}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .title("Validation API")
        .get("/items", items)
        .post("/orders", create_order)
        .serve("127.0.0.1:8000")
        .await
}
