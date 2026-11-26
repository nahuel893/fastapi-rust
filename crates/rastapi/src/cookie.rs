//! The `Cookie` request header: its name/value pairs.
//!
//! This is critical algorithm C7 of the design. Its Lean model is
//! `proofs/RastapiProofs/Cookie.lean`, which follows the functions of this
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
//! `crates/rastapi/tests/cookie.rs`:
//!
//! - `parse_valid`: no parsed name is empty or holds `=` or `;`, and no
//!   parsed value holds `;`.
//! - `parse_append`: parsing `a`, `;`, `b` gives the pairs of `a` then those
//!   of `b`, so several `Cookie` lines read as one line joined with `;`.
//! - `parse_serialize` and `parse_serialize_iff`: [`parse`] gives back the
//!   pairs [`serialize`] wrote exactly when every pair is well formed (see
//!   [`serialize`]).

/// The pairs of one `Cookie` header, in order: the iterator [`parse`]
/// returns.
///
/// Each item is a `(name, value)` pair of byte slices borrowed from the
/// header.
///
/// # Examples
///
/// ```
/// use rastapi::cookie;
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
/// use rastapi::cookie;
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
/// use rastapi::cookie;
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
