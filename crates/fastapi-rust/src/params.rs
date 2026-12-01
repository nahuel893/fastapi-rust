//! Named groups of scalar parameters, read together from one place of the
//! request: the core of [`Query`](crate::Query), and of any extractor that
//! reads named values (headers and cookies build on it too).
//!
//! A group is a type that implements [`Params`]: it lists its parameters, in
//! declaration order, as a tuple of [`Field`]s, each with its name and,
//! optionally, its default. A place of the request that holds named values
//! implements [`ParamSource`]. Then:
//!
//! - [`extract`] reads every parameter from the source with the same
//!   [`FromParam`] parsers as `Path`, and reports every problem in one
//!   [`ValidationError`], in declaration order;
//! - [`describe`] documents every parameter in the route's [`Operation`].
//!
//! The default of a parameter is declared once, in [`Params::fields`], and
//! both functions read it from there: a request without the parameter gets
//! exactly the value the documentation publishes as `schema.default`.
//!
//! # Examples
//!
//! ```
//! use fastapi_rust::params::{self, Field, ParamValues, Params};
//! use fastapi_rust::QuerySource;
//!
//! struct Page {
//!     skip: u32,
//!     limit: u32,
//! }
//!
//! impl Params for Page {
//!     type Values = (u32, u32);
//!
//!     fn fields() -> <Self::Values as ParamValues>::Fields {
//!         (Field::new("skip").default(0), Field::new("limit").default(10))
//!     }
//!
//!     fn from_values((skip, limit): Self::Values) -> Self {
//!         Self { skip, limit }
//!     }
//! }
//!
//! let page: Page = params::extract(&QuerySource::new("limit=25"))?;
//!
//! assert_eq!((page.skip, page.limit), (0, 25));
//! # Ok::<(), fastapi_rust::ValidationError>(())
//! ```

use std::borrow::Cow;
use std::fmt::Write as _;

use serde_json::Value;

use crate::constraints::{At, Bound, Constrainable, Constraints, Measure};
use crate::operation::{Operation, OperationError, Parameter, ParameterLocation};
use crate::param::FromParam;
use crate::path::not_unicode;
use crate::schema::Schema;
use crate::validation::{ErrorDetail, Loc, ValidationError};

/// A named group of scalar parameters, read together from one place of the
/// request. Implemented by hand now; a derive macro can generate it later.
///
/// `Values` is the tuple of the parameters' types and [`fields`](Params::fields)
/// the tuple of their [`Field`]s, in the same order: the compiler checks that
/// every value has its field. A type in `Values` is any [`ParamValue`]: a
/// [`FromParam`] type (one value, required unless its field has a default),
/// an `Option` of one (zero or one value) or a `Vec` of one (zero or more).
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Field, Json, ParamValues, Params, Query};
/// use serde_json::{Value, json};
///
/// struct Search {
///     q: String,
///     skip: u32,
///     limit: u32,
///     tags: Vec<String>,
///     sort: Option<String>,
/// }
///
/// impl Params for Search {
///     type Values = (String, u32, u32, Vec<String>, Option<String>);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (
///             Field::new("q"),
///             Field::new("skip").default(0),
///             Field::new("limit").default(10),
///             Field::new("tags"),
///             Field::new("sort"),
///         )
///     }
///
///     fn from_values((q, skip, limit, tags, sort): Self::Values) -> Self {
///         Self { q, skip, limit, tags, sort }
///     }
/// }
///
/// async fn search(Query(search): Query<Search>) -> Json<Value> {
///     Json(json!({"q": search.q, "skip": search.skip, "limit": search.limit}))
/// }
///
/// let app = FastApi::new().get("/search", search);
/// ```
pub trait Params: Sized {
    /// The parameter types, in declaration order: a tuple of
    /// [`ParamValue`]s.
    type Values: ParamValues;

    /// Name and default of each parameter, in the same order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValues, Params};
    ///
    /// struct Limit(u32);
    ///
    /// impl Params for Limit {
    ///     type Values = (u32,);
    ///
    ///     fn fields() -> <Self::Values as ParamValues>::Fields {
    ///         (Field::new("limit").default(10),)
    ///     }
    ///
    ///     fn from_values((limit,): Self::Values) -> Self {
    ///         Self(limit)
    ///     }
    /// }
    ///
    /// assert_eq!(Limit::fields().0.name(), "limit");
    /// ```
    fn fields() -> <Self::Values as ParamValues>::Fields;

    /// Builds the group once every value was read and validated.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValues, Params};
    ///
    /// struct Name(String);
    ///
    /// impl Params for Name {
    ///     type Values = (String,);
    ///
    ///     fn fields() -> <Self::Values as ParamValues>::Fields {
    ///         (Field::new("name"),)
    ///     }
    ///
    ///     fn from_values((name,): Self::Values) -> Self {
    ///         Self(name)
    ///     }
    /// }
    ///
    /// assert_eq!(Name::from_values(("Ada".to_owned(),)).0, "Ada");
    /// ```
    fn from_values(values: Self::Values) -> Self;
}

