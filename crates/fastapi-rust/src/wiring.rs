//! What a route needs from the app, collected while its handler is described
//! and checked by `into_router`.

use std::any::TypeId;

/// Whose arguments are being described: a dependency, or the handler.
pub(crate) type Owner = Option<TypeId>;

/// The needs of one route: a graph whose first node is the handler and the
/// others its dependencies, once each.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wiring {
    uses_context: bool,
    nodes: Vec<Node>,
    /// The nodes being described, by index: the handler, one of its
    /// dependencies, one of that one's, and so on.
    path: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    owner: Owner,
    /// In the order they are asked for, by index.
    dependencies: Vec<usize>,
    states: Vec<StateType>,
}

/// A type of state and its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StateType {
    pub(crate) id: TypeId,
    pub(crate) name: &'static str,
}

impl Node {
    fn new(owner: Owner) -> Self {
        Self {
            owner,
            dependencies: Vec::new(),
            states: Vec::new(),
        }
    }
}

impl Default for Wiring {
    fn default() -> Self {
        Self {
            uses_context: false,
            nodes: vec![Node::new(None)],
            path: Vec::new(),
        }
    }
}

impl Wiring {
    /// True when the route must be given a request context.
    pub(crate) fn uses_context(&self) -> bool {
        self.uses_context
    }

    pub(crate) fn use_context(&mut self) {
        self.uses_context = true;
    }

    fn current(&self) -> usize {
        self.path.last().copied().unwrap_or_default()
    }

    /// Whose arguments are being described now.
    pub(crate) fn owner(&self) -> Owner {
        self.nodes[self.current()].owner
    }

    /// Records that what is being described uses the dependency `D`.
    ///
    /// True when `D` is new: it is what is being described until
    /// [`leave`](Self::leave).
    pub(crate) fn enter<D: 'static>(&mut self) -> bool {
        self.uses_context = true;
        let owner = Some(TypeId::of::<D>());
        let known = self.nodes.iter().position(|node| node.owner == owner);
        let index = known.unwrap_or(self.nodes.len());
        let current = self.current();
        self.nodes[current].dependencies.push(index);
        if known.is_none() {
            self.nodes.push(Node::new(owner));
            self.path.push(index);
        }
        known.is_none()
    }

    pub(crate) fn leave(&mut self) {
        self.path.pop();
    }

    pub(crate) fn require_state<T: 'static>(&mut self) {
        self.uses_context = true;
        let current = self.current();
        self.nodes[current].states.push(StateType {
            id: TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
        });
    }

    /// The types of state the route needs, once each, in the order they are
    /// asked for.
    pub(crate) fn states(&self) -> Vec<StateType> {
        let mut states: Vec<StateType> = Vec::new();
        for state in self.nodes.iter().flat_map(|node| &node.states) {
            if !states.contains(state) {
                states.push(*state);
            }
        }
        states
    }
}
