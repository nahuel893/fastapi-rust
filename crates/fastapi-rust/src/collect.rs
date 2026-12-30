//! One answer for the arguments of a handler that were rejected.
//!
//! [`Endpoint::call`](crate::Endpoint::call) reads every argument and hands
//! each rejection, as a response, to [`Rejections`]. The rule, proved in
//! `proofs/FastapiRustProofs/Collect.lean`:
//!
//! - the first rejection that is not a validation error is the answer, and
//!   stops the arguments after it;
//! - otherwise the validation errors of all the arguments are joined, in
//!   argument order, into one `422`.

use std::ops::ControlFlow;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::validation::ValidationError;

/// The validation errors of the arguments read so far.
#[derive(Default)]
pub(crate) enum Rejections {
    /// No argument was rejected.
    #[default]
    None,
    /// One was: its response, kept as the extractor built it.
    One(Response),
    /// Several were: their errors, joined in argument order.
    Many(ValidationError),
}

impl Rejections {
    /// Records the rejection of one argument.
    ///
    /// A validation error (a `422` carrying its [`ValidationError`], as
    /// `ValidationError::into_response` builds it) is kept, and the next
    /// arguments are read. Any other response is given back at once: it is
    /// the answer.
    pub(crate) fn reject(&mut self, mut response: Response) -> ControlFlow<Response> {
        if response.status() != StatusCode::UNPROCESSABLE_ENTITY {
            return ControlFlow::Break(response);
        }
        *self = match std::mem::take(self) {
            Self::None => {
                if response.extensions().get::<ValidationError>().is_none() {
                    return ControlFlow::Break(response);
                }
                Self::One(response)
            }
            Self::One(mut first) => {
                let Some(error) = response.extensions_mut().remove::<ValidationError>() else {
                    *self = Self::One(first);
                    return ControlFlow::Break(response);
                };
                match first.extensions_mut().remove::<ValidationError>() {
                    Some(mut errors) => {
                        errors.extend(error);
                        Self::Many(errors)
                    }
                    // Not reachable: `One` only holds responses that carry
                    // their error.
                    None => Self::Many(error),
                }
            }
            Self::Many(mut errors) => {
                let Some(error) = response.extensions_mut().remove::<ValidationError>() else {
                    *self = Self::Many(errors);
                    return ControlFlow::Break(response);
                };
                errors.extend(error);
                Self::Many(errors)
            }
        };
        ControlFlow::Continue(())
    }

    /// The answer once every argument was read: the response of the only
    /// rejected argument as it is, or one `422` with the errors of all of
    /// them. `None` when no argument was rejected.
    pub(crate) fn finish(self) -> Option<Response> {
        match self {
            Self::None => None,
            Self::One(response) => Some(response),
            Self::Many(errors) => Some(errors.into_response()),
        }
    }
}

/// An argument while the others are read.
pub(crate) enum Slot<T> {
    /// Not read yet.
    Pending,
    Value(T),
    /// Its error is in the `Rejections`.
    Rejected,
}

impl Rejections {
    /// Keeps what an argument gave: its value, or its validation error.
    ///
    /// `Break` is the answer when the rejection is not a validation error.
    pub(crate) fn keep<T>(
        &mut self,
        read: Result<T, impl IntoResponse>,
    ) -> ControlFlow<Response, Slot<T>> {
        match read {
            Ok(value) => ControlFlow::Continue(Slot::Value(value)),
            Err(rejection) => self
                .reject(rejection.into_response())
                .map_continue(|()| Slot::Rejected),
        }
    }
}