/// One declared parameter: its name and, optionally, its default and its
/// constraints.
///
/// Constraints ([`gt`](Field::gt), [`ge`](Field::ge), [`lt`](Field::lt),
/// [`le`](Field::le), [`min_length`](Field::min_length),
/// [`max_length`](Field::max_length)) are FastAPI's `Query(ge=1)` and the
/// like: declared once here, published in the parameter's schema and
/// enforced on every request, with Pydantic's errors. A parameter without
/// constraints is read exactly as before: the check is skipped.
///
/// # Examples
///
/// ```
/// use fastapi_rust::Field;
///
/// let q: Field<String> = Field::new("q").min_length(3);
/// let limit: Field<u32> = Field::new("limit").default(10).ge(1).le(100);
///
/// assert!(!q.has_default());
/// assert_eq!(limit.default_json(), Some(serde_json::json!(10)));
/// ```
#[derive(Debug, Clone)]
pub struct Field<T> {
    name: &'static str,
    default: Option<FieldDefault<T>>,
    rules: Option<Rules<T>>,
}

/// The constraints of a parameter and how to measure its value.
///
/// The measuring function is chosen where the first constraint is set
/// (where `T: Constrainable` is known), so reading a value needs no
/// `Constrainable` bound and a parameter without constraints pays nothing.
#[derive(Debug, Clone)]
struct Rules<T> {
    constraints: Constraints,
    measure: for<'v> fn(&'v T) -> Measure<'v>,
}

impl<T> Rules<T> {
    /// Checks `value`, read from `text`, pushing one error per violated
    /// constraint. True when it meets them all.
    fn check(
        &self,
        value: &T,
        text: &str,
        loc: &impl Fn() -> Loc,
        errors: &mut Vec<ErrorDetail>,
    ) -> bool {
        self.constraints
            .check_text((self.measure)(value), text, loc, errors)
    }
}

/// A default value and how to write it in the documentation.
///
/// The conversion is a plain function pointer, chosen where the default is
/// set (where `T: Into<Value>` is known), so that reading a value needs no
/// `Into<Value>` bound and no conversion.
#[derive(Debug, Clone)]
struct FieldDefault<T> {
    value: T,
    to_json: fn(&T) -> Value,
}

impl<T> Field<T> {
    /// Declares a parameter named `name`, with no default.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    ///
    /// const Q: Field<String> = Field::new("q");
    ///
    /// assert_eq!(Q.name(), "q");
    /// ```
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            default: None,
            rules: None,
        }
    }

    /// The name the parameter is sent under.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    ///
    /// assert_eq!(Field::<u8>::new("page").name(), "page");
    /// ```
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// True when the parameter has a default.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    ///
    /// assert!(Field::new("skip").default(0_u32).has_default());
    /// assert!(!Field::<u32>::new("skip").has_default());
    /// ```
    #[must_use]
    pub fn has_default(&self) -> bool {
        self.default.is_some()
    }

    /// The default as the documentation publishes it, if there is one.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    /// use serde_json::json;
    ///
    /// assert_eq!(Field::new("sort").default("name".to_owned()).default_json(), Some(json!("name")));
    /// assert_eq!(Field::<String>::new("sort").default_json(), None);
    /// ```
    #[must_use]
    pub fn default_json(&self) -> Option<Value> {
        self.default
            .as_ref()
            .map(|default| (default.to_json)(&default.value))
    }

    /// The default value, if there is one.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    ///
    /// assert_eq!(Field::new("limit").default(10_u32).into_default(), Some(10));
    /// ```
    #[must_use]
    pub fn into_default(self) -> Option<T> {
        self.default.map(|default| default.value)
    }

    /// The constraints declared on the parameter; empty when none.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field};
    ///
    /// assert_eq!(Field::<u8>::new("n").ge(1).constraints(), Constraints::new().ge(1));
    /// assert!(Field::<u8>::new("n").constraints().is_empty());
    /// ```
    #[must_use]
    pub fn constraints(&self) -> Constraints {
        self.rules
            .as_ref()
            .map_or_else(Constraints::new, |rules| rules.constraints)
    }

    /// `schema` with the parameter's constraints, if it has any.
    fn publish(&self, schema: crate::schema::JsonSchema) -> crate::schema::JsonSchema {
        match &self.rules {
            Some(rules) => rules.constraints.apply(schema),
            None => schema,
        }
    }
}

