//! What one route says about itself in the OpenAPI document, and the trait
//! through which handler arguments say it.
//!
//! When a route is registered, every argument of its handler is asked to
//! [`describe`](OperationInput::describe) itself to the route's
//! [`Operation`]: a `Path<T>` declares the path parameters, a query
//! extractor its query parameters, a body extractor the request body. A new
//! kind of argument plugs in by implementing [`OperationInput`]; nothing in
//! the crate has to change.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use serde_json::{Map, Value};

use crate::constraints::{self, ConstraintError};
use crate::path_template::PathTemplate;
use crate::registry::Method;
use crate::schema::{JsonSchema, ObjectSchema};
use crate::wiring::{Owner, Wiring};

use crate::definitions::Definitions;
use crate::schema::Schema;

/// The route an [`Operation`] belongs to: its method and its path template.
///
/// It is handed to [`OperationInput::describe`], so that an argument can
/// read, for example, the names of the template's parameters.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{JsonSchema, Method, Operation, OperationError, OperationInput, PathTemplate, RouteInfo};
///
/// /// Every path parameter is a string.
/// struct Strings;
///
/// impl OperationInput for Strings {
///     fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         let count = route.template().param_names().count();
///         operation.set_path_parameters(route, vec![JsonSchema::String; count])
///     }
/// }
///
/// let template = PathTemplate::parse("/a/{x}/b/{y}").unwrap();
/// let mut operation = Operation::default();
/// Strings::describe(&RouteInfo::new(Method::Get, &template), &mut operation).unwrap();
///
/// assert_eq!(operation.to_value()["parameters"][1]["name"], "y");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct RouteInfo<'a> {
    method: Method,
    template: &'a PathTemplate,
}

impl<'a> RouteInfo<'a> {
    /// Creates the route information for `method` and `template`.
    ///
    /// `FastApi` builds it when a route is registered; build one yourself to
    /// test an extractor's [`OperationInput::describe`] without an app.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, PathTemplate, RouteInfo};
    ///
    /// let template = PathTemplate::parse("/items/{id}")?;
    /// let route = RouteInfo::new(Method::Get, &template);
    ///
    /// assert_eq!(route.template().to_string(), "/items/{id}");
    /// # Ok::<(), fastapi_rust::PathTemplateError>(())
    /// ```
    #[must_use]
    pub fn new(method: Method, template: &'a PathTemplate) -> Self {
        Self { method, template }
    }

    /// The HTTP method of the route.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, PathTemplate, RouteInfo};
    ///
    /// let template = PathTemplate::parse("/items")?;
    ///
    /// assert_eq!(RouteInfo::new(Method::Post, &template).method(), Method::Post);
    /// # Ok::<(), fastapi_rust::PathTemplateError>(())
    /// ```
    #[must_use]
    pub fn method(&self) -> Method {
        self.method
    }

    /// The path template of the route.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, PathTemplate, RouteInfo};
    ///
    /// let template = PathTemplate::parse("/users/{user_id}/items/{item_id}")?;
    /// let route = RouteInfo::new(Method::Get, &template);
    /// let names: Vec<&str> = route.template().param_names().collect();
    ///
    /// assert_eq!(names, ["user_id", "item_id"]);
    /// # Ok::<(), fastapi_rust::PathTemplateError>(())
    /// ```
    #[must_use]
    pub fn template(&self) -> &'a PathTemplate {
        self.template
    }
}

/// Where a [`Parameter`] is read from, as OpenAPI's `in`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::ParameterLocation;
///
/// assert_eq!(ParameterLocation::Query.to_string(), "query");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParameterLocation {
    /// A segment of the path, as in `/items/{id}`.
    Path,
    /// The query string, as in `?q=shoes`.
    Query,
    /// A request header.
    Header,
    /// A cookie.
    Cookie,
}

impl ParameterLocation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::Header => "header",
            Self::Cookie => "cookie",
        }
    }
}

impl fmt::Display for ParameterLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One parameter of an operation: a value read from the path, the query
/// string, a header or a cookie.
///
/// It renders as `{"name", "in", "required", "schema"}`; a default set with
/// [`with_default`](Parameter::with_default) is rendered inside the schema,
/// as `schema.default`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Parameter, ParameterLocation, Schema};
///
/// let parameter = Parameter::new(ParameterLocation::Query, "limit", false, u32::schema());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    location: ParameterLocation,
    name: String,
    required: bool,
    schema: JsonSchema,
    default: Option<Value>,
}

impl Parameter {
    /// Creates a parameter.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Parameter, ParameterLocation};
    ///
    /// let parameter = Parameter::new(ParameterLocation::Header, "x-token", true, JsonSchema::String);
    /// ```
    #[must_use]
    pub fn new(
        location: ParameterLocation,
        name: &str,
        required: bool,
        schema: JsonSchema,
    ) -> Self {
        Self {
            location,
            name: name.to_owned(),
            required,
            schema,
            default: None,
        }
    }

    /// Sets the value a request without the parameter gets, rendered as
    /// `schema.default`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, Parameter, ParameterLocation, Schema};
    /// use serde_json::json;
    ///
    /// let mut operation = Operation::default();
    /// operation.add_parameter(
    ///     Parameter::new(ParameterLocation::Query, "skip", false, u32::schema()).with_default(json!(0)),
    /// )?;
    ///
    /// assert_eq!(operation.to_value()["parameters"][0]["schema"]["default"], 0);
    /// # Ok::<(), fastapi_rust::OperationError>(())
    /// ```
    #[must_use]
    pub fn with_default(mut self, default: Value) -> Self {
        self.default = Some(default);
        self
    }

    /// True when both parameters would be the same one in OpenAPI's eyes:
    /// the same location and name, header names compared without regard to
    /// ASCII case (HTTP header names are case-insensitive).
    fn same_as(&self, other: &Self) -> bool {
        self.location == other.location
            && match self.location {
                ParameterLocation::Header => self.name.eq_ignore_ascii_case(&other.name),
                _ => self.name == other.name,
            }
    }

    fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("name".to_owned(), Value::from(self.name.as_str()));
        object.insert("in".to_owned(), Value::from(self.location.as_str()));
        object.insert("required".to_owned(), Value::from(self.required));
        let mut schema = self.schema.to_value();
        if let (Some(default), Value::Object(schema)) = (&self.default, &mut schema) {
            schema.insert("default".to_owned(), default.clone());
        }
        object.insert("schema".to_owned(), schema);
        Value::Object(object)
    }
}

/// The body an operation reads: its media type and schema.
///
/// It renders as `{"content": {<content_type>: {"schema": ...}}, "required": ...}`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{JsonSchema, RequestBody};
///
/// let body = RequestBody::new("text/plain", true, JsonSchema::String);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct RequestBody {
    content_type: String,
    required: bool,
    schema: JsonSchema,
}

impl RequestBody {
    /// Creates a request body.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{RequestBody, Schema};
    ///
    /// let body = RequestBody::new("application/json", true, <Vec<u32>>::schema());
    /// ```
    #[must_use]
    pub fn new(content_type: &str, required: bool, schema: JsonSchema) -> Self {
        Self {
            content_type: content_type.to_owned(),
            required,
            schema,
        }
    }

    fn to_value(&self) -> Value {
        let mut media = Map::new();
        media.insert("schema".to_owned(), self.schema.to_value());
        let mut content = Map::new();
        content.insert(self.content_type.clone(), Value::Object(media));
        let mut object = Map::new();
        object.insert("content".to_owned(), Value::Object(content));
        object.insert("required".to_owned(), Value::from(self.required));
        Value::Object(object)
    }
}

/// Why a handler's arguments or return type cannot describe a consistent
/// operation.
///
/// It is reported as [`RouteError::InvalidHandler`](crate::RouteError::InvalidHandler)
/// when the route is registered, so the mistake shows up before any request.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, JsonSchema, Operation, OperationError, OperationInput, RouteError, RouteInfo};
///
/// /// Declares two path parameters, whatever the path says.
/// struct Two;
///
/// impl OperationInput for Two {
///     fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         operation.set_path_parameters(route, vec![JsonSchema::String, JsonSchema::String])
///     }
/// }
/// # impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Two {
/// #     type Rejection = std::convert::Infallible;
/// #     async fn from_request_parts(_: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> { Ok(Two) }
/// # }
///
/// let error = FastApi::new()
///     .get("/items/{id}", |_: Two| async { "" })
///     .into_router()
///     .unwrap_err();
///
/// assert!(matches!(
///     error.errors()[0],
///     RouteError::InvalidHandler {
///         error: OperationError::PathParameterCount { declared: 2, template: 1 },
///         ..
///     }
/// ));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationError {
    /// The handler declares a number of path parameters other than the
    /// template has.
    PathParameterCount {
        /// How many the handler declares.
        declared: usize,
        /// How many the template has.
        template: usize,
    },
    /// Two arguments declare the path parameters, such as two `Path`
    /// arguments.
    DuplicatePathExtractor,
    /// Two arguments declare the same parameter.
    DuplicateParameter {
        /// Where the parameter is read from.
        location: ParameterLocation,
        /// Its name, as given the second time.
        name: String,
    },
    /// The handler and a dependency, or two dependencies, declare the same
    /// parameter with different schemas, defaults, or only one of them as
    /// required.
    ConflictingParameter {
        /// Where the parameter is read from.
        location: ParameterLocation,
        /// Its name, as given the second time.
        name: String,
    },
    /// The handler and a dependency, or two dependencies, declare the path
    /// parameters with different schemas.
    ConflictingPathParameters,
    /// A [`NamedPath`](crate::NamedPath) reads a path parameter the route
    /// does not have.
    UnknownPathParameter {
        /// The name.
        name: String,
    },
    /// A [`NamedPath`](crate::NamedPath) reads a path parameter as an
    /// optional or repeated value, or with a default. A path parameter is
    /// always there, once.
    PathParameterNotRequired {
        /// The name.
        name: String,
    },
    /// Two arguments declare a request body.
    DuplicateRequestBody,
    /// [`Operation::add_parameter`] was called with
    /// [`ParameterLocation::Path`]; path parameters come from the template
    /// and are declared with [`Operation::set_path_parameters`].
    PathParameterNotAllowed,
    /// [`Operation::add_parameter`] was called with a parameter whose name
    /// is empty.
    EmptyParameterName,
    /// [`Operation::set_request_body`] was called with a body whose content
    /// type is empty.
    EmptyContentType,
    /// [`Operation::add_parameter`] was called with a parameter whose
    /// default is `null` while its schema does not accept `null`: the
    /// default has no JSON form, such as a NaN or infinite float, which
    /// `serde_json` writes as `null`.
    InvalidDefault {
        /// Where the parameter is read from.
        location: ParameterLocation,
        /// Its name.
        name: String,
    },
    /// The same status was documented twice with different content, for
    /// example by both sides of a `Result`.
    ConflictingResponse {
        /// The status documented twice.
        status: u16,
    },
    /// Content was documented for a status whose responses have no body:
    /// `1xx`, `204`, `205` and `304`.
    ResponseContentNotAllowed {
        /// The body-less status.
        status: u16,
    },
    /// [`Operation::add_response`] was called with a status outside
    /// `100..=999`.
    InvalidStatus {
        /// The status given.
        status: u16,
    },
    /// [`Operation::add_response`] was called with content whose content
    /// type is empty or only whitespace.
    EmptyResponseContentType {
        /// The status of the response.
        status: u16,
    },
    /// A header parameter declared through [`params::describe`](crate::params::describe)
    /// has a name that is not a valid lowercase HTTP header name, such as
    /// `X-Token` or `x token`.
    InvalidHeaderName {
        /// The name as declared.
        name: String,
    },
    /// A cookie parameter declared through [`params::describe`](crate::params::describe)
    /// has a name no `Cookie` header can carry: it holds `=` or `;`, or
    /// starts or ends with a space or a tab ([`cookie::is_name`](crate::cookie::is_name)).
    InvalidCookieName {
        /// The name as declared.
        name: String,
    },
    /// A parameter's constraints do not fit its type, no value satisfies
    /// them, or its default does not satisfy them
    /// ([`Field::ge`](crate::Field::ge) and the other builders).
    InvalidConstraint {
        /// Where the parameter is read from.
        location: ParameterLocation,
        /// Its name.
        name: String,
        /// What is wrong with the constraints.
        error: ConstraintError,
    },
    /// The schema of the request body holds constraints that do not fit
    /// their value's type, or that no value satisfies. Constraints inside a
    /// named schema are reported as
    /// [`SchemaError::InvalidConstraint`](crate::SchemaError::InvalidConstraint)
    /// instead.
    InvalidBodyConstraint {
        /// What is wrong with the constraints.
        error: ConstraintError,
    },
    /// The schema of a documented response holds constraints that do not
    /// fit their value's type, or that no value satisfies. Constraints
    /// inside a named schema are reported as
    /// [`SchemaError::InvalidConstraint`](crate::SchemaError::InvalidConstraint)
    /// instead.
    InvalidResponseConstraint {
        /// The status of the response.
        status: u16,
        /// What is wrong with the constraints.
        error: ConstraintError,
    },
}

