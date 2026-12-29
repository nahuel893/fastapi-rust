//! Path templates: the `/items/{id}` text of a route, parsed into segments.
//!
//! This is critical algorithm C1 of the design. Its Lean model is
//! `proofs/FastapiRustProofs/PathTemplate.lean`, which follows the functions of
//! this file one by one; keep both in step when changing either.
//!
//! `fastapi-rust-macros` has an identical copy of this file, so that
//! `#[get("/...")]` rejects at compile time exactly the paths the app rejects
//! at build time. After changing either, copy it over the other: a test of the
//! macro crate fails while they differ. Keep it free of other `crate::` items:
//! there is no `fastapi-rust` around it in the macro crate.
//!
//! The grammar:
//!
//! - A template starts with `/` and is split on `/` into segments.
//! - A segment is either a parameter, `{name}`, filling the whole segment, or a
//!   literal.
//! - A name is an ASCII letter or `_`, followed by ASCII letters, digits or `_`.
//! - A literal holds only ASCII letters, digits and `-._~!$&'()*+,;=:@`, and
//!   does not start with `:` or `*`. It may be empty, so `/`, `/items/` and
//!   `/a//b` are valid.
//! - Parameter names are unique within a template.
//! - A template has at most [`PathTemplate::MAX_PARAMS`] parameters.
//!
//! When a template breaks several rules, the error reported is the first one
//! found in this order: the leading `/`; then each segment from left to right,
//! checked completely before the next one (braces first, then the parameter
//! name or the literal's prefix and characters), followed by the check of its
//! name against the names before it; finally the number of parameters. So
//! `/:{a}` is a [`MixedSegment`](PathTemplateError::MixedSegment), not a
//! [`ReservedPrefix`](PathTemplateError::ReservedPrefix).

use std::fmt;

/// One `/`-separated piece of a [`PathTemplate`].
///
/// # Examples
///
/// ```
/// use fastapi_rust::{PathTemplate, Segment};
///
/// let template = PathTemplate::parse("/items/{id}")?;
///
/// assert_eq!(
///     template.segments(),
///     [
///         Segment::Literal("items".to_owned()),
///         Segment::Param("id".to_owned()),
///     ]
/// );
/// # Ok::<(), fastapi_rust::PathTemplateError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Text that the request path must contain exactly, such as `items`.
    Literal(String),
    /// A parameter, written `{name}`; holds the name without the braces.
    Param(String),
}

/// A route path, checked and split into [`Segment`]s.
///
/// The only way to get one is [`PathTemplate::parse`], so every value is
/// valid. Printing it with [`Display`](std::fmt::Display) gives back the
/// exact text it was parsed from.
///
/// # Examples
///
/// ```
/// use fastapi_rust::PathTemplate;
///
/// let template = PathTemplate::parse("/users/{user_id}/items/{item_id}")?;
///
/// assert_eq!(template.to_string(), "/users/{user_id}/items/{item_id}");
/// # Ok::<(), fastapi_rust::PathTemplateError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathTemplate {
    segments: Vec<Segment>,
}