impl<T: Constrainable> Field<T> {
    /// The value must be greater than `bound`: FastAPI's `gt`. Published
    /// as `exclusiveMinimum`; a smaller or equal value is a `greater_than`
    /// error.
    ///
    /// The bound is an integer for an integer parameter and a finite number
    /// for a float one; any other bound, or a set of constraints no value of
    /// the type satisfies, is refused when the app is built
    /// ([`OperationError::InvalidConstraint`]). On an `Option` parameter the
    /// constraint applies to the value when it is sent.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValue, ParameterLocation};
    ///
    /// let price = Field::<f64>::new("price").gt(0);
    /// let mut errors = Vec::new();
    /// let raw = [fastapi_rust::RawParam::Text("0".into())];
    ///
    /// assert_eq!(f64::read(price, ParameterLocation::Query, raw.into_iter(), &mut errors), None);
    /// assert_eq!(errors[0].kind(), "greater_than");
    /// ```
    #[must_use]
    pub fn gt(self, bound: impl Into<Bound>) -> Self {
        self.constrain(|constraints| constraints.gt(bound))
    }

    /// The value must be greater than or equal to `bound`: FastAPI's `ge`.
    /// Published as `minimum` (the tighter of it and the type's own);
    /// a smaller value is a `greater_than_equal` error. See [`gt`](Field::gt)
    /// for the rules on bounds.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field, ParamValue, Parameter, ParameterLocation, Schema};
    ///
    /// let limit = Field::<u32>::new("limit").ge(1);
    /// let schema = Constraints::new().ge(1).apply(u32::schema());
    ///
    /// assert_eq!(
    ///     u32::parameter(&limit, ParameterLocation::Query),
    ///     Parameter::new(ParameterLocation::Query, "limit", true, schema.clone()),
    /// );
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"integer","minimum":1,"maximum":4294967295}"#);
    /// ```
    #[must_use]
    pub fn ge(self, bound: impl Into<Bound>) -> Self {
        self.constrain(|constraints| constraints.ge(bound))
    }

    /// The value must be less than `bound`: FastAPI's `lt`. Published as
    /// `exclusiveMaximum`; a larger or equal value is a `less_than` error.
    /// See [`gt`](Field::gt) for the rules on bounds.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field};
    ///
    /// assert_eq!(Field::<f32>::new("ratio").lt(1).constraints(), Constraints::new().lt(1));
    /// ```
    #[must_use]
    pub fn lt(self, bound: impl Into<Bound>) -> Self {
        self.constrain(|constraints| constraints.lt(bound))
    }

    /// The value must be less than or equal to `bound`: FastAPI's `le`.
    /// Published as `maximum` (the tighter of it and the type's own); a
    /// larger value is a `less_than_equal` error. See [`gt`](Field::gt) for
    /// the rules on bounds.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field};
    ///
    /// assert_eq!(Field::<i64>::new("n").le(100).constraints(), Constraints::new().le(100));
    /// ```
    #[must_use]
    pub fn le(self, bound: impl Into<Bound>) -> Self {
        self.constrain(|constraints| constraints.le(bound))
    }

    /// The text must have at least `length` characters (Unicode code
    /// points, not bytes): FastAPI's `min_length`. Published as
    /// `minLength`; a shorter text is a `string_too_short` error. Only for
    /// a parameter whose schema is a string; refused on any other when the
    /// app is built.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field};
    ///
    /// assert_eq!(Field::<String>::new("q").min_length(3).constraints(), Constraints::new().min_length(3));
    /// ```
    #[must_use]
    pub fn min_length(self, length: usize) -> Self {
        self.constrain(|constraints| constraints.min_length(length))
    }

    /// The text must have at most `length` characters (Unicode code
    /// points, not bytes): FastAPI's `max_length`. Published as
    /// `maxLength`; a longer text is a `string_too_long` error. See
    /// [`min_length`](Field::min_length).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Field};
    ///
    /// let q = Field::<Option<String>>::new("q").max_length(50);
    /// assert_eq!(q.constraints(), Constraints::new().max_length(50));
    /// ```
    #[must_use]
    pub fn max_length(self, length: usize) -> Self {
        self.constrain(|constraints| constraints.max_length(length))
    }

    /// Changes the constraints with `change`.
    fn constrain(mut self, change: impl FnOnce(Constraints) -> Constraints) -> Self {
        self.rules = Some(Rules {
            constraints: change(self.constraints()),
            measure: T::measure,
        });
        self
    }
}

impl<T: FromParam + Into<Value> + Clone> Field<T> {
    /// Makes the parameter optional: a request without it yields `value`,
    /// and the documentation publishes it as `schema.default`.
    ///
    /// A value sent by the request is still validated; only an absent one
    /// takes the default.
    ///
    /// A default whose JSON form is `null`, such as a NaN or infinite float,
    /// cannot be published under the parameter's schema: the route that
    /// reads it is rejected when registered, with
    /// [`OperationError::InvalidDefault`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Field;
    /// use serde_json::json;
    ///
    /// let limit = Field::new("limit").default(10_u32);
    ///
    /// assert_eq!(limit.default_json(), Some(json!(10)));
    /// assert_eq!(limit.into_default(), Some(10));
    /// ```
    #[must_use]
    pub fn default(self, value: T) -> Self {
        Self {
            default: Some(FieldDefault {
                value,
                to_json: |value: &T| value.clone().into(),
            }),
            ..self
        }
    }
}

