//! Named schemas: the `components.schemas` of the OpenAPI document.
//!
//! A struct is documented once, under a name, and referred to everywhere
//! else with `{"$ref": "#/components/schemas/<name>"}`. [`Definitions`]
//! gathers those named schemas while the schemas of a route are built.
//!
//! The collection is critical algorithm C3 of the design. Its Lean model is
//! `proofs/FastapiRustProofs/SchemaComponents.lean`, which proves that it
//! terminates on recursive types, that every reference in a checked result
//! has a definition, and that one name never holds two different types.
//! [`Definitions::define`] follows `visit` there, [`Definitions::finish`]
//! follows `finish`, and the merge the app does across routes
//! (`conflicts_with` and `absorb` below) follows `merge`.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::Value;

use crate::constraints::{self, ConstraintError};
use crate::schema::{COMPONENTS_PREFIX, JsonSchema, Schema};

/// The named schemas a set of types refer to, gathered by type.
///
/// A type that is documented by name implements [`Schema::definitions`] by
/// calling [`define`](Definitions::define), and returns
/// [`JsonSchema::reference`] from [`Schema::schema`]. The name is claimed for
/// the type *before* its schema is built, so a type that refers to itself,
/// directly or through other types, terminates: the second time its name is
/// asked for, it is already there.
///
/// Problems are not reported as they happen but gathered, so that
/// [`finish`](Definitions::finish) can report all of them at once.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Definitions, JsonSchema, ObjectSchema, Schema};
///
/// /// `struct Item { name: String, price: f64, tags: Vec<String> }`
/// struct Item;
///
/// impl Schema for Item {
///     fn schema() -> JsonSchema {
///         JsonSchema::reference("Item")
///     }
///
///     fn definitions(definitions: &mut Definitions) {
///         definitions.define::<Self>("Item", |definitions| {
///             JsonSchema::Object(ObjectSchema::new()
///                 .required("name", definitions.schema_of::<String>())
///                 .required("price", definitions.schema_of::<f64>())
///                 .optional("tags", definitions.schema_of::<Vec<String>>()))
///         });
///     }
/// }
///
/// let mut definitions = Definitions::new();
/// let schema = definitions.schema_of::<Vec<Item>>();
///
/// assert_eq!(
///     schema.to_value().to_string(),
///     r##"{"type":"array","items":{"$ref":"#/components/schemas/Item"}}"##,
/// );
/// let names: Vec<String> = definitions.finish().unwrap().into_iter().map(|(name, _)| name).collect();
/// assert_eq!(names, ["Item"]);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Definitions {
    /// Every name claimed so far, sorted, with the type that claimed it.
    entries: BTreeMap<String, Entry>,
    /// Names that a second, different type tried to define, in the order
    /// found, each once.
    conflicts: Vec<String>,
    /// Names that a schema returned by `schema_of` refers to, so that a
    /// reference outside every definition is checked too.
    referred: BTreeSet<String>,
}

/// One claimed name.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    type_id: TypeId,
    /// `None` while the type's schema is being built.
    schema: Option<JsonSchema>,
}

/// Why a set of named schemas cannot be published.
///
/// It is reported by [`Definitions::finish`] and, for the schemas of a
/// route, as [`RouteError::InvalidSchema`](crate::RouteError::InvalidSchema).
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Definitions, JsonSchema, SchemaError};
///
/// let mut definitions = Definitions::new();
/// definitions.define::<u8>("Item", |_| JsonSchema::reference("Missing"));
///
/// assert_eq!(
///     definitions.finish(),
///     Err(vec![SchemaError::DanglingReference { name: "Missing".to_owned() }]),
/// );
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    /// Two different types define the same name.
    NameConflict {
        /// The name.
        name: String,
    },
    /// The name has a character outside ASCII letters, digits, `.`, `_` and
    /// `-`, or is empty: OpenAPI does not allow it as a component name.
    InvalidName {
        /// The name.
        name: String,
    },
    /// A schema refers to a name that no type defines.
    DanglingReference {
        /// The name referred to.
        name: String,
    },
    /// The named schema holds constraints that do not fit their value's
    /// type, or that no value satisfies
    /// ([`Constraints::apply`](crate::Constraints::apply)).
    InvalidConstraint {
        /// The name of the schema holding them.
        name: String,
        /// What is wrong with them.
        error: ConstraintError,
    },
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameConflict { name } => {
                write!(f, "two different types define the schema `{name}`")
            }
            Self::InvalidName { name } => write!(
                f,
                "the schema name `{name}` is not valid: use only ASCII letters, digits, `.`, `_` and `-`"
            ),
            Self::DanglingReference { name } => {
                write!(f, "a schema refers to `{name}`, which no type defines")
            }
            Self::InvalidConstraint { name, error } => {
                write!(f, "the schema `{name}` has invalid constraints: {error}")
            }
        }
    }
}