impl fmt::Display for OperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PathParameterCount { declared, template } => write!(
                f,
                "the handler declares {declared} path parameters, the path has {template}"
            ),
            Self::DuplicatePathExtractor => {
                f.write_str("the handler reads the path parameters more than once")
            }
            Self::DuplicateParameter { location, name } => write!(
                f,
                "the handler declares the {location} parameter `{name}` more than once"
            ),
            Self::ConflictingParameter { location, name } => write!(
                f,
                "the {location} parameter `{name}` is declared in two different ways, by the handler and its dependencies"
            ),
            Self::ConflictingPathParameters => f.write_str(
                "the path parameters are declared in two different ways, by the handler and its dependencies",
            ),
            Self::UnknownPathParameter { name } => write!(
                f,
                "the path has no parameter `{name}`, which `NamedPath` reads"
            ),
            Self::PathParameterNotRequired { name } => write!(
                f,
                "the path parameter `{name}` cannot be optional, repeated or have a default: it is always there, once"
            ),
            Self::DuplicateRequestBody => {
                f.write_str("the handler reads the request body more than once")
            }
            Self::PathParameterNotAllowed => f.write_str(
                "path parameters are declared with `set_path_parameters`, not `add_parameter`",
            ),
            Self::EmptyParameterName => {
                f.write_str("the handler declares a parameter with an empty name")
            }
            Self::EmptyContentType => {
                f.write_str("the handler declares a request body with an empty content type")
            }
            Self::InvalidDefault { location, name } => write!(
                f,
                "the handler declares the {location} parameter `{name}` with a default that has no JSON form, such as a NaN or infinite float"
            ),
            Self::ConflictingResponse { status } => write!(
                f,
                "the handler documents the {status} response twice, with different content"
            ),
            Self::ResponseContentNotAllowed { status } => write!(
                f,
                "the handler documents content for the {status} response, which has no body"
            ),
            Self::InvalidStatus { status } => write!(
                f,
                "the handler documents the status {status}, which is not between 100 and 999"
            ),
            Self::EmptyResponseContentType { status } => write!(
                f,
                "the handler documents the {status} response with an empty content type"
            ),
            Self::InvalidHeaderName { name } => write!(
                f,
                "the handler declares the header parameter `{name}`, which is not a valid \
                 lowercase HTTP header name"
            ),
            Self::InvalidCookieName { name } => write!(
                f,
                "the handler declares the cookie parameter `{name}`, which no `Cookie` header \
                 can carry"
            ),
            Self::InvalidConstraint {
                location,
                name,
                error,
            } => write!(
                f,
                "the handler declares the {location} parameter `{name}` with invalid \
                 constraints: {error}"
            ),
            Self::InvalidBodyConstraint { error } => write!(
                f,
                "the handler declares a request body with invalid constraints: {error}"
            ),
            Self::InvalidResponseConstraint { status, error } => write!(
                f,
                "the handler documents a {status} response with invalid constraints: {error}"
            ),
        }
    }
}

impl std::error::Error for OperationError {}

/// The OpenAPI operation of one route, as its handler's arguments and return
/// type describe it.
///
/// Arguments fill it in through [`OperationInput::describe`], then the
/// return type through [`OperationOutput::describe`](crate::OperationOutput::describe). The app then
/// completes it (template parameters nobody declared become required
/// strings) and renders it into `/openapi.json`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Operation, OperationError, OperationInput, Parameter, ParameterLocation, RouteInfo, Schema};
///
/// /// The `limit` query parameter.
/// struct Limit(u32);
///
/// impl OperationInput for Limit {
///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         operation.add_parameter(Parameter::new(ParameterLocation::Query, "limit", false, u32::schema()))?;
///         operation.may_fail_validation();
///         Ok(())
///     }
/// }
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Operation {
    /// By position in the template: what is known of each path parameter,
    /// and who reads it.
    path_parameters: BTreeMap<usize, (Parameter, Vec<Owner>)>,
    /// The names of the template, while a `NamedPath` is described.
    path_names: Option<Vec<String>>,
    /// Every other parameter, in the order added.
    parameters: Vec<Parameter>,
    request_body: Option<RequestBody>,
    validation: bool,
    /// The return type answers the `422` itself, so it documents a response
    /// and the default `200` is not rendered.
    validation_answer: bool,
    /// The named schemas the operation's schemas refer to.
    definitions: Definitions,
    /// The responses the handler's return type documents, by status.
    responses: BTreeMap<u16, ResponseDoc>,
    /// The responses the errors of its dependencies document, by status.
    /// Apart, because they do not say what the handler answers.
    dependency_responses: BTreeMap<u16, ResponseDoc>,
    /// Who declares all the path parameters at once, and who each of
    /// `parameters`.
    path_owners: Vec<Owner>,
    owners: Vec<Vec<Owner>>,
    /// What the arguments need from the app; not documented.
    wiring: Wiring,
    /// True when it is made for its wiring alone, and never documented.
    undocumented: bool,
    /// What the route says about itself.
    documentation: Documentation,
}

