//! The `Cookie` request header: its name/value pairs, and [`Cookie<T>`],
//! the extractor of typed cookies built on them.
//!
//! This is critical algorithm C7 of the design. Its Lean model is
//! `proofs/FastapiRustProofs/Cookie.lean`, which follows the functions of this
//! file one by one; keep both in step when changing either.
//!
//! The grammar, over bytes:
//!
//! 1. The header is split on `;`.
//! 2. Spaces and horizontal tabs are trimmed from both ends of each piece.
//!    Other bytes, CR and LF included, are kept.
//! 3. A piece without `=` is skipped. Otherwise the name is the text before
//!    the first `=` and the value the text after it, each trimmed again.
//! 4. A piece with an empty name is skipped.
//! 5. A value of at least two bytes that starts and ends with `"` loses that
//!    one pair of quotes. Nothing else is decoded: no percent-decoding and no
//!    octal escapes, unlike Starlette, which FastAPI uses.
//! 6. Duplicates are kept, in order; the reader decides which one wins.
//!
//! Quotes are removed after splitting, so a quoted value cannot hold `;`.
//! Parsing never fails and never allocates: every name and value borrows
//! from the header. Bytes that are not UTF-8 are kept as they are.
//!
//! Proven in Lean, and checked by property tests of the same names in
//! `crates/fastapi-rust/tests/cookie.rs`:
//!
//! - `parse_valid`: no parsed name is empty or holds `=` or `;`, and no
//!   parsed value holds `;`.
//! - `parse_append`: parsing `a`, `;`, `b` gives the pairs of `a` then those
//!   of `b`, so several `Cookie` lines read as one line joined with `;`.
//! - `parse_serialize` and `parse_serialize_iff`: [`parse`] gives back the
//!   pairs [`serialize`] wrote exactly when every pair is well formed (see
//!   [`serialize`]).

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

use crate::operation::{Operation, OperationError, OperationInput, ParameterLocation, RouteInfo};
use crate::params::{self, ParamSource, Params, RawParam};
use crate::validation::ValidationError;

/// The pairs of one `Cookie` header, in order: the iterator [`parse`]
/// returns.
///
/// Each item is a `(name, value)` pair of byte slices borrowed from the
/// header.
///
/// # Examples
///
/// ```
/// use fastapi_rust::cookie;
///
/// let mut pairs = cookie::parse(b"session=abc123; theme=dark");
///
/// assert_eq!(pairs.next(), Some((&b"session"[..], &b"abc123"[..])));
/// assert_eq!(pairs.next(), Some((&b"theme"[..], &b"dark"[..])));
/// assert_eq!(pairs.next(), None);
/// ```
#[derive(Debug, Clone)]
pub struct Parse<'a> {
    pieces: std::slice::Split<'a, u8, IsSemicolon>,
}

type IsSemicolon = fn(&u8) -> bool;

/// Rule 1: the separator of pieces.
const IS_SEMICOLON: IsSemicolon = |byte| *byte == b';';

impl<'a> Iterator for Parse<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        self.pieces.by_ref().find_map(parse_piece)
    }
}

impl std::iter::FusedIterator for Parse<'_> {}

/// The name/value pairs of one `Cookie` header value, in order. Never fails.
///
/// See the [module documentation](self) for the grammar. Pieces that hold no
/// pair (no `=`, or an empty name) are skipped; duplicates are kept.
///
/// # Examples
///
/// ```
/// use fastapi_rust::cookie;
///
/// let pairs: Vec<(&[u8], &[u8])> = cookie::parse(b" a = 1 ;; junk; =x; b=\"two words\"; a=3").collect();
///
/// assert_eq!(
///     pairs,
///     [
///         (&b"a"[..], &b"1"[..]),
///         (&b"b"[..], &b"two words"[..]),
///         (&b"a"[..], &b"3"[..]),
///     ]
/// );
/// ```
#[must_use]
pub fn parse(header: &[u8]) -> Parse<'_> {
    Parse {
        pieces: header.split(IS_SEMICOLON),
    }
}