impl std::error::Error for SchemaError {}

impl Definitions {
    /// An empty collection.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Definitions;
    ///
    /// assert_eq!(Definitions::new().finish(), Ok(Vec::new()));
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Defines `name` as the schema of `T`, built by `build`.
    ///
    /// The name is claimed for `T` before `build` runs, so a type that refers
    /// to itself terminates. If `T` already claimed `name`, nothing happens
    /// and `build` does not run. If another type claimed it, the clash is
    /// recorded as [`SchemaError::NameConflict`] and `build` does not run
    /// either.
    ///
    /// `build` receives the collection, to ask for the schemas of the types
    /// the schema refers to with [`schema_of`](Definitions::schema_of).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Definitions, JsonSchema};
    ///
    /// struct Name;
    ///
    /// let mut definitions = Definitions::new();
    /// definitions.define::<Name>("Name", |_| JsonSchema::String);
    ///
    /// assert_eq!(definitions.finish(), Ok(vec![("Name".to_owned(), JsonSchema::String)]));
    /// ```
    pub fn define<T: 'static>(
        &mut self,
        name: &str,
        build: impl FnOnce(&mut Definitions) -> JsonSchema,
    ) {
        let type_id = TypeId::of::<T>();
        match self.entries.get(name) {
            // Already defined by `T`, or being defined: a cycle ends here.
            Some(entry) if entry.type_id == type_id => {}
            Some(_) => {
                if !self.conflicts.iter().any(|conflict| conflict == name) {
                    self.conflicts.push(name.to_owned());
                }
            }
            None => {
                self.entries.insert(
                    name.to_owned(),
                    Entry {
                        type_id,
                        schema: None,
                    },
                );
                let schema = build(self);
                if let Some(entry) = self.entries.get_mut(name) {
                    entry.schema = Some(schema);
                }
            }
        }
    }

    /// The schema of `T`, after registering the definitions `T` needs.
    ///
    /// The names the returned schema refers to are recorded, so that
    /// [`finish`](Self::finish) reports one that nothing defines, as when
    /// `schema()` refers to `Item` but `definitions` defines `Itme`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Definitions, Schema};
    ///
    /// let mut definitions = Definitions::new();
    ///
    /// assert_eq!(definitions.schema_of::<Option<u8>>(), <Option<u8>>::schema());
    /// ```
    pub fn schema_of<T: Schema>(&mut self) -> JsonSchema {
        T::definitions(self);
        let schema = T::schema();
        self.refer(&schema);
        schema
    }

    /// Records the names `schema` refers to.
    fn refer(&mut self, schema: &JsonSchema) {
        let mut names = Vec::new();
        references(schema, &mut names);
        self.referred.extend(names.into_iter().map(str::to_owned));
    }

    /// The checked result: the definitions sorted by name, or every problem
    /// found.
    ///
    /// # Errors
    ///
    /// Every problem, in this order: each [`SchemaError::NameConflict`] in
    /// the order found, then each [`SchemaError::InvalidName`] and each
    /// [`SchemaError::DanglingReference`], sorted by name, then each
    /// [`SchemaError::InvalidConstraint`], by name. A name is reported
    /// once per kind of problem. A reference is dangling when no finished
    /// definition has its name, whether a definition or a schema returned by
    /// [`schema_of`](Self::schema_of) holds it.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Definitions, JsonSchema, SchemaError};
    ///
    /// let mut definitions = Definitions::new();
    /// definitions.define::<u8>("Item", |_| JsonSchema::String);
    /// definitions.define::<u16>("Item", |_| JsonSchema::Boolean);
    ///
    /// assert_eq!(
    ///     definitions.finish(),
    ///     Err(vec![SchemaError::NameConflict { name: "Item".to_owned() }]),
    /// );
    /// ```
    pub fn finish(self) -> Result<Vec<(String, JsonSchema)>, Vec<SchemaError>> {
        let problems = self.problems();
        if problems.is_empty() {
            Ok(self.into_schemas())
        } else {
            Err(problems)
        }
    }

    /// Every problem `finish` reports; empty when there is none.
    pub(crate) fn problems(&self) -> Vec<SchemaError> {
        self.problems_with(Vec::new())
    }

    /// `problems`, also counting the names in `referred` (references found
    /// outside the definitions, as in an operation) as referred to.
    pub(crate) fn problems_with(&self, mut referred: Vec<String>) -> Vec<SchemaError> {
        referred.extend(self.referred.iter().cloned());
        let mut problems: Vec<SchemaError> = self
            .conflicts
            .iter()
            .map(|name| SchemaError::NameConflict { name: name.clone() })
            .collect();
        problems.extend(
            self.entries
                .keys()
                .filter(|name| !valid_name(name))
                .map(|name| SchemaError::InvalidName { name: name.clone() }),
        );
        let mut inner = Vec::new();
        for schema in self
            .entries
            .values()
            .filter_map(|entry| entry.schema.as_ref())
        {
            references(schema, &mut inner);
        }
        referred.extend(inner.into_iter().map(str::to_owned));
        referred.sort_unstable();
        referred.dedup();
        problems.extend(
            referred
                .into_iter()
                .filter(|name| !self.is_defined(name))
                .map(|name| SchemaError::DanglingReference { name }),
        );
        problems.extend(self.entries.iter().filter_map(|(name, entry)| {
            let error = constraints::schema_problem(entry.schema.as_ref()?)?;
            Some(SchemaError::InvalidConstraint {
                name: name.clone(),
                error,
            })
        }));
        problems
    }

    /// True when `name` has a finished schema.
    fn is_defined(&self, name: &str) -> bool {
        self.entries
            .get(name)
            .is_some_and(|entry| entry.schema.is_some())
    }

    /// The schema named `name`, once it is built.
    pub(crate) fn get(&self, name: &str) -> Option<&JsonSchema> {
        self.entries.get(name)?.schema.as_ref()
    }

    /// True when two types claimed one name, so that a reference to it may
    /// lead to the wrong one.
    pub(crate) fn has_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }

    /// The number of names defined.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The finished schemas, sorted by name.
    fn into_schemas(self) -> Vec<(String, JsonSchema)> {
        self.entries
            .into_iter()
            .filter_map(|(name, entry)| entry.schema.map(|schema| (name, schema)))
            .collect()
    }

    /// The finished schemas, sorted by name, without checking them.
    pub(crate) fn schemas(&self) -> Vec<(String, JsonSchema)> {
        self.clone().into_schemas()
    }

    /// The names that `other` gives to a type other than the one `self`
    /// gives them to, sorted, as [`SchemaError::NameConflict`]s.
    pub(crate) fn conflicts_with(&self, other: &Definitions) -> Vec<SchemaError> {
        other
            .entries
            .iter()
            .filter(|(name, theirs)| {
                self.entries
                    .get(name.as_str())
                    .is_some_and(|ours| ours.type_id != theirs.type_id)
            })
            .map(|(name, _)| SchemaError::NameConflict { name: name.clone() })
            .collect()
    }

    /// Adds the entries of `other` whose name `self` does not hold yet.
    /// Meant to be called when `conflicts_with` found nothing, so every name
    /// both hold belongs to the same type in both.
    pub(crate) fn absorb(&mut self, other: Definitions) {
        for (name, entry) in other.entries {
            self.entries.entry(name).or_insert(entry);
        }
        self.referred.extend(other.referred);
    }
}