/// True for the schema of a value that takes several texts or none.
fn takes_many(schema: &JsonSchema) -> bool {
    match schema {
        JsonSchema::Array { .. } | JsonSchema::Nullable(_) => true,
        JsonSchema::Constrained { schema, .. } => takes_many(schema),
        _ => false,
    }
}

/// What a route says about itself in the document, beside what its handler
/// describes.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Documentation {
    pub(crate) tags: Vec<String>,
    pub(crate) summary: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) operation_id: Option<String>,
    pub(crate) deprecated: bool,
}

impl Documentation {
    /// Adds the fields that say something to `operation`, in FastAPI's order.
    fn render(&self, operation: &mut Map<String, Value>) {
        if !self.tags.is_empty() {
            operation.insert("tags".to_owned(), Value::from(self.tags.clone()));
        }
        for (field, text) in [
            ("summary", &self.summary),
            ("description", &self.description),
            ("operationId", &self.operation_id),
        ] {
            if let Some(text) = text {
                operation.insert(field.to_owned(), Value::from(text.as_str()));
            }
        }
        if self.deprecated {
            operation.insert("deprecated".to_owned(), Value::from(true));
        }
    }
}

impl Operation {
    pub(crate) fn wiring_mut(&mut self) -> &mut Wiring {
        &mut self.wiring
    }

    /// An operation that is made for its wiring alone: what only matters to
    /// a document is not checked, and an error is kept with the dependency
    /// it comes from, which may turn out not to be used.
    pub(crate) fn undocumented() -> Self {
        Self {
            undocumented: true,
            ..Self::default()
        }
    }

    /// Describes the dependency `D` with `describe`, unless it was already.
    pub(crate) fn describe_dependency<D: 'static>(
        &mut self,
        describe: impl FnOnce(&mut Self) -> Result<(), OperationError>,
    ) -> Result<(), OperationError> {
        if !self.wiring.enter::<D>() {
            return Ok(());
        }
        let mut described = describe(self);
        if self.undocumented {
            if let Err(error) = std::mem::replace(&mut described, Ok(())) {
                self.wiring.fail(error);
            }
        }
        self.wiring.leave();
        described
    }

    pub(crate) fn document(&mut self, documentation: Documentation) {
        self.documentation = documentation;
    }

    pub(crate) fn take_wiring(&mut self) -> Wiring {
        std::mem::take(&mut self.wiring)
    }

    /// Runs `describe`, the description of the error of a dependency: what it
    /// documents is a response of the route, but not the handler's.
    pub(crate) fn describe_dependency_error(
        &mut self,
        describe: impl FnOnce(&mut Self) -> Result<(), OperationError>,
    ) -> Result<(), OperationError> {
        if self.undocumented {
            return Ok(());
        }
        std::mem::swap(&mut self.responses, &mut self.dependency_responses);
        let answer = self.validation_answer;
        let described = describe(self);
        self.validation_answer = answer;
        std::mem::swap(&mut self.responses, &mut self.dependency_responses);
        described
    }

    /// Checks that no dependency documents a status of the handler with other
    /// content.
    pub(crate) fn check_responses(&self) -> Result<(), OperationError> {
        let clash = self.dependency_responses.iter().find(|(status, response)| {
            self.responses
                .get(status)
                .is_some_and(|other| other != *response)
        });
        match clash {
            Some((status, _)) => Err(OperationError::ConflictingResponse { status: *status }),
            None => Ok(()),
        }
    }
}

impl Operation {
    /// Declares the schemas of the template's parameters, in template order.
    ///
    /// The names come from the template, so they always match the path.
    ///
    /// # Errors
    ///
    /// - [`OperationError::DuplicatePathExtractor`] if the path parameters
    ///   were already declared for this operation.
    /// - [`OperationError::PathParameterCount`] if `schemas` does not have
    ///   one entry per template parameter.
    /// - [`OperationError::InvalidConstraint`] for a parameter whose schema
    ///   holds constraints that do not fit its type or that no value
    ///   satisfies.
    ///
    /// On error the operation is left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, OperationError, OperationInput, RouteInfo, Schema};
    ///
    /// /// Every path parameter is a `u64`.
    /// struct Ids;
    ///
    /// impl OperationInput for Ids {
    ///     fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
    ///         let count = route.template().param_names().count();
    ///         operation.set_path_parameters(route, vec![u64::schema(); count])
    ///     }
    /// }
    /// ```
    pub fn set_path_parameters(
        &mut self,
        route: &RouteInfo<'_>,
        schemas: Vec<JsonSchema>,
    ) -> Result<(), OperationError> {
        let owner = self.wiring.owner();
        let mut readers = self.path_parameters.values().flat_map(|(_, by)| by);
        if self.path_owners.contains(&owner) || readers.any(|reader| *reader == owner) {
            return Err(OperationError::DuplicatePathExtractor);
        }
        let template = route.template().param_names().count();
        if schemas.len() != template {
            return Err(OperationError::PathParameterCount {
                declared: schemas.len(),
                template,
            });
        }
        for (name, schema) in route.template().param_names().zip(&schemas) {
            if let Some(error) = constraints::schema_problem(schema) {
                return Err(OperationError::InvalidConstraint {
                    location: ParameterLocation::Path,
                    name: name.to_owned(),
                    error,
                });
            }
        }
        let parameters: Vec<Parameter> = route
            .template()
            .param_names()
            .zip(schemas)
            .map(|(name, schema)| Parameter::new(ParameterLocation::Path, name, true, schema))
            .collect();
        let differs = parameters.iter().enumerate().any(|(index, parameter)| {
            let existing = self.path_parameters.get(&index);
            existing.is_some_and(|(existing, _)| existing != parameter)
        });
        if differs && !self.undocumented {
            return Err(OperationError::ConflictingPathParameters);
        }
        for (index, parameter) in parameters.into_iter().enumerate() {
            let entry = self.path_parameters.entry(index);
            let (_, readers) = entry.or_insert_with(|| (parameter, Vec::new()));
            readers.push(owner);
        }
        self.path_owners.push(owner);
        Ok(())
    }