/// Rules 2 to 5 for one `;`-separated piece: its pair, if it holds one.
fn parse_piece(piece: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut halves = trim(piece).splitn(2, |byte| *byte == b'=');
    let name = trim(halves.next()?);
    let value = trim(halves.next()?);
    if name.is_empty() {
        return None;
    }
    Some((name, unquote(value)))
}

/// Rule 2: the bytes trimmed of spaces and horizontal tabs at both ends.
fn trim(bytes: &[u8]) -> &[u8] {
    trim_end(trim_start(bytes))
}

fn trim_start(mut bytes: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = bytes {
        if !is_space(*first) {
            break;
        }
        bytes = rest;
    }
    bytes
}

fn trim_end(mut bytes: &[u8]) -> &[u8] {
    while let [rest @ .., last] = bytes {
        if !is_space(*last) {
            break;
        }
        bytes = rest;
    }
    bytes
}

fn is_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// Rule 5: a value of at least two bytes that starts and ends with `"`,
/// without those two quotes.
fn unquote(value: &[u8]) -> &[u8] {
    match value {
        [b'"', inner @ .., b'"'] => inner,
        _ => value,
    }
}

/// The header value for `pairs`, the inverse of [`parse`] on well-formed
/// pairs.
///
/// Writes `name=value` for each pair, joined with `"; "`, with no encoding.
/// A pair is well formed when its name is not empty, holds no `=` and no
/// `;`, and does not start or end with a space or a tab, and its value holds
/// no `;`, does not start or end with a space or a tab, and is not quoted (at
/// least two bytes starting and ending with `"`). [`parse`] gives back
/// exactly the pairs written if and only if every pair is well formed (Lean:
/// `parse_serialize_iff`).
///
/// # Examples
///
/// ```
/// use fastapi_rust::cookie;
///
/// let pairs = [(&b"session"[..], &b"abc123"[..]), (&b"theme"[..], &b"dark"[..])];
/// let header = cookie::serialize(pairs);
///
/// assert_eq!(header, b"session=abc123; theme=dark");
/// assert!(cookie::parse(&header).eq(pairs));
///
/// // A quoted value is not well formed: it reads back without its quotes.
/// let header = cookie::serialize([(&b"a"[..], &b"\"x\""[..])]);
/// assert!(cookie::parse(&header).eq([(&b"a"[..], &b"x"[..])]));
/// ```
pub fn serialize<'a>(pairs: impl IntoIterator<Item = (&'a [u8], &'a [u8])>) -> Vec<u8> {
    let mut header = Vec::new();
    for (index, (name, value)) in pairs.into_iter().enumerate() {
        if index > 0 {
            header.extend_from_slice(b"; ");
        }
        header.extend_from_slice(name);
        header.push(b'=');
        header.extend_from_slice(value);
    }
    header
}

/// True when `name` is a name [`parse`] can produce: not empty, no `=` and
/// no `;`, and no space or tab at either end.
///
/// These are exactly the name conditions of a well-formed pair (see
/// [`serialize`]); [`Cookie`] accepts no other field name. Nothing else is
/// required: `a b`, `"q"` or `é` are names, since a client may send them
/// and [`parse`] reads them back. The check is about the parser, which
/// works on any bytes: a name holding a control character such as a line
/// feed passes it, although HTTP lets no request carry such a header value.
///
/// # Examples
///
/// ```
/// use fastapi_rust::cookie;
///
/// assert!(cookie::is_name(b"session"));
/// assert!(cookie::is_name(b"a b"));
/// assert!(!cookie::is_name(b""));
/// assert!(!cookie::is_name(b"a=b"));
/// assert!(!cookie::is_name(b" session"));
/// ```
#[must_use]
pub fn is_name(name: &[u8]) -> bool {
    !name.is_empty() && !name.contains(&b'=') && !name.contains(&b';') && trim(name) == name
}

