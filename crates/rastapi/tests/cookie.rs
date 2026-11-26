//! Behavior of the `Cookie` header parser (critical algorithm C7), through the
//! public API.
//!
//! The vectors marked "shared" are also checked in Lean, in
//! `proofs/RastapiProofs/Cookie.lean`.

use rastapi::cookie::{parse, serialize};

type Pair = (Vec<u8>, Vec<u8>);

fn parsed(header: &[u8]) -> Vec<Pair> {
    parse(header)
        .map(|(name, value)| (name.to_vec(), value.to_vec()))
        .collect()
}

fn pairs(expected: &[(&[u8], &[u8])]) -> Vec<Pair> {
    expected
        .iter()
        .map(|(name, value)| (name.to_vec(), value.to_vec()))
        .collect()
}

fn assert_parses(header: &[u8], expected: &[(&[u8], &[u8])]) {
    assert_eq!(
        parsed(header),
        pairs(expected),
        "{:?}",
        String::from_utf8_lossy(header)
    );
}

/// The well-formedness predicate of the round trip, as the Lean
/// `WellFormed`: the pairs `serialize` writes and `parse` reads back
/// unchanged.
fn well_formed(name: &[u8], value: &[u8]) -> bool {
    !name.is_empty()
        && !name.contains(&b'=')
        && !name.contains(&b';')
        && trimmed(name)
        && !value.contains(&b';')
        && trimmed(value)
        && !quoted(value)
}

fn is_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn trimmed(bytes: &[u8]) -> bool {
    !bytes.first().is_some_and(|byte| is_space(*byte))
        && !bytes.last().is_some_and(|byte| is_space(*byte))
}

fn quoted(value: &[u8]) -> bool {
    value.len() >= 2 && value.starts_with(b"\"") && value.ends_with(b"\"")
}

fn round_trips(pairs: &[(&[u8], &[u8])]) -> bool {
    let header = serialize(pairs.iter().copied());
    parsed(&header) == self::pairs(pairs)
}

// Grammar rule 1: the header is split on `;`.

#[test]
fn pairs_are_read_in_order() {
    // shared vector
    assert_parses(b"a=1; b=2", &[(b"a", b"1"), (b"b", b"2")]);
}

#[test]
fn an_empty_header_has_no_cookies() {
    // shared vector
    assert_parses(b"", &[]);
}

#[test]
fn stray_semicolons_are_ignored() {
    // shared vector
    assert_parses(b";;a=1;;b=2;", &[(b"a", b"1"), (b"b", b"2")]);
    assert_parses(b";", &[]);
}

#[test]
fn the_space_after_a_semicolon_is_optional() {
    assert_parses(b"a=1;b=2", &[(b"a", b"1"), (b"b", b"2")]);
}

// Rule 2 and 3: trimming and the first `=`.

#[test]
fn spaces_and_tabs_around_names_and_values_are_trimmed() {
    // shared vector
    assert_parses(b" \ta \t= \t1\t ", &[(b"a", b"1")]);
}

#[test]
fn only_spaces_and_tabs_are_trimmed() {
    // shared vector: CR, LF and other bytes are kept.
    assert_parses(b"\na=1\r", &[(b"\na", b"1\r")]);
}

#[test]
fn spaces_inside_a_name_or_a_value_are_kept() {
    assert_parses(b"a b=1 2", &[(b"a b", b"1 2")]);
}

#[test]
fn a_piece_without_equals_is_skipped() {
    // shared vector
    assert_parses(b"a; b=2; c", &[(b"b", b"2")]);
}

#[test]
fn the_name_ends_at_the_first_equals() {
    // shared vector
    assert_parses(b"a=b=c", &[(b"a", b"b=c")]);
}

#[test]
fn a_value_may_be_empty() {
    // shared vector
    assert_parses(b"a=; b= ", &[(b"a", b""), (b"b", b"")]);
}

// Rule 4: empty names.

#[test]
fn a_piece_with_an_empty_name_is_skipped() {
    // shared vector
    assert_parses(b"=1; \t=2; b=3", &[(b"b", b"3")]);
}

#[test]
fn a_lone_equals_is_skipped() {
    assert_parses(b"=", &[]);
}

// Rule 5: one pair of quotes.

#[test]
fn one_pair_of_surrounding_quotes_is_removed() {
    // shared vector
    assert_parses(b"a=\"x y\"", &[(b"a", b"x y")]);
}

#[test]
fn quotes_are_removed_after_trimming_and_protect_inner_spaces() {
    // shared vector
    assert_parses(b"a= \" x \" ", &[(b"a", b" x ")]);
}