    /// Runs `describe`, during which path parameters may be added one by one,
    /// by the names `route` gives them.
    pub(crate) fn with_path_names<R>(
        &mut self,
        route: &RouteInfo<'_>,
        describe: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let names = route.template().param_names().map(str::to_owned).collect();
        self.path_names = Some(names);
        let described = describe(self);
        self.path_names = None;
        described
    }

    /// Adds one path parameter, already checked as any other.
    fn add_path_parameter(
        &mut self,
        names: &[String],
        parameter: Parameter,
    ) -> Result<(), OperationError> {
        let name = parameter.name.clone();
        let Some(index) = names.iter().position(|known| *known == name) else {
            return Err(OperationError::UnknownPathParameter { name });
        };
        if !parameter.required || parameter.default.is_some() || takes_many(&parameter.schema) {
            return Err(OperationError::PathParameterNotRequired { name });
        }
        let location = ParameterLocation::Path;
        let owner = self.wiring.owner();
        let entry = self.path_parameters.entry(index);
        let (_, readers) = match entry {
            Entry::Vacant(entry) => entry.insert((parameter, Vec::new())),
            Entry::Occupied(entry) => {
                let known = entry.into_mut();
                if known.1.contains(&owner) {
                    return Err(OperationError::DuplicateParameter { location, name });
                }
                if known.0 != parameter && !self.undocumented {
                    return Err(OperationError::ConflictingParameter { location, name });
                }
                known
            }
        };
        readers.push(owner);
        Ok(())
    }

    /// Adds a query, header or cookie parameter.
    ///
    /// # Errors
    ///
    /// - [`OperationError::PathParameterNotAllowed`] for a
    ///   [`ParameterLocation::Path`] parameter.
    /// - [`OperationError::EmptyParameterName`] for a parameter whose name is
    ///   empty.
    /// - [`OperationError::InvalidDefault`] for a parameter whose default is
    ///   `null` while its schema does not accept `null` (a NaN or infinite
    ///   float, which JSON cannot write, becomes `null`).
    /// - [`OperationError::InvalidConstraint`] for a parameter whose schema
    ///   holds constraints that do not fit its type or that no value
    ///   satisfies, or whose default its constraints reject.
    /// - [`OperationError::DuplicateParameter`] if a parameter with the same
    ///   location and name was already added (header names are compared
    ///   without regard to case).
    ///
    /// On error the operation is left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Operation, OperationError, OperationInput, Parameter, ParameterLocation, RouteInfo};
    ///
    /// /// The `x-token` header.
    /// struct Token;
    ///
    /// impl OperationInput for Token {
    ///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
    ///         operation.add_parameter(Parameter::new(ParameterLocation::Header, "x-token", true, JsonSchema::String))
    ///     }
    /// }
    /// ```
    pub fn add_parameter(&mut self, parameter: Parameter) -> Result<(), OperationError> {
        let path_names = match parameter.location {
            ParameterLocation::Path => match self.path_names.clone() {
                None => return Err(OperationError::PathParameterNotAllowed),
                names => names,
            },
            _ => None,
        };
        if parameter.name.is_empty() {
            return Err(OperationError::EmptyParameterName);
        }
        if parameter.default == Some(Value::Null)
            && !matches!(parameter.schema, JsonSchema::Nullable(_))
        {
            return Err(OperationError::InvalidDefault {
                location: parameter.location,
                name: parameter.name,
            });
        }
        if let Some(error) =
            constraints::parameter_problem(&parameter.schema, parameter.default.as_ref())
        {
            return Err(OperationError::InvalidConstraint {
                location: parameter.location,
                name: parameter.name,
                error,
            });
        }
        if let Some(names) = path_names {
            return self.add_path_parameter(&names, parameter);
        }
        let owner = self.wiring.owner();
        let existing = self
            .parameters
            .iter()
            .zip(&mut self.owners)
            .find(|(existing, _)| existing.same_as(&parameter));
        if let Some((existing, owners)) = existing {
            let (location, name) = (parameter.location, parameter.name);
            if owners.contains(&owner) {
                return Err(OperationError::DuplicateParameter { location, name });
            }
            let same = existing.required == parameter.required
                && existing.schema == parameter.schema
                && existing.default == parameter.default;
            if !same && !self.undocumented {
                return Err(OperationError::ConflictingParameter { location, name });
            }
            owners.push(owner);
            return Ok(());
        }
        self.parameters.push(parameter);
        self.owners.push(vec![owner]);
        Ok(())
    }

    /// Declares the request body.
    ///
    /// # Errors
    ///
    /// - [`OperationError::EmptyContentType`] if the body's content type is
    ///   empty.
    /// - [`OperationError::DuplicateRequestBody`] if a body was already
    ///   declared.
    /// - [`OperationError::InvalidBodyConstraint`] if the body's schema holds
    ///   constraints that do not fit their type or that no value satisfies.
    ///
    /// On error the operation is left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Operation, OperationError, OperationInput, RequestBody, RouteInfo};
    ///
    /// /// A plain text body.
    /// struct Text;
    ///
    /// impl OperationInput for Text {
    ///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
    ///         operation.set_request_body(RequestBody::new("text/plain", true, JsonSchema::String))
    ///     }
    /// }
    /// ```
    pub fn set_request_body(&mut self, body: RequestBody) -> Result<(), OperationError> {
        if body.content_type.is_empty() {
            return Err(OperationError::EmptyContentType);
        }
        if self.request_body.is_some() {
            return Err(OperationError::DuplicateRequestBody);
        }
        if let Some(error) = constraints::schema_problem(&body.schema) {
            return Err(OperationError::InvalidBodyConstraint { error });
        }
        self.request_body = Some(body);
        Ok(())
    }