/// Typed cookies: the extractor for `Cookie: session=abc123; theme=dark`.
///
/// `T` is a named group of parameters, a type that implements [`Params`];
/// each field name is the cookie name, matched exactly (case included). A
/// field name that is not [`is_name`] is rejected when the route is
/// registered ([`OperationError::InvalidCookieName`]). Then:
///
/// - every `Cookie` header line is read, with [`parse`], in request order;
/// - a required cookie that is absent is a `missing` error, located at
///   `["cookie", name]`; a cookie with a default that is absent takes it;
/// - a cookie sent several times, in one line or across lines, takes the
///   last pair, unless it is a `Vec`, which takes every pair, in order (the
///   last one wins as in Starlette);
/// - a value is what [`parse`] gives: trimmed, one pair of quotes removed,
///   nothing decoded;
/// - a value that is not valid UTF-8 is a `string_unicode` error, its
///   `input` written with `\xNN` for each invalid byte;
/// - cookies `T` does not declare are ignored.
///
/// Every problem is reported in one `422` answer ([`ValidationError`]), in
/// declaration order.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Cookie, FastApi, Field, Json, ParamValues, Params};
/// use serde_json::{Value, json};
///
/// struct Prefs {
///     session: String,
///     theme: String,
/// }
///
/// impl Params for Prefs {
///     type Values = (String, String);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("session"), Field::new("theme").default("light".to_owned()))
///     }
///
///     fn from_values((session, theme): Self::Values) -> Self {
///         Self { session, theme }
///     }
/// }
///
/// async fn me(Cookie(prefs): Cookie<Prefs>) -> Json<Value> {
///     Json(json!({"session": prefs.session, "theme": prefs.theme}))
/// }
///
/// let app = FastApi::new().get("/me", me);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Cookie<T>(pub T);

/// The cookies of a request, as a [`ParamSource`].
///
/// The values of a name are the values of the pairs with that name, over
/// every `Cookie` line in request order, each one
/// [`RawParam::from_bytes`].
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
///
/// use axum::http::{HeaderMap, HeaderValue, header};
/// use fastapi_rust::{CookieSource, ParamSource, RawParam};
///
/// let mut headers = HeaderMap::new();
/// headers.append(header::COOKIE, HeaderValue::from_static("id=1; theme=dark"));
/// headers.append(header::COOKIE, HeaderValue::from_static("id=\"2\""));
///
/// let source = CookieSource::new(&headers);
/// let ids: Vec<RawParam<'_>> = source.values("id").collect();
///
/// assert_eq!(ids, [RawParam::Text(Cow::Borrowed("1")), RawParam::Text(Cow::Borrowed("2"))]);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CookieSource<'h> {
    headers: &'h HeaderMap,
}

impl<'h> CookieSource<'h> {
    /// The source over `headers`.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::HeaderMap;
    /// use fastapi_rust::{CookieSource, ParamSource, ParameterLocation};
    ///
    /// let headers = HeaderMap::new();
    ///
    /// assert_eq!(CookieSource::new(&headers).location(), ParameterLocation::Cookie);
    /// ```
    #[must_use]
    pub fn new(headers: &'h HeaderMap) -> Self {
        Self { headers }
    }
}

impl ParamSource for CookieSource<'_> {
    fn location(&self) -> ParameterLocation {
        ParameterLocation::Cookie
    }

    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
        // Every line is read, one after the other. By the Lean theorem
        // `parse_append`, that gives the same pairs as one line joined with
        // `;`, which is what several `Cookie` lines mean (HTTP/2 may split
        // one cookie header into several, RFC 9113, section 8.2.3).
        self.headers
            .get_all(axum::http::header::COOKIE)
            .iter()
            .flat_map(|line| parse(line.as_bytes()))
            .filter(move |(key, _)| *key == name.as_bytes())
            .map(|(_, value)| RawParam::from_bytes(value))
    }
}

impl<T: Params> OperationInput for Cookie<T> {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        params::describe::<T>(ParameterLocation::Cookie, operation)
    }
}

// `T: Send` because the future holds the result; `axum` requires every
// extractor of a handler to be `Send` anyway.
impl<S: Send + Sync, T: Params + Send> FromRequestParts<S> for Cookie<T> {
    type Rejection = ValidationError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let source = CookieSource::new(&parts.headers);
        std::future::ready(params::extract(&source).map(Cookie))
    }
}