/// Appends the name of every `{"$ref": "#/components/schemas/<name>"}` in a
/// rendered OpenAPI value, at any depth: how the app finds the references of
/// an operation, whatever part of it holds them. Inside a schema (the value
/// of a `schema` key), `default` is data, not a schema, so it is skipped,
/// and the values of `properties` are schemas whatever their names.
pub(crate) fn references_in(value: &Value, out: &mut Vec<String>) {
    walk(value, false, out);
}

/// `references_in`, knowing whether `value` is part of a schema.
fn walk(value: &Value, in_schema: bool, out: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, inner) in object {
                match (key.as_str(), inner) {
                    ("$ref", Value::String(target)) => {
                        if let Some(name) = target.strip_prefix(COMPONENTS_PREFIX) {
                            out.push(name.to_owned());
                        }
                    }
                    ("default", _) if in_schema => {}
                    ("properties", Value::Object(properties)) if in_schema => {
                        for schema in properties.values() {
                            walk(schema, true, out);
                        }
                    }
                    ("schema", _) => walk(inner, true, out),
                    _ => walk(inner, in_schema, out),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, in_schema, out);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// OpenAPI's rule for component names: `^[a-zA-Z0-9._-]+$`.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Appends every name `schema` refers to, at any depth.
fn references<'s>(schema: &'s JsonSchema, out: &mut Vec<&'s str>) {
    match schema {
        JsonSchema::Ref(name) => out.push(name),
        JsonSchema::Array { items } => references(items, out),
        JsonSchema::Nullable(inner) | JsonSchema::Constrained { schema: inner, .. } => {
            references(inner, out);
        }
        JsonSchema::Object(object) => {
            for property in object.schemas() {
                references(property, out);
            }
        }
        JsonSchema::Boolean
        | JsonSchema::Integer { .. }
        | JsonSchema::Number { .. }
        | JsonSchema::String
        | JsonSchema::StringEnum { .. }
        | JsonSchema::Any => {}
    }
}