    /// Documents that the operation can answer `422 Validation Error`.
    ///
    /// Arguments that can reject a request's input with a
    /// [`ValidationError`](crate::ValidationError) call it.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, OperationError, OperationInput, RouteInfo};
    ///
    /// /// An argument that validates something.
    /// struct Checked;
    ///
    /// impl OperationInput for Checked {
    ///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
    ///         operation.may_fail_validation();
    ///         Ok(())
    ///     }
    /// }
    /// ```
    pub fn may_fail_validation(&mut self) {
        self.validation = true;
    }

    /// Documents that the return type answers `422 Validation Error`: the
    /// same entry as [`may_fail_validation`](Operation::may_fail_validation),
    /// which also counts as a documented response, so the default `200` is
    /// no longer rendered.
    pub(crate) fn answers_validation(&mut self) {
        self.validation = true;
        self.validation_answer = true;
    }

    /// Documents the template parameters nobody declared as required
    /// strings: an OpenAPI operation must list every parameter of its path.
    pub(crate) fn complete(&mut self, route: &RouteInfo<'_>) {
        for (index, name) in route.template().param_names().enumerate() {
            self.path_parameters.entry(index).or_insert_with(|| {
                let string = JsonSchema::String;
                let parameter = Parameter::new(ParameterLocation::Path, name, true, string);
                (parameter, Vec::new())
            });
        }
    }

    /// Renders the operation as an OpenAPI operation object: `parameters`
    /// (path parameters first, in template order, then the others in the
    /// order added), `requestBody` and `responses`, the first two only when
    /// present.
    ///
    /// `responses` lists the documented statuses in ascending order. When
    /// none is documented, it holds `200 Successful Response` without
    /// content. [`may_fail_validation`](Operation::may_fail_validation) adds
    /// `422 Validation Error`, unless a `422` response was documented. A
    /// return type that answers a [`ValidationError`](crate::ValidationError)
    /// documents that same `422`, and then no default `200` is added.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Operation;
    ///
    /// let mut operation = Operation::default();
    /// operation.may_fail_validation();
    ///
    /// assert_eq!(
    ///     operation.to_value().to_string(),
    ///     r#"{"responses":{"200":{"description":"Successful Response"},"422":{"description":"Validation Error"}}}"#,
    /// );
    /// ```
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        self.documentation.render(&mut object);
        let parameters: Vec<Value> = self
            .path_parameters
            .values()
            .map(|(parameter, _)| parameter)
            .chain(&self.parameters)
            .map(Parameter::to_value)
            .collect();
        if !parameters.is_empty() {
            object.insert("parameters".to_owned(), Value::Array(parameters));
        }
        if let Some(body) = &self.request_body {
            object.insert("requestBody".to_owned(), body.to_value());
        }
        let mut by_status: BTreeMap<u16, Value> = self
            .responses
            .iter()
            .map(|(status, response)| (*status, response.to_value(*status)))
            .collect();
        if by_status.is_empty() && !self.validation_answer {
            by_status.insert(200, description("Successful Response"));
        }
        for (status, response) in &self.dependency_responses {
            by_status
                .entry(*status)
                .or_insert_with(|| response.to_value(*status));
        }
        if self.validation {
            by_status
                .entry(422)
                .or_insert_with(|| description("Validation Error"));
        }
        let responses: Map<String, Value> = by_status
            .into_iter()
            .map(|(status, response)| (status.to_string(), response))
            .collect();
        object.insert("responses".to_owned(), Value::Object(responses));
        Value::Object(object)
    }
}

fn description(text: &str) -> Value {
    let mut object = Map::new();
    object.insert("description".to_owned(), Value::from(text));
    Value::Object(object)
}

/// A handler argument that documents itself.
///
/// Every argument of a handler registered on [`FastApi`](crate::fastapi-rust)
/// must implement it: when the route is registered, each argument's
/// `describe` runs once, in argument order, to fill in the route's
/// [`Operation`]. An argument that adds nothing to the documentation returns
/// `Ok(())`.
///
/// It is implemented by fastapi-rust's extractors (such as
/// [`Path`](crate::Path)) and, describing nothing, by `axum`'s
/// [`HeaderMap`](axum::http::HeaderMap), [`Method`](axum::http::Method),
/// [`Uri`](axum::http::Uri) and [`Request`](axum::extract::Request). Any
/// other `axum` extractor is not accepted until it implements this trait;
/// wrap it in a type of your own to use it.
///
/// # Examples
///
/// A header extractor written outside the crate:
///
/// ```
/// use axum::extract::FromRequestParts;
/// use axum::http::{StatusCode, request::Parts};
/// use fastapi_rust::{
///     Operation, OperationError, OperationInput, Parameter, ParameterLocation, FastApi, RouteInfo,
///     Schema,
/// };
///
/// /// The `x-api-key` header.
/// struct ApiKey(String);
///
/// impl<S: Send + Sync> FromRequestParts<S> for ApiKey {
///     type Rejection = StatusCode;
///
///     async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
///         let value = parts.headers.get("x-api-key").and_then(|v| v.to_str().ok());
///         value.map(|v| ApiKey(v.to_owned())).ok_or(StatusCode::UNAUTHORIZED)
///     }
/// }
///
/// impl OperationInput for ApiKey {
///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         operation.add_parameter(Parameter::new(
///             ParameterLocation::Header,
///             "x-api-key",
///             true,
///             String::schema(),
///         ))
///     }
/// }
///
/// let app = FastApi::new().get("/me", |ApiKey(key): ApiKey| async move { key });
/// ```
pub trait OperationInput {
    /// Adds what this argument reads to `operation`.
    ///
    /// # Errors
    ///
    /// Returns the [`OperationError`] of the `Operation` method that refused
    /// the description; the route is then rejected with
    /// [`RouteError::InvalidHandler`](crate::RouteError::InvalidHandler).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, OperationError, OperationInput, RouteInfo};
    ///
    /// /// Reads nothing that OpenAPI documents.
    /// struct Nothing;
    ///
    /// impl OperationInput for Nothing {
    ///     fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
    ///         Ok(())
    ///     }
    /// }
    /// ```
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;