/// Why a path template was rejected.
///
/// When a template breaks several rules, the error is the first one found in
/// this order:
///
/// 1. the leading `/` ([`MissingLeadingSlash`](Self::MissingLeadingSlash));
/// 2. each segment from left to right, checked completely before the next
///    one: braces first ([`UnbalancedBrace`](Self::UnbalancedBrace),
///    [`MixedSegment`](Self::MixedSegment)), then the parameter name
///    ([`EmptyParamName`](Self::EmptyParamName),
///    [`InvalidParamName`](Self::InvalidParamName)) or the literal's prefix
///    and characters ([`ReservedPrefix`](Self::ReservedPrefix),
///    [`ForbiddenChar`](Self::ForbiddenChar)), then the name against the
///    names before it ([`DuplicateParamName`](Self::DuplicateParamName));
/// 3. the number of parameters ([`TooManyParams`](Self::TooManyParams)).
///
/// So `/:{a}` is a `MixedSegment`, not a `ReservedPrefix`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{PathTemplate, PathTemplateError};
///
/// let error = PathTemplate::parse("/items/{a}-{b}").unwrap_err();
///
/// assert_eq!(
///     error,
///     PathTemplateError::MixedSegment {
///         segment: "{a}-{b}".to_owned()
///     }
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathTemplateError {
    /// The template does not start with `/`.
    MissingLeadingSlash,
    /// A segment has a `{` without its `}`, a `}` without its `{`, or nested
    /// braces.
    UnbalancedBrace {
        /// The segment, without the slashes around it.
        segment: String,
    },
    /// A segment is `{}`.
    EmptyParamName,
    /// A parameter name breaks the naming rule. FastAPI converters such as
    /// `{file_path:path}` land here.
    InvalidParamName {
        /// The text between the braces.
        name: String,
    },
    /// A parameter shares its segment with other text or with another
    /// parameter, as in `{a}-{b}` or `item-{id}`.
    MixedSegment {
        /// The segment, without the slashes around it.
        segment: String,
    },
    /// The same parameter name appears twice in the template.
    DuplicateParamName {
        /// The repeated name.
        name: String,
    },
    /// A literal holds a character outside the allowed set, such as `?`, `#`,
    /// `%`, a space or a non-ASCII character.
    ForbiddenChar {
        /// The first such character.
        character: char,
    },
    /// A literal segment starts with `:` or `*`, which `axum` reserves.
    ReservedPrefix {
        /// The segment, without the slashes around it.
        segment: String,
    },
    /// The template has more parameters than the router supports
    /// ([`PathTemplate::MAX_PARAMS`]).
    TooManyParams {
        /// How many parameters the template has.
        count: usize,
        /// The maximum, [`PathTemplate::MAX_PARAMS`].
        max: usize,
    },
}

impl PathTemplate {
    /// The most parameters a template may have.
    ///
    /// The limit comes from the router underneath `axum` (`matchit` 0.8),
    /// which renames the parameters of each route to the letters `a` to `z`
    /// and panics when it would need a 26th letter. It applies to each route
    /// on its own, whatever other routes are registered.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{PathTemplate, PathTemplateError};
    ///
    /// let too_many: String = (0..=PathTemplate::MAX_PARAMS)
    ///     .map(|index| format!("/{{p{index}}}"))
    ///     .collect();
    ///
    /// assert_eq!(
    ///     PathTemplate::parse(&too_many),
    ///     Err(PathTemplateError::TooManyParams { count: 26, max: 25 })
    /// );
    /// ```
    pub const MAX_PARAMS: usize = 25;

    /// Parses a route path such as `/items/{id}`.
    ///
    /// The first problem found is returned, in the order described on
    /// [`PathTemplateError`].
    ///
    /// # Errors
    ///
    /// Returns the [`PathTemplateError`] variant that names the problem.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{PathTemplate, PathTemplateError};
    ///
    /// assert!(PathTemplate::parse("/items/{id}").is_ok());
    /// assert_eq!(
    ///     PathTemplate::parse("items"),
    ///     Err(PathTemplateError::MissingLeadingSlash)
    /// );
    /// ```
    pub fn parse(template: &str) -> Result<Self, PathTemplateError> {
        let Some(rest) = template.strip_prefix('/') else {
            return Err(PathTemplateError::MissingLeadingSlash);
        };

        let mut segments = Vec::new();
        // Names of the parameters met so far, to reject a repeated one.
        let mut seen: Vec<String> = Vec::new();
        for raw in rest.split('/') {
            let segment = parse_segment(raw)?;
            if let Segment::Param(name) = &segment {
                if seen.contains(name) {
                    return Err(PathTemplateError::DuplicateParamName { name: name.clone() });
                }
                seen.push(name.clone());
            }
            segments.push(segment);
        }
        if seen.len() > Self::MAX_PARAMS {
            return Err(PathTemplateError::TooManyParams {
                count: seen.len(),
                max: Self::MAX_PARAMS,
            });
        }
        Ok(Self { segments })
    }

    /// The segments, in order. There is always at least one.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{PathTemplate, Segment};
    ///
    /// let template = PathTemplate::parse("/")?;
    ///
    /// assert_eq!(template.segments(), [Segment::Literal(String::new())]);
    /// # Ok::<(), fastapi_rust::PathTemplateError>(())
    /// ```
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The parameter names, in the order they appear.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::PathTemplate;
    ///
    /// let template = PathTemplate::parse("/users/{user_id}/items/{item_id}")?;
    /// let names: Vec<&str> = template.param_names().collect();
    ///
    /// assert_eq!(names, ["user_id", "item_id"]);
    /// # Ok::<(), fastapi_rust::PathTemplateError>(())
    /// ```
    pub fn param_names(&self) -> impl Iterator<Item = &str> {
        self.segments.iter().filter_map(|segment| match segment {
            Segment::Param(name) => Some(name.as_str()),
            Segment::Literal(_) => None,
        })
    }
}