/// How one parameter is read from the raw values sent under its name, and
/// how it is documented.
///
/// Implemented for `T: FromParam` (one value, required unless it has a
/// default), `Option<T>` (zero or one) and `Vec<T>` (zero or more). To read a
/// type of your own, implement [`FromParam`] for it rather than this trait.
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
///
/// use fastapi_rust::{Field, ParamValue, ParameterLocation, RawParam};
///
/// let raw = [RawParam::Text(Cow::Borrowed("1")), RawParam::Text(Cow::Borrowed("2"))];
/// let mut errors = Vec::new();
///
/// let last = u8::read(Field::new("n"), ParameterLocation::Query, raw.clone().into_iter(), &mut errors);
/// let all = <Vec<u8>>::read(Field::new("n"), ParameterLocation::Query, raw.into_iter(), &mut errors);
///
/// assert_eq!(last, Some(2));
/// assert_eq!(all, Some(vec![1, 2]));
/// assert!(errors.is_empty());
/// ```
pub trait ParamValue: Sized {
    /// Reads the parameter `field` from `raw`, every value the request sent
    /// under its name, in request order.
    ///
    /// Every problem is pushed to `errors`, located at
    /// `[location, name]` (or `[location, name, index]` for an item), and
    /// the result is then `None`. `None` is only returned after at least one
    /// error was pushed.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValue, ParameterLocation};
    ///
    /// let mut errors = Vec::new();
    /// let value = u8::read(Field::new("n"), ParameterLocation::Query, std::iter::empty(), &mut errors);
    ///
    /// assert_eq!(value, None);
    /// assert_eq!(errors[0].kind(), "missing");
    /// ```
    fn read<'r>(
        field: Field<Self>,
        location: ParameterLocation,
        raw: impl Iterator<Item = RawParam<'r>>,
        errors: &mut Vec<ErrorDetail>,
    ) -> Option<Self>;

    /// The documentation of the parameter `field`, read from `location`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValue, Parameter, ParameterLocation, Schema};
    ///
    /// assert_eq!(
    ///     u8::parameter(&Field::new("n"), ParameterLocation::Query),
    ///     Parameter::new(ParameterLocation::Query, "n", true, u8::schema()),
    /// );
    /// ```
    fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter;

    /// Registers in `operation` the named schemas that the schema of
    /// [`parameter`](Self::parameter) refers to, through
    /// [`Operation::schema_of`], so that they are published. The default
    /// registers nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, ParamValue};
    ///
    /// let mut operation = Operation::default();
    /// <Vec<u8>>::register_schemas(&mut operation);
    ///
    /// assert!(operation.to_value().get("parameters").is_none());
    /// ```
    fn register_schemas(operation: &mut Operation) {
        let _ = operation;
    }
}

/// A tuple of 1 to 16 [`ParamValue`]s; `Fields` is the matching tuple of
/// [`Field`]s.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Field, ParamValues, QuerySource};
///
/// let fields = (Field::new("q"), Field::new("limit").default(10));
/// let values = <(String, u32)>::read(fields, &QuerySource::new("q=rust"))?;
///
/// assert_eq!(values, ("rust".to_owned(), 10));
/// # Ok::<(), fastapi_rust::ValidationError>(())
/// ```
pub trait ParamValues: Sized {
    /// The tuple of one [`Field`] per value, in the same order.
    type Fields;

    /// Reads every value from `source`, in declaration order.
    ///
    /// # Errors
    ///
    /// A [`ValidationError`] holding every problem of every parameter, in
    /// declaration order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, ParamValues, QuerySource};
    ///
    /// let fields = (Field::new("a"), Field::new("b"));
    /// let error = <(u8, u8)>::read(fields, &QuerySource::new("b=x")).unwrap_err();
    ///
    /// assert_eq!(error.details().len(), 2);
    /// ```
    fn read(fields: Self::Fields, source: &impl ParamSource) -> Result<Self, ValidationError>;