    /// Reads the argument before the others that are not dependencies;
    /// `None` when it is one of those. Only [`Depends`](crate::Depends)
    /// implements it, wherever it is in the argument list.
    #[doc(hidden)]
    fn resolve_first(
        parts: &mut Parts,
    ) -> impl Future<Output = Option<Result<Self, Response>>> + Send
    where
        Self: Sized + Send,
    {
        let _ = parts;
        std::future::ready(None)
    }
}

/// Implements `OperationInput`, describing nothing, for `axum` extractors
/// that read nothing OpenAPI documents.
macro_rules! describes_nothing {
    ($($ty:ty),*) => {
        $(
            impl OperationInput for $ty {
                fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
                    Ok(())
                }
            }
        )*
    };
}

describes_nothing!(
    axum::http::HeaderMap,
    axum::http::Method,
    axum::http::Uri,
    axum::extract::Request
);

impl Operation {
    /// The schema of `T`, registering what it needs in this operation.
    ///
    /// Use it, rather than `T::schema()`, for every schema the operation
    /// documents: a struct's schema is a reference to its named schema, and
    /// this is what puts that named schema in the document's
    /// `components.schemas`. The named schemas are checked when the route is
    /// registered; a problem rejects the route with
    /// [`RouteError::InvalidSchema`](crate::RouteError::InvalidSchema).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, OperationError, OperationInput, RequestBody, RouteInfo, Schema};
    ///
    /// /// A JSON body of `T`, read some other way.
    /// struct Body<T>(T);
    ///
    /// impl<T: Schema> OperationInput for Body<T> {
    ///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
    ///         let schema = operation.schema_of::<T>();
    ///         operation.set_request_body(RequestBody::new("application/json", true, schema))
    ///     }
    /// }
    /// ```
    pub fn schema_of<T: Schema>(&mut self) -> JsonSchema {
        self.definitions.schema_of::<T>()
    }

    /// The named schemas registered with [`schema_of`](Operation::schema_of).
    pub(crate) fn definitions(&self) -> &Definitions {
        &self.definitions
    }

    /// Moves the named schemas out, leaving none.
    pub(crate) fn take_definitions(&mut self) -> Definitions {
        std::mem::take(&mut self.definitions)
    }
}

/// One documented response of an operation: whether it has a body and, if
/// so, its media type and schema.
///
/// Its description is not part of it: it follows from the status the
/// response is documented under ("Successful Response" for `2xx`, the
/// status's reason phrase otherwise, as FastAPI writes them).
///
/// It renders as `{"description": ..., "content": {<content_type>: {"schema": ...}}}`,
/// `content` only when present.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{ResponseDoc, Schema};
///
/// let json = ResponseDoc::content("application/json", <Vec<u32>>::schema());
/// let nothing = ResponseDoc::empty();
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ResponseDoc {
    content: Option<(String, JsonSchema)>,
}

impl ResponseDoc {
    /// A response without a body.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, ResponseDoc};
    ///
    /// let mut operation = Operation::default();
    /// operation.add_response(204, ResponseDoc::empty())?;
    ///
    /// assert_eq!(
    ///     operation.to_value()["responses"].to_string(),
    ///     r#"{"204":{"description":"Successful Response"}}"#,
    /// );
    /// # Ok::<(), fastapi_rust::OperationError>(())
    /// ```
    #[must_use]
    pub fn empty() -> Self {
        Self { content: None }
    }

    /// A response whose body is `content_type`, described by `schema`.
    ///
    /// Build `schema` with [`Operation::schema_of`], not `T::schema()`: that
    /// is what publishes the named schemas it refers to, such as a struct's.
    /// A reference to a name nobody registered rejects the route with
    /// [`RouteError::InvalidSchema`](crate::RouteError::InvalidSchema).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Operation, ResponseDoc};
    ///
    /// let mut operation = Operation::default();
    /// operation.add_response(200, ResponseDoc::content("text/plain; charset=utf-8", JsonSchema::String))?;
    ///
    /// assert_eq!(
    ///     operation.to_value()["responses"]["200"]["content"].to_string(),
    ///     r#"{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}"#,
    /// );
    /// # Ok::<(), fastapi_rust::OperationError>(())
    /// ```
    #[must_use]
    pub fn content(content_type: &str, schema: JsonSchema) -> Self {
        Self {
            content: Some((content_type.to_owned(), schema)),
        }
    }

    fn to_value(&self, status: u16) -> Value {
        let mut object = Map::new();
        object.insert(
            "description".to_owned(),
            Value::from(response_description(status)),
        );
        if let Some((content_type, schema)) = &self.content {
            let mut media = Map::new();
            media.insert("schema".to_owned(), schema.to_value());
            let mut content = Map::new();
            content.insert(content_type.clone(), Value::Object(media));
            object.insert("content".to_owned(), Value::Object(content));
        }
        Value::Object(object)
    }
}

/// The description FastAPI gives a response: "Successful Response" for
/// `2xx`, the reason phrase otherwise, and "Additional Response" for a status
/// that has none.
fn response_description(status: u16) -> &'static str {
    if (200..300).contains(&status) {
        return "Successful Response";
    }
    StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason())
        .unwrap_or("Additional Response")
}

/// True for the statuses whose responses never carry a body (RFC 9110):
/// `1xx`, `204 No Content`, `205 Reset Content` and `304 Not Modified`.
pub(crate) fn is_body_less(status: u16) -> bool {
    (100..200).contains(&status) || matches!(status, 204 | 205 | 304)
}