/// The mirrored property tests of the theorems of
/// `proofs/FastapiRustProofs/SchemaComponents.lean` that speak about the
/// collection's private state (claimed names, their types, conflicts). Types
/// are generated as a random graph: node `i` is the marker type `N<i>`,
/// which defines a name drawn from a small pool (so that names clash) and
/// asks for other nodes (cycles included); an index past the last node is a
/// type that defines nothing.
#[cfg(test)]
mod tests {
    use std::any::TypeId;

    use proptest::prelude::*;

    use super::{Definitions, SchemaError};
    use crate::schema::{JsonSchema, ObjectSchema};

    struct N<const I: usize>;

    const NODES: usize = 6;

    #[derive(Debug, Clone)]
    struct GraphNode {
        /// The name `definitions` defines (Lean: `name`).
        name: &'static str,
        /// The name `schema()` refers to (Lean: `ref`); now and then not the
        /// one it defines, so that something can be dangling.
        reference: &'static str,
        children: Vec<usize>,
    }

    fn graph() -> impl Strategy<Value = Vec<GraphNode>> {
        prop::collection::vec(
            (
                prop::sample::select(vec!["A", "B", "C"]),
                prop::option::weighted(0.25, prop::sample::select(vec!["A", "B", "C", "Z"])),
                prop::collection::vec(0..NODES + 2, 0..4),
            )
                .prop_map(|(name, other, children)| GraphNode {
                    name,
                    reference: other.unwrap_or(name),
                    children,
                }),
            NODES,
        )
    }

    fn roots() -> impl Strategy<Value = Vec<usize>> {
        prop::collection::vec(0..NODES + 2, 0..4)
    }

    fn type_id(i: usize) -> Option<TypeId> {
        [
            TypeId::of::<N<0>>(),
            TypeId::of::<N<1>>(),
            TypeId::of::<N<2>>(),
            TypeId::of::<N<3>>(),
            TypeId::of::<N<4>>(),
            TypeId::of::<N<5>>(),
        ]
        .get(i)
        .copied()
    }

    /// `definitions.schema_of::<N<i>>()`, for a runtime `i`: Lean's `visit`
    /// on one node. Like `schema_of`, it defines, then records the names of
    /// the schema it returns.
    fn schema_of(definitions: &mut Definitions, graph: &[GraphNode], i: usize) -> JsonSchema {
        let Some(node) = graph.get(i) else {
            return JsonSchema::String;
        };
        let build = |definitions: &mut Definitions| {
            let mut object = ObjectSchema::new();
            for (position, &child) in node.children.iter().enumerate() {
                object = object.required(
                    &format!("c{position}"),
                    schema_of(definitions, graph, child),
                );
            }
            JsonSchema::Object(object)
        };
        match i {
            0 => definitions.define::<N<0>>(node.name, build),
            1 => definitions.define::<N<1>>(node.name, build),
            2 => definitions.define::<N<2>>(node.name, build),
            3 => definitions.define::<N<3>>(node.name, build),
            4 => definitions.define::<N<4>>(node.name, build),
            _ => definitions.define::<N<5>>(node.name, build),
        }
        let schema = JsonSchema::reference(node.reference);
        definitions.refer(&schema);
        schema
    }