    /// Adds one parameter per field to `operation`, read from `location`, in
    /// declaration order.
    ///
    /// # Errors
    ///
    /// The [`OperationError`] of [`Operation::add_parameter`]: two fields
    /// with one name, an empty name, a name another argument declared, or a
    /// default with no JSON form ([`OperationError::InvalidDefault`]).
    /// Also [`OperationError::InvalidHeaderName`] for a header field whose
    /// name is not a valid lowercase header name, and
    /// [`OperationError::InvalidCookieName`] for a cookie field whose name is
    /// not [`cookie::is_name`](crate::cookie::is_name).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Field, Operation, ParamValues, ParameterLocation};
    ///
    /// let mut operation = Operation::default();
    /// <(String, u32)>::describe(
    ///     (Field::new("q"), Field::new("limit").default(10)),
    ///     ParameterLocation::Query,
    ///     &mut operation,
    /// )?;
    ///
    /// assert_eq!(operation.to_value()["parameters"][1]["schema"]["default"], 10);
    /// # Ok::<(), fastapi_rust::OperationError>(())
    /// ```
    fn describe(
        fields: Self::Fields,
        location: ParameterLocation,
        operation: &mut Operation,
    ) -> Result<(), OperationError>;

    /// [`ParamValue::register_schemas`] of every value, in declaration
    /// order. [`params::describe`](describe) calls it; the default registers
    /// nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, ParamValues};
    ///
    /// let mut operation = Operation::default();
    /// <(String, u32)>::register_schemas(&mut operation);
    ///
    /// assert!(operation.to_value().get("parameters").is_none());
    /// ```
    fn register_schemas(operation: &mut Operation) {
        let _ = operation;
    }
}