#[test]
fn an_empty_quoted_value_is_empty() {
    // shared vector
    assert_parses(b"a=\"\"", &[(b"a", b"")]);
}

#[test]
fn only_one_pair_of_quotes_is_removed() {
    // shared vector
    assert_parses(b"a=\"\"x\"\"", &[(b"a", b"\"x\"")]);
}

#[test]
fn unbalanced_quotes_are_kept() {
    // shared vector
    assert_parses(
        b"a=\"; b=\"x; c=x\"",
        &[(b"a", b"\""), (b"b", b"\"x"), (b"c", b"x\"")],
    );
}

#[test]
fn a_quote_does_not_protect_a_semicolon() {
    // shared vector: quotes are removed after splitting, so `;` still splits.
    assert_parses(b"a=\"x;y\"", &[(b"a", b"\"x")]);
    assert_parses(b"a=\"x;y=\"", &[(b"a", b"\"x"), (b"y", b"\"")]);
}

#[test]
fn nothing_else_is_decoded() {
    // shared vector: no percent-decoding and no octal escapes, unlike
    // Starlette.
    assert_parses(b"a=%20; b=\"\\073\"", &[(b"a", b"%20"), (b"b", b"\\073")]);
}

// Rule 6: duplicates.

#[test]
fn duplicates_are_kept_in_order() {
    // shared vector
    assert_parses(b"a=1; a=2", &[(b"a", b"1"), (b"a", b"2")]);
}

// Bytes that are not UTF-8.

#[test]
fn bytes_that_are_not_utf8_are_kept() {
    // shared vector
    assert_parses(
        b"\xff=\xfe\x80; b=\xc3",
        &[(b"\xff", b"\xfe\x80"), (b"b", b"\xc3")],
    );
}

// Several `Cookie` lines.

#[test]
fn two_lines_joined_with_a_semicolon_read_as_both_lines() {
    let first = parsed(b"a=1; b");
    let second = parsed(b"=2; c=3");
    let mut both = first.clone();
    both.extend(second);

    assert_eq!(parsed(b"a=1; b;=2; c=3"), both);
    assert_eq!(both, pairs(&[(b"a", b"1"), (b"c", b"3")]));
}

// `serialize`.

#[test]
fn serialize_joins_pairs_with_a_semicolon_and_a_space() {
    // shared vector
    assert_eq!(serialize([]), b"");
    assert_eq!(serialize([(&b"a"[..], &b"1"[..])]), b"a=1");
    assert_eq!(
        serialize([(&b"a"[..], &b"1"[..]), (&b"b"[..], &b""[..])]),
        b"a=1; b="
    );
}

#[test]
fn serialize_writes_bytes_unchanged() {
    assert_eq!(serialize([(&b"a b"[..], &b"\xff\"x"[..])]), b"a b=\xff\"x");
}

#[test]
fn well_formed_pairs_round_trip() {
    // shared vector
    assert!(round_trips(&[]));
    assert!(round_trips(&[
        (b"a", b"1"),
        (b"a b", b"x=y \" z"),
        (b"\xff", b""),
        (b"a", b"\""),
        (b"a", b"\"x"),
    ]));
}

// Each condition of the well-formedness predicate is necessary: breaking it
// alone breaks the round trip. Shared vectors.

#[test]
fn a_name_must_not_be_empty() {
    assert!(!well_formed(b"", b"1"));
    assert!(!round_trips(&[(b"", b"1")]));
}

#[test]
fn a_name_must_not_hold_an_equals() {
    assert!(!well_formed(b"a=b", b"1"));
    assert!(!round_trips(&[(b"a=b", b"1")]));
}

#[test]
fn a_name_must_not_hold_a_semicolon() {
    assert!(!well_formed(b"a;b", b"1"));
    assert!(!round_trips(&[(b"a;b", b"1")]));
}

#[test]
fn a_name_must_not_start_or_end_with_a_space_or_tab() {
    for name in [&b" a"[..], b"a ", b"\ta", b"a\t"] {
        assert!(!well_formed(name, b"1"));
        assert!(!round_trips(&[(name, b"1")]));
    }
}

#[test]
fn a_value_must_not_hold_a_semicolon() {
    assert!(!well_formed(b"a", b"1;2"));
    assert!(!round_trips(&[(b"a", b"1;2")]));
}

#[test]
fn a_value_must_not_start_or_end_with_a_space_or_tab() {
    for value in [&b" 1"[..], b"1 ", b"\t1", b"1\t", b" "] {
        assert!(!well_formed(b"a", value));
        assert!(!round_trips(&[(b"a", value)]));
    }
}