/// Reads one argument into its slot, or returns from the function with the
/// answer, wrapped in `$wrap`.
///
/// `first` is the first of the two passes over the arguments: it reads the
/// dependencies and leaves the others pending, for the second.
macro_rules! keep {
    ($rejections:ident, first $ty:ident, $parts:expr, $wrap:expr) => {
        match $ty::resolve_first($parts).await {
            None => Slot::Pending,
            Some(read) => match $rejections.keep(read) {
                ControlFlow::Continue(slot) => slot,
                ControlFlow::Break(response) => return $wrap(response),
            },
        }
    };
    // The second pass when no value is wanted, only its error.
    ($rejections:ident, drop $slot:ident = $read:expr, $wrap:expr) => {
        if matches!($slot, Slot::Pending) {
            if let ControlFlow::Break(response) = $rejections.keep($read.await) {
                return $wrap(response);
            }
        }
    };
    ($rejections:ident, $slot:ident = $read:expr, $wrap:expr) => {
        if matches!($slot, Slot::Pending) {
            $slot = match $rejections.keep($read.await) {
                ControlFlow::Continue(slot) => slot,
                ControlFlow::Break(response) => return $wrap(response),
            };
        }
    };
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::validation::{ErrorDetail, Loc};

    fn error(name: &str) -> ValidationError {
        ValidationError::new(ErrorDetail::new(
            "missing",
            Loc::new().key("query").key(name),
            "Field required",
            (),
        ))
    }

    fn carried(response: &Response) -> Vec<String> {
        response
            .extensions()
            .get::<ValidationError>()
            .map(|error| {
                error
                    .details()
                    .iter()
                    .map(|detail| detail.loc().to_value().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn nothing_rejected_is_no_answer() {
        assert!(Rejections::default().finish().is_none());
    }

    #[test]
    fn validation_errors_are_joined_in_the_order_they_arrive() {
        let mut rejections = Rejections::default();
        for name in ["a", "b", "c"] {
            assert!(rejections.reject(error(name).into_response()).is_continue());
        }

        let response = rejections.finish();

        assert_eq!(
            response.as_ref().map(carried),
            Some(vec![
                r#"["query","a"]"#.to_owned(),
                r#"["query","b"]"#.to_owned(),
                r#"["query","c"]"#.to_owned(),
            ])
        );
    }

    #[test]
    fn another_rejection_is_given_back_and_what_was_kept_stays() {
        let mut rejections = Rejections::default();
        assert!(rejections.reject(error("a").into_response()).is_continue());

        let stopped = rejections.reject(StatusCode::UNAUTHORIZED.into_response());

        assert!(
            matches!(stopped, ControlFlow::Break(response) if response.status() == StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            rejections.finish().as_ref().map(carried),
            Some(vec![r#"["query","a"]"#.to_owned()])
        );
    }

    #[test]
    fn a_422_that_carries_no_error_is_another_rejection() {
        for kept in 0..3 {
            let mut rejections = Rejections::default();
            for _ in 0..kept {
                assert!(rejections.reject(error("a").into_response()).is_continue());
            }

            let stopped = rejections.reject(StatusCode::UNPROCESSABLE_ENTITY.into_response());

            assert!(stopped.is_break(), "after {kept} kept errors");
            assert_eq!(
                rejections
                    .finish()
                    .map_or(0, |response| carried(&response).len()),
                kept
            );
        }
    }

    /// What reading one argument gives, as in `Collect.lean`.
    #[derive(Debug, Clone)]
    enum Outcome {
        Ok,
        Invalid(Vec<String>),
        Other(u16),
    }

    /// What the request is answered with.
    #[derive(Debug, PartialEq)]
    enum Answer {
        Run,
        Invalid(Vec<String>),
        Other(u16),
    }

    fn outcomes() -> impl Strategy<Value = Vec<Outcome>> {
        let outcome = prop_oneof![
            3 => Just(Outcome::Ok),
            3 => proptest::collection::vec("[a-c]", 1..3).prop_map(Outcome::Invalid),
            1 => (400u16..=403).prop_map(Outcome::Other),
            // A `422` that carries no error is another rejection too.
            1 => Just(Outcome::Other(422)),
        ];
        proptest::collection::vec(outcome, 0..8)
    }

    fn joined(names: &[String]) -> Option<ValidationError> {
        ValidationError::from_details(
            names
                .iter()
                .map(|name| {
                    ErrorDetail::new(
                        "missing",
                        Loc::new().key("query").key(name),
                        "Field required",
                        (),
                    )
                })
                .collect(),
        )
    }

    /// The loop of `Endpoint::call` over `outcomes`.
    fn collect(outcomes: &[Outcome]) -> Answer {
        let mut rejections = Rejections::default();
        for outcome in outcomes {
            let response = match outcome {
                Outcome::Ok => continue,
                Outcome::Invalid(names) => match joined(names) {
                    Some(error) => error.into_response(),
                    None => continue,
                },
                Outcome::Other(status) => match StatusCode::from_u16(*status) {
                    Ok(status) => status.into_response(),
                    Err(_) => continue,
                },
            };
            if let ControlFlow::Break(response) = rejections.reject(response) {
                return Answer::Other(response.status().as_u16());
            }
        }
        match rejections.finish() {
            None => Answer::Run,
            Some(response) => Answer::Invalid(
                response
                    .extensions()
                    .get::<ValidationError>()
                    .map(|error| {
                        error
                            .details()
                            .iter()
                            .map(|detail| match detail.loc().segments() {
                                [_, crate::validation::LocSegment::Key(name)] => name.clone(),
                                _ => String::new(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
        }
    }

    proptest! {
        #[test]
        fn collect_first_other(outcomes in outcomes()) {
            let first = outcomes.iter().find_map(|outcome| match outcome {
                Outcome::Other(status) => Some(*status),
                _ => None,
            });
            prop_assume!(first.is_some());

            prop_assert_eq!(Some(collect(&outcomes)), first.map(Answer::Other));
        }

        #[test]
        fn collect_run_iff(outcomes in outcomes()) {
            let all_read = outcomes.iter().all(|outcome| matches!(outcome, Outcome::Ok));

            prop_assert_eq!(collect(&outcomes) == Answer::Run, all_read);
        }

        #[test]
        fn collect_joins(outcomes in outcomes()) {
            prop_assume!(!outcomes.iter().any(|outcome| matches!(outcome, Outcome::Other(_))));
            let errors: Vec<String> = outcomes
                .iter()
                .filter_map(|outcome| match outcome {
                    Outcome::Invalid(names) => Some(names.clone()),
                    _ => None,
                })
                .flatten()
                .collect();
            prop_assume!(!errors.is_empty());

            prop_assert_eq!(collect(&outcomes), Answer::Invalid(errors));
        }
    }
}