/// One raw value as the request carried it.
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
///
/// use fastapi_rust::RawParam;
///
/// let text = RawParam::Text(Cow::Borrowed("rust"));
/// let raw = RawParam::NotUnicode(Cow::Borrowed("a%FFb"));
///
/// assert_ne!(text, raw);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawParam<'a> {
    /// The decoded text.
    Text(Cow<'a, str>),
    /// A value that is not valid text, for sources that keep raw bytes. It
    /// holds the value as the request wrote it (escaped as the source
    /// chooses), and is reported as a `string_unicode` error with that text
    /// as `input`.
    NotUnicode(Cow<'a, str>),
}

impl<'a> RawParam<'a> {
    /// The raw value of `bytes`, for sources that keep raw bytes (headers,
    /// cookies): [`Text`](RawParam::Text) when they are valid UTF-8, and
    /// otherwise [`NotUnicode`](RawParam::NotUnicode) with each byte that is
    /// not part of valid UTF-8 written `\xNN` (as Python's
    /// `backslashreplace`), the rest kept as text.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::borrow::Cow;
    ///
    /// use fastapi_rust::RawParam;
    ///
    /// assert_eq!(RawParam::from_bytes("café".as_bytes()), RawParam::Text(Cow::Borrowed("café")));
    /// assert_eq!(
    ///     RawParam::from_bytes(b"caf\xe9!"),
    ///     RawParam::NotUnicode(Cow::Owned("caf\\xe9!".to_owned()))
    /// );
    /// ```
    #[must_use]
    pub fn from_bytes(bytes: &'a [u8]) -> Self {
        if let Ok(text) = std::str::from_utf8(bytes) {
            return Self::Text(Cow::Borrowed(text));
        }
        let mut escaped = String::with_capacity(bytes.len() * 4);
        for chunk in bytes.utf8_chunks() {
            escaped.push_str(chunk.valid());
            for byte in chunk.invalid() {
                // Writing to a `String` cannot fail.
                let _ = write!(escaped, "\\x{byte:02x}");
            }
        }
        Self::NotUnicode(Cow::Owned(escaped))
    }
}

/// A place of the request that holds named values: the query string, the
/// headers, the cookies.
///
/// # Examples
///
/// A source over a fixed list of pairs:
///
/// ```
/// use std::borrow::Cow;
///
/// use fastapi_rust::params::{self, ParamSource, RawParam};
/// use fastapi_rust::{Field, ParamValues, ParameterLocation, Params};
///
/// struct Pairs(Vec<(&'static str, &'static str)>);
///
/// impl ParamSource for Pairs {
///     fn location(&self) -> ParameterLocation {
///         ParameterLocation::Query
///     }
///
///     fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
///         self.0
///             .iter()
///             .filter(move |(key, _)| *key == name)
///             .map(|(_, value)| RawParam::Text(Cow::Borrowed(*value)))
///     }
/// }
///
/// struct Id(u32);
///
/// impl Params for Id {
///     type Values = (u32,);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("id"),)
///     }
///
///     fn from_values((id,): Self::Values) -> Self {
///         Self(id)
///     }
/// }
///
/// let id: Id = params::extract(&Pairs(vec![("id", "7")]))?;
/// assert_eq!(id.0, 7);
/// # Ok::<(), fastapi_rust::ValidationError>(())
/// ```
pub trait ParamSource {
    /// The part of the request the values come from: the first key of the
    /// `loc` of every error [`extract`] reports. It is read once per
    /// extraction, so all the errors of one group share it.
    ///
    /// [`describe`] does not read it: it takes its own `location`, since it
    /// runs when the route is registered, before any request (and any
    /// source) exists. An extractor passes the same location to both, as
    /// [`Query`](crate::Query) does with [`ParameterLocation::Query`];
    /// nothing checks that they agree.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ParamSource, ParameterLocation, QuerySource};
    ///
    /// assert_eq!(QuerySource::new("").location(), ParameterLocation::Query);
    /// ```
    fn location(&self) -> ParameterLocation;

    /// Every value sent under `name`, in request order.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::borrow::Cow;
    ///
    /// use fastapi_rust::{ParamSource, QuerySource, RawParam};
    ///
    /// let source = QuerySource::new("tag=a&x=1&tag=b");
    /// let tags: Vec<RawParam<'_>> = source.values("tag").collect();
    ///
    /// assert_eq!(tags, [RawParam::Text(Cow::Borrowed("a")), RawParam::Text(Cow::Borrowed("b"))]);
    /// ```
    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>>;
}

/// Reads and validates `P` from `source`, collecting every error.
///
/// # Errors
///
/// A [`ValidationError`] with every problem of every parameter, in
/// declaration order: a required parameter that is absent (`missing`), a
/// value its type does not accept, an item of a repeated parameter
/// (located at its index), a value that is not valid text
/// (`string_unicode`).
///
/// # Examples
///
/// ```
/// use fastapi_rust::params::{self, Field, ParamValues, Params};
/// use fastapi_rust::QuerySource;
///
/// struct Search {
///     q: String,
///     limit: u32,
/// }
///
/// impl Params for Search {
///     type Values = (String, u32);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("q"), Field::new("limit").default(10))
///     }
///
///     fn from_values((q, limit): Self::Values) -> Self {
///         Self { q, limit }
///     }
/// }
///
/// let search: Search = params::extract(&QuerySource::new("q=rust"))?;
/// assert_eq!((search.q.as_str(), search.limit), ("rust", 10));
///
/// let error = params::extract::<Search>(&QuerySource::new("limit=x")).err().unwrap();
/// assert_eq!(error.details()[0].kind(), "missing");
/// assert_eq!(error.details()[1].kind(), "int_parsing");
/// # Ok::<(), fastapi_rust::ValidationError>(())
/// ```
pub fn extract<P: Params>(source: &impl ParamSource) -> Result<P, ValidationError> {
    P::Values::read(P::fields(), source).map(P::from_values)
}

/// Adds one parameter per field of `P` to `operation`, in `location`, and
/// documents the `422` response.
///
/// A field with a default is documented `required: false`, its default
/// published as `schema.default`; an `Option` or `Vec` field is
/// `required: false`; any other field `required: true`. The named schemas
/// the fields refer to are registered through [`Operation::schema_of`]
/// ([`ParamValues::register_schemas`]), so they are published.
///
/// # Errors
///
/// The [`OperationError`] of [`Operation::add_parameter`]: two fields with
/// one name, an empty name, a name another argument already declared in
/// `location`, or a default with no JSON form, such as a NaN or infinite
/// float ([`OperationError::InvalidDefault`]). Also
/// [`OperationError::InvalidHeaderName`] and
/// [`OperationError::InvalidCookieName`] for a field name that cannot be sent
/// in a header or a cookie.
///
/// # Examples
///
/// ```
/// use fastapi_rust::params::{self, Field, ParamValues, Params};
/// use fastapi_rust::{Operation, ParameterLocation};
///
/// struct Page {
///     skip: u32,
/// }
///
/// impl Params for Page {
///     type Values = (u32,);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("skip").default(0),)
///     }
///
///     fn from_values((skip,): Self::Values) -> Self {
///         Self { skip }
///     }
/// }
///
/// let mut operation = Operation::default();
/// params::describe::<Page>(ParameterLocation::Query, &mut operation)?;
/// let parameter = &operation.to_value()["parameters"][0];
///
/// assert_eq!(parameter["required"], false);
/// assert_eq!(parameter["schema"]["default"], 0);
/// # Ok::<(), fastapi_rust::OperationError>(())
/// ```
pub fn describe<P: Params>(
    location: ParameterLocation,
    operation: &mut Operation,
) -> Result<(), OperationError> {
    operation.may_fail_validation();
    P::Values::register_schemas(operation);
    P::Values::describe(P::fields(), location, operation)
}

/// The location of a parameter: `[location, name]`.
fn field_loc(location: ParameterLocation, name: &str) -> Loc {
    Loc::new().key(&location.to_string()).key(name)
}

/// The error for a required parameter the request did not send.
fn missing(loc: Loc) -> ErrorDetail {
    ErrorDetail::new("missing", loc, "Field required", ())
}

/// Converts one raw value into the parameter's value with `wrap`, and
/// checks it against the constraints of its type (its
/// [`validate`](crate::Schema::validate)) and then against `rules`, or
/// pushes its errors, located at `loc()` with the text as `input`.
///
/// When the type refuses the text as out of its range, the constraints of
/// `rules` on that side replace the type's bound in the schema, so they
/// are the ones reported: see [`Constraints::check_out_of_range`].
fn parse<T: FromParam, V>(
    raw: RawParam<'_>,
    loc: impl Fn() -> Loc,
    rules: Option<&Rules<V>>,
    wrap: impl FnOnce(T) -> V,
    errors: &mut Vec<ErrorDetail>,
) -> Option<V> {
    match raw {
        RawParam::Text(text) => match T::from_param(&text) {
            Ok(value) => {
                let valid = validate_param(&value, &text, &loc, errors);
                let value = wrap(value);
                let checked = rules.is_none_or(|rules| rules.check(&value, &text, &loc, errors));
                (valid && checked).then_some(value)
            }
            Err(error) => {
                let mut found = Vec::new();
                let replaced = rules.is_some_and(|rules| {
                    rules
                        .constraints
                        .check_out_of_range(&error, &text, &loc, &mut found)
                });
                if !replaced {
                    errors.push(ErrorDetail::from_param(loc(), &text, &error));
                }
                errors.append(&mut found);
                None
            }
        },
        RawParam::NotUnicode(raw) => {
            errors.push(not_unicode(loc(), &raw));
            None
        }
    }
}

/// Checks a parameter's value, read from `text`, against the constraints
/// of its type (its [`validate`](crate::Schema::validate)), pushing each
/// error at `loc()` (and below, if the type reports deeper) with the text
/// as `input`. True when nothing was pushed. Shared with `Path`, whose
/// schema publishes the same constraints.
pub(crate) fn validate_param<T: Schema>(
    value: &T,
    text: &str,
    loc: &impl Fn() -> Loc,
    errors: &mut Vec<ErrorDetail>,
) -> bool {
    let mut found = Vec::new();
    value.validate(At::root(), &mut found);
    let valid = found.is_empty();
    for mut detail in found {
        let mut at = loc();
        at.extend(detail.loc().segments().iter().cloned());
        detail.relocate(at, Value::from(text));
        errors.push(detail);
    }
    valid
}

// One value; the last one wins when the request sends several, as in
// FastAPI.
impl<T: FromParam> ParamValue for T {
    fn read<'r>(
        field: Field<Self>,
        location: ParameterLocation,
        raw: impl Iterator<Item = RawParam<'r>>,
        errors: &mut Vec<ErrorDetail>,
    ) -> Option<Self> {
        let name = field.name;
        if let Some(raw) = raw.last() {
            let loc = || field_loc(location, name);
            return parse(raw, loc, field.rules.as_ref(), |value| value, errors);
        }
        let default = field.into_default();
        if default.is_none() {
            errors.push(missing(field_loc(location, name)));
        }
        default
    }

    fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter {
        let schema = field.publish(T::schema());
        let parameter = Parameter::new(location, field.name, !field.has_default(), schema);
        match field.default_json() {
            Some(default) => parameter.with_default(default),
            None => parameter,
        }
    }

    fn register_schemas(operation: &mut Operation) {
        operation.schema_of::<T>();
    }
}