impl fmt::Display for PathTemplate {
    /// Prints the template back: `/` followed by the segments joined by `/`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("/")?;
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 {
                f.write_str("/")?;
            }
            match segment {
                Segment::Literal(text) => f.write_str(text)?,
                Segment::Param(name) => write!(f, "{{{name}}}")?,
            }
        }
        Ok(())
    }
}

impl fmt::Display for PathTemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingLeadingSlash => f.write_str("a path must start with `/`"),
            Self::UnbalancedBrace { segment } => {
                write!(f, "unbalanced or misplaced brace in segment `{segment}`")
            }
            Self::EmptyParamName => f.write_str("a parameter needs a name between its braces"),
            Self::InvalidParamName { name } => write!(
                f,
                "invalid parameter name `{name}`: a name starts with an ASCII letter \
                 or `_` and continues with ASCII letters, digits or `_`"
            ),
            Self::MixedSegment { segment } => write!(
                f,
                "segment `{segment}` mixes a parameter with other text; a parameter \
                 must fill its whole segment"
            ),
            Self::DuplicateParamName { name } => {
                write!(f, "parameter `{name}` appears more than once")
            }
            Self::ForbiddenChar { character } => write!(
                f,
                "character {character:?} is not allowed in a path; use ASCII letters, \
                 digits or {LITERAL_PUNCTUATION}"
            ),
            Self::TooManyParams { count, max } => write!(
                f,
                "the path has {count} parameters; the router supports at most {max}"
            ),
            Self::ReservedPrefix { segment } => write!(
                f,
                "segment `{segment}` starts with `:` or `*`; write a parameter as `{{name}}`"
            ),
        }
    }
}

impl std::error::Error for PathTemplateError {}

/// Punctuation allowed in a literal: the characters RFC 3986 lets a path
/// segment hold without percent-encoding, minus `%` itself.
const LITERAL_PUNCTUATION: &str = "-._~!$&'()*+,;=:@";

/// Parses one segment (the text between two slashes).
fn parse_segment(raw: &str) -> Result<Segment, PathTemplateError> {
    if !has_brace(raw) {
        return parse_literal(raw);
    }
    if !braces_balanced(raw) {
        return Err(PathTemplateError::UnbalancedBrace {
            segment: raw.to_owned(),
        });
    }
    // A parameter is `{`, a name with no braces, and `}`, and nothing else.
    match raw
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    {
        Some(name) if !has_brace(name) => parse_param_name(name),
        _ => Err(PathTemplateError::MixedSegment {
            segment: raw.to_owned(),
        }),
    }
}

/// Checks a segment that holds no brace.
fn parse_literal(raw: &str) -> Result<Segment, PathTemplateError> {
    if raw.starts_with(':') || raw.starts_with('*') {
        return Err(PathTemplateError::ReservedPrefix {
            segment: raw.to_owned(),
        });
    }
    for character in raw.chars() {
        if !is_literal_char(character) {
            return Err(PathTemplateError::ForbiddenChar { character });
        }
    }
    Ok(Segment::Literal(raw.to_owned()))
}

/// Checks the text found between a pair of braces.
fn parse_param_name(name: &str) -> Result<Segment, PathTemplateError> {
    if name.is_empty() {
        return Err(PathTemplateError::EmptyParamName);
    }
    if !is_valid_name(name) {
        return Err(PathTemplateError::InvalidParamName {
            name: name.to_owned(),
        });
    }
    Ok(Segment::Param(name.to_owned()))
}

fn has_brace(text: &str) -> bool {
    text.contains(['{', '}'])
}

/// True when braces alternate `{`, `}`, `{`, `}`, ... and the last one closes.
fn braces_balanced(text: &str) -> bool {
    let mut open = false;
    for character in text.chars() {
        if character == '{' {
            if open {
                return false;
            }
            open = true;
        } else if character == '}' {
            if !open {
                return false;
            }
            open = false;
        }
    }
    !open
}

fn is_valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    for character in characters {
        if !(character.is_ascii_alphanumeric() || character == '_') {
            return false;
        }
    }
    true
}

fn is_literal_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || LITERAL_PUNCTUATION.contains(character)
}