    /// Lean's `collect`.
    fn collect(graph: &[GraphNode], roots: &[usize]) -> Definitions {
        let mut definitions = Definitions::new();
        for &root in roots {
            schema_of(&mut definitions, graph, root);
        }
        definitions
    }

    /// Lean's `merge`, as the app does it.
    fn merge(mut a: Definitions, b: Definitions) -> Result<Definitions, Vec<SchemaError>> {
        let conflicts = a.conflicts_with(&b);
        if conflicts.is_empty() {
            a.absorb(b);
            Ok(a)
        } else {
            Err(conflicts)
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        /// Lean: `collect_total`. The collection returns on any graph,
        /// cyclic ones included, and claims the name of every root type.
        #[test]
        fn collect_total(graph in graph(), roots in roots()) {
            let definitions = collect(&graph, &roots);
            for &root in &roots {
                if let Some(node) = graph.get(root) {
                    prop_assert!(definitions.entries.contains_key(node.name));
                }
            }
        }

        /// Lean: `collect_no_clash`. Every claimed name is held by a type of
        /// that name (names are map keys, so unique), and every root type is
        /// either the one held under its name or its name is a conflict.
        #[test]
        fn collect_no_clash(graph in graph(), roots in roots()) {
            let definitions = collect(&graph, &roots);
            for (name, entry) in &definitions.entries {
                let holder = (0..NODES).find(|&i| type_id(i) == Some(entry.type_id));
                prop_assert!(holder.is_some_and(|i| graph[i].name == name.as_str()));
            }
            for &root in &roots {
                if let Some(node) = graph.get(root) {
                    let held = definitions
                        .entries
                        .get(node.name)
                        .is_some_and(|entry| Some(entry.type_id) == type_id(root));
                    let conflict = definitions.conflicts.iter().any(|name| name == node.name);
                    prop_assert!(held || conflict, "{} is neither held nor a conflict", node.name);
                }
            }
        }

        /// Lean: `collect_roots_defined`. The name every root type refers
        /// to has a finished schema.
        #[test]
        fn collect_roots_defined(graph in graph(), roots in roots()) {
            let definitions = collect(&graph, &roots);
            for &root in &roots {
                if let Some(node) = graph.get(root) {
                    prop_assert!(definitions.is_defined(node.name), "{} is not defined", node.name);
                }
            }
        }

        /// Lean: `merge_no_clash`. A merge that succeeds keeps every entry
        /// of both sides under its name with its type.
        #[test]
        fn merge_no_clash(graph in graph(), first in roots(), second in roots()) {
            let a = collect(&graph, &first);
            let b = collect(&graph, &second);
            let expected: Vec<(String, TypeId)> = a
                .entries
                .iter()
                .chain(&b.entries)
                .map(|(name, entry)| (name.clone(), entry.type_id))
                .collect();
            if let Ok(merged) = merge(a, b) {
                for (name, type_id) in expected {
                    prop_assert_eq!(merged.entries.get(&name).map(|entry| entry.type_id), Some(type_id));
                }
            }
        }

        /// Lean: `merge_closed`. Merging two collections that leave nothing
        /// dangling leaves nothing dangling.
        #[test]
        fn merge_closed(graph in graph(), first in roots(), second in roots()) {
            let a = collect(&graph, &first);
            let b = collect(&graph, &second);
            let dangling = |definitions: &Definitions| {
                definitions
                    .problems()
                    .into_iter()
                    .any(|problem| matches!(problem, SchemaError::DanglingReference { .. }))
            };
            if !dangling(&a) && !dangling(&b) {
                if let Ok(merged) = merge(a, b) {
                    prop_assert!(!dangling(&merged));
                }
            }
        }
    }
}