// Zero or one value: `None` when absent, the last one when sent several
// times. A value that does not convert is an error, not `None`. Documented
// with the schema of `T`, not required.
impl<T: FromParam> ParamValue for Option<T> {
    fn read<'r>(
        field: Field<Self>,
        location: ParameterLocation,
        raw: impl Iterator<Item = RawParam<'r>>,
        errors: &mut Vec<ErrorDetail>,
    ) -> Option<Self> {
        match raw.last() {
            Some(raw) => {
                let loc = || field_loc(location, field.name);
                parse(raw, loc, field.rules.as_ref(), Some, errors)
            }
            None => Some(None),
        }
    }

    fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter {
        Parameter::new(location, field.name, false, field.publish(T::schema()))
    }

    fn register_schemas(operation: &mut Operation) {
        operation.schema_of::<T>();
    }
}

// Zero or more values, in request order; none is an empty vector. An item
// that does not convert is located at its index. Documented as an array, not
// required.
impl<T: FromParam> ParamValue for Vec<T> {
    fn read<'r>(
        field: Field<Self>,
        location: ParameterLocation,
        raw: impl Iterator<Item = RawParam<'r>>,
        errors: &mut Vec<ErrorDetail>,
    ) -> Option<Self> {
        let before = errors.len();
        let items: Vec<T> = raw
            .enumerate()
            .filter_map(|(index, raw)| {
                let loc = || field_loc(location, field.name).index(index);
                parse(raw, loc, None::<&Rules<T>>, |value| value, errors)
            })
            .collect();
        (errors.len() == before).then_some(items)
    }

    fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter {
        Parameter::new(location, field.name, false, <Vec<T>>::schema())
    }

    fn register_schemas(operation: &mut Operation) {
        operation.schema_of::<Vec<T>>();
    }
}