impl Operation {
    /// Documents the response the operation gives with `status`.
    ///
    /// Documenting the same response twice is accepted once, so both sides
    /// of a `Result` may document the same `200`. Once any response is
    /// documented, the default `200` is no longer rendered.
    ///
    /// # Errors
    ///
    /// - [`OperationError::InvalidStatus`] if `status` is outside
    ///   `100..=999`.
    /// - [`OperationError::EmptyResponseContentType`] if `response` has
    ///   content with an empty or blank content type.
    /// - [`OperationError::ResponseContentNotAllowed`] if `response` has
    ///   content and `status` is `1xx`, `204`, `205` or `304`.
    /// - [`OperationError::InvalidResponseConstraint`] if the schema of
    ///   `response` holds constraints that do not fit their value's type
    ///   or that no value satisfies.
    /// - [`OperationError::ConflictingResponse`] if `status` was already
    ///   documented with other content.
    ///
    /// On error the operation is left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, OperationError, ResponseDoc, Schema};
    ///
    /// let mut operation = Operation::default();
    /// operation.add_response(201, ResponseDoc::content("application/json", u64::schema()))?;
    ///
    /// assert_eq!(operation.to_value()["responses"]["201"]["description"], "Successful Response");
    /// assert_eq!(
    ///     operation.add_response(201, ResponseDoc::empty()),
    ///     Err(OperationError::ConflictingResponse { status: 201 }),
    /// );
    /// # Ok::<(), OperationError>(())
    /// ```
    pub fn add_response(
        &mut self,
        status: u16,
        response: ResponseDoc,
    ) -> Result<(), OperationError> {
        insert_response(&mut self.responses, status, response)
    }

    /// Runs `describe` on this operation and documents every response it
    /// documents under `status` instead of the status it gave.
    ///
    /// This is how [`Status<CODE, T>`](crate::Status) reuses the description
    /// of `T`: whatever `T` answers, the response carries `CODE`, so every
    /// response `T` documents (usually one `200`) moves to `CODE`. When
    /// `describe` documents no response (`T` is `StatusCode`, `Response` or
    /// `Undocumented<U>`), `status` is documented without content, since
    /// the answer carries it anyway. When `describe` documents that the
    /// return type answers a [`ValidationError`](crate::ValidationError),
    /// that answer moves to `status` too: its body, `{"detail": [...]}` as
    /// `application/json`, is documented under `status` and no `422` entry
    /// is added for it (a `422` of validating arguments stays). Everything
    /// else `describe` does (parameters, `may_fail_validation`) applies as
    /// usual.
    ///
    /// # Errors
    ///
    /// [`OperationError::InvalidStatus`] if `status` is outside `100..=999`,
    /// checked before `describe` runs; then the error `describe` returns, or
    /// the error of
    /// [`add_response`](Operation::add_response) for a moved response (such
    /// as [`OperationError::ResponseContentNotAllowed`] when content, a
    /// validation error's body included, moves to `204`). On error the
    /// documented responses are left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, ResponseDoc, Schema};
    ///
    /// let mut operation = Operation::default();
    /// operation.with_status(201, |inner| {
    ///     inner.add_response(200, ResponseDoc::content("application/json", String::schema()))
    /// })?;
    ///
    /// assert!(operation.to_value()["responses"]["200"].is_null());
    /// assert_eq!(operation.to_value()["responses"]["201"]["content"]["application/json"]["schema"]["type"], "string");
    /// # Ok::<(), fastapi_rust::OperationError>(())
    /// ```
    pub fn with_status<F>(&mut self, status: u16, describe: F) -> Result<(), OperationError>
    where
        F: FnOnce(&mut Operation) -> Result<(), OperationError>,
    {
        if !(100..=999).contains(&status) {
            return Err(OperationError::InvalidStatus { status });
        }
        let outer = std::mem::take(&mut self.responses);
        let (validation, validation_answer) = (self.validation, self.validation_answer);
        self.validation_answer = false;
        let described = describe(self);
        let inner = std::mem::replace(&mut self.responses, outer);
        let answers_validation = self.validation_answer;
        if answers_validation {
            // The answer carries `status`, not `422`.
            self.validation = validation;
        }
        self.validation_answer = validation_answer;
        described?;
        let mut moved: Vec<ResponseDoc> = inner.into_values().collect();
        if answers_validation {
            moved.push(validation_body());
        }
        if moved.is_empty() {
            // `describe` documented no response, yet the answer carries
            // `status`: document it, without content.
            moved.push(ResponseDoc::empty());
        }
        let mut responses = self.responses.clone();
        for response in moved {
            insert_response(&mut responses, status, response)?;
        }
        self.responses = responses;
        Ok(())
    }
}

/// The body of a [`ValidationError`](crate::ValidationError) answered with
/// another status than `422`: `{"detail": [...]}` as `application/json`.
fn validation_body() -> ResponseDoc {
    let body = ObjectSchema::new().required("detail", <Vec<Value>>::schema());
    ResponseDoc::content("application/json", JsonSchema::Object(body))
}

/// Adds `response` under `status` to `responses`, with the checks
/// [`Operation::add_response`] documents; `responses` is unchanged on error.
fn insert_response(
    responses: &mut BTreeMap<u16, ResponseDoc>,
    status: u16,
    response: ResponseDoc,
) -> Result<(), OperationError> {
    if !(100..=999).contains(&status) {
        return Err(OperationError::InvalidStatus { status });
    }
    if let Some((content_type, _)) = &response.content {
        if content_type.trim().is_empty() {
            return Err(OperationError::EmptyResponseContentType { status });
        }
        if is_body_less(status) {
            return Err(OperationError::ResponseContentNotAllowed { status });
        }
    }
    if let Some((_, schema)) = &response.content {
        if let Some(error) = constraints::schema_problem(schema) {
            return Err(OperationError::InvalidResponseConstraint { status, error });
        }
    }
    match responses.get(&status) {
        Some(existing) if *existing != response => {
            Err(OperationError::ConflictingResponse { status })
        }
        Some(_) => Ok(()),
        None => {
            responses.insert(status, response);
            Ok(())
        }
    }
}