#[test]
fn a_value_must_not_be_quoted() {
    for value in [&b"\"1\""[..], b"\"\""] {
        assert!(!well_formed(b"a", value));
        assert!(!round_trips(&[(b"a", value)]));
    }
}

// Property tests. Each one, except `parse_never_panics`, checks on random
// inputs the statement of the Lean theorem of the same name in
// `proofs/RastapiProofs/Cookie.lean`.

mod properties {
    use super::{Pair, parsed, well_formed};
    use proptest::prelude::*;
    use rastapi::cookie::{parse, serialize};

    /// Any byte, with the grammar's special bytes made frequent.
    fn byte() -> impl Strategy<Value = u8> {
        prop_oneof![
            4 => any::<u8>(),
            4 => prop::sample::select(&b"ab"[..]),
            1 => prop::sample::select(&b";= \t\"\r\n\xff"[..]),
        ]
    }

    fn bytes(max: usize) -> impl Strategy<Value = Vec<u8>> {
        prop::collection::vec(byte(), 0..=max)
    }

    /// Any pairs, well formed or not.
    fn any_pairs() -> impl Strategy<Value = Vec<Pair>> {
        prop::collection::vec((bytes(5), bytes(5)), 0..5)
    }

    fn well_formed_pair() -> impl Strategy<Value = Pair> {
        (bytes(5), bytes(5))
            .prop_filter("not well formed", |(name, value)| well_formed(name, value))
    }

    fn well_formed_pairs() -> impl Strategy<Value = Vec<Pair>> {
        prop::collection::vec(well_formed_pair(), 0..6)
    }

    /// Any header, and headers written from pairs, so that pieces with and
    /// without `=`, quotes and spaces all occur.
    fn any_header() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            any::<Vec<u8>>(),
            bytes(24),
            any_pairs().prop_map(|pairs| serialize(as_slices(&pairs))),
        ]
    }

    fn as_slices(pairs: &[Pair]) -> impl Iterator<Item = (&[u8], &[u8])> {
        pairs
            .iter()
            .map(|(name, value)| (name.as_slice(), value.as_slice()))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// No input makes `parse` panic, and every name and value it yields
        /// is a piece of the input: it never invents a cookie. Rust only:
        /// Lean functions are total.
        #[test]
        fn parse_never_panics(header in any_header()) {
            let input = header.as_ptr_range();
            for (name, value) in parse(&header) {
                for piece in [name, value] {
                    let range = piece.as_ptr_range();
                    prop_assert!(input.start <= range.start && range.end <= input.end);
                }
            }
        }

        /// Mirrors the Lean theorem `parse_valid`: no parsed name is empty
        /// or holds `=` or `;`, and no parsed value holds `;`.
        #[test]
        fn parse_valid(header in any_header()) {
            for (name, value) in parse(&header) {
                prop_assert!(!name.is_empty());
                prop_assert!(!name.contains(&b'='));
                prop_assert!(!name.contains(&b';'));
                prop_assert!(!value.contains(&b';'));
            }
        }

        /// Mirrors the Lean theorem `parse_append`:
        /// `parse (a ++ ";" ++ b) = parse a ++ parse b`, so several `Cookie`
        /// lines read as one line joined with `;`.
        #[test]
        fn parse_append(a in any_header(), b in any_header()) {
            let mut joined = a.clone();
            joined.push(b';');
            joined.extend_from_slice(&b);

            let mut expected = parsed(&a);
            expected.extend(parsed(&b));
            prop_assert_eq!(parsed(&joined), expected);
        }

        /// Mirrors the Lean theorem `parse_serialize`: if every pair is well
        /// formed then `parse (serialize pairs) = pairs`.
        #[test]
        fn parse_serialize(pairs in well_formed_pairs()) {
            prop_assert_eq!(parsed(&serialize(as_slices(&pairs))), pairs);
        }

        /// Mirrors the Lean theorem `parse_serialize_iff`:
        /// `parse (serialize pairs) = pairs` exactly when every pair is well
        /// formed, so the predicate is the weakest that works.
        #[test]
        fn parse_serialize_iff(pairs in any_pairs()) {
            let round_trips = parsed(&serialize(as_slices(&pairs))) == pairs;
            let all_well_formed = pairs.iter().all(|(name, value)| well_formed(name, value));
            prop_assert_eq!(round_trips, all_well_formed, "{:?}", pairs);
        }
    }
}