/// Reads one field from `source`.
///
/// The field reads into its own list of errors, appended to `errors` after,
/// so an implementation cannot remove the errors of other fields. A
/// [`ParamValue`] promises to push an error whenever it returns `None`; if an
/// implementation breaks that promise, an error located at the field is
/// reported here anyway, so a request is never rejected with an empty
/// `detail` nor with an error that names no field.
fn read_field<V: ParamValue>(
    field: Field<V>,
    source: &impl ParamSource,
    errors: &mut Vec<ErrorDetail>,
) -> Option<V> {
    let name = field.name;
    let location = source.location();
    // Empty until the field has an error: no allocation on success.
    let mut own = Vec::new();
    let value = V::read(field, location, source.values(name), &mut own);
    if value.is_none() && own.is_empty() {
        own.push(ErrorDetail::new(
            "value_error",
            field_loc(location, name),
            "Value error, the value could not be read",
            (),
        ));
    }
    errors.append(&mut own);
    value
}

/// A source whose location was read once, so that every field of one group
/// is read, and every error located, in the same place.
struct Located<'s, S> {
    source: &'s S,
    location: ParameterLocation,
}

impl<'s, S: ParamSource> Located<'s, S> {
    fn new(source: &'s S) -> Self {
        Self {
            source,
            location: source.location(),
        }
    }
}

impl<S: ParamSource> ParamSource for Located<'_, S> {
    fn location(&self) -> ParameterLocation {
        self.location
    }

    fn values<'v>(&'v self, name: &str) -> impl Iterator<Item = RawParam<'v>> {
        self.source.values(name)
    }
}

/// Implements `ParamValues` for the tuple of the listed types.
macro_rules! impl_param_values {
    ($($ty:ident),+) => {
        impl<$($ty: ParamValue,)+> ParamValues for ($($ty,)+) {
            type Fields = ($(Field<$ty>,)+);

            fn register_schemas(operation: &mut Operation) {
                $($ty::register_schemas(operation);)+
            }

            #[allow(non_snake_case)]
            fn read(
                fields: Self::Fields,
                source: &impl ParamSource,
            ) -> Result<Self, ValidationError> {
                let ($($ty,)+) = fields;
                let source = &Located::new(source);
                let mut errors = Vec::new();
                // In declaration order, every field read even after an
                // error, so that every problem is reported.
                $(let $ty = read_field::<$ty>($ty, source, &mut errors);)+
                match ($($ty,)+) {
                    ($(Some($ty),)+) if errors.is_empty() => Ok(($($ty,)+)),
                    _ => Err(rejection(errors)),
                }
            }

            #[allow(non_snake_case)]
            fn describe(
                fields: Self::Fields,
                location: ParameterLocation,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                let ($($ty,)+) = fields;
                $(
                    check_name(location, $ty.name)?;
                    operation.add_parameter($ty::parameter(&$ty, location))?;
                )+
                Ok(())
            }
        }
    };
}

/// Checks that `name` can be sent in `location`: a header field needs a
/// valid lowercase header name, a cookie field a name a `Cookie` header can
/// carry ([`cookie::is_name`](crate::cookie::is_name)). An empty name is left to
/// [`Operation::add_parameter`], which reports it as
/// [`OperationError::EmptyParameterName`] for every location.
fn check_name(location: ParameterLocation, name: &str) -> Result<(), OperationError> {
    if name.is_empty() {
        return Ok(());
    }
    match location {
        ParameterLocation::Header if !crate::header::is_lowercase_name(name) => {
            Err(OperationError::InvalidHeaderName {
                name: name.to_owned(),
            })
        }
        ParameterLocation::Cookie if !crate::cookie::is_name(name.as_bytes()) => {
            Err(OperationError::InvalidCookieName {
                name: name.to_owned(),
            })
        }
        _ => Ok(()),
    }
}

/// The error for a group whose fields were read with `errors`. `read_field`
/// pushes at least one error for every field that failed, so `errors` is
/// never empty here; the fallback keeps the function total.
fn rejection(errors: Vec<ErrorDetail>) -> ValidationError {
    ValidationError::from_details(errors).unwrap_or_else(|| {
        ValidationError::new(ErrorDetail::new(
            "value_error",
            Loc::new(),
            "Value error, the value could not be read",
            (),
        ))
    })
}

impl_param_values!(T1);
impl_param_values!(T1, T2);
impl_param_values!(T1, T2, T3);
impl_param_values!(T1, T2, T3, T4);
impl_param_values!(T1, T2, T3, T4, T5);
impl_param_values!(T1, T2, T3, T4, T5, T6);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
impl_param_values!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
impl_param_values!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15
);
impl_param_values!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16
);
