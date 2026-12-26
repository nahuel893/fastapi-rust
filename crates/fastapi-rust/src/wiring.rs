//! What a route needs from the app, collected while its handler is described
//! and checked by `into_router`.

use std::any::TypeId;

/// The needs of one route.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Wiring {
    uses_context: bool,
    /// The types of state, once each, in the order they are asked for.
    states: Vec<StateType>,
}

/// A type of state and its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StateType {
    pub(crate) id: TypeId,
    pub(crate) name: &'static str,
}

impl Wiring {
    /// True when the route must be given a request context.
    pub(crate) fn uses_context(&self) -> bool {
        self.uses_context
    }

    pub(crate) fn require_state<T: 'static>(&mut self) {
        self.uses_context = true;
        let state = StateType {
            id: TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
        };
        if !self.states.contains(&state) {
            self.states.push(state);
        }
    }

    pub(crate) fn states(&self) -> &[StateType] {
        &self.states
    }
}
