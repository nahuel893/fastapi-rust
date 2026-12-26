//! What a route needs from the app, collected while its handler is described
//! and checked by `into_router`.

use std::any::{TypeId, type_name};

use crate::operation::OperationError;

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
    /// The name of the type of the dependency; empty for the handler.
    name: &'static str,
    /// In the order they are asked for.
    dependencies: Vec<TypeId>,
    states: Vec<StateType>,
    /// Why its arguments cannot be read, if they cannot.
    error: Option<OperationError>,
}

/// A type of state and its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StateType {
    pub(crate) id: TypeId,
    pub(crate) name: &'static str,
}

/// What a route needs once the overrides are in place.
#[derive(Debug, Default)]
pub(crate) struct Needs {
    /// Once each, in the order they are asked for.
    pub(crate) states: Vec<StateType>,
    /// The names of the first dependencies found to need each other: each
    /// one asks for the next, and the last for the first.
    pub(crate) cycle: Option<Vec<&'static str>>,
    /// The first error of a function that a request would run.
    pub(crate) error: Option<OperationError>,
}

impl Node {
    fn new(owner: Owner, name: &'static str) -> Self {
        Self {
            owner,
            name,
            dependencies: Vec::new(),
            states: Vec::new(),
            error: None,
        }
    }
}

impl Default for Wiring {
    fn default() -> Self {
        Self {
            uses_context: false,
            nodes: vec![Node::new(None, "")],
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

    fn position(&self, owner: Owner) -> Option<usize> {
        self.nodes.iter().position(|node| node.owner == owner)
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
        self.use_context();
        let id = TypeId::of::<D>();
        let current = self.current();
        self.nodes[current].dependencies.push(id);
        let new = self.position(Some(id)).is_none();
        if new {
            self.path.push(self.nodes.len());
            self.nodes.push(Node::new(Some(id), type_name::<D>()));
        }
        new
    }

    /// Records why the arguments of what is being described cannot be read.
    pub(crate) fn fail(&mut self, error: OperationError) {
        let current = self.current();
        self.nodes[current].error = Some(error);
    }

    pub(crate) fn leave(&mut self) {
        self.path.pop();
    }

    pub(crate) fn require_state<T: 'static>(&mut self) {
        self.use_context();
        let current = self.current();
        self.nodes[current].states.push(StateType {
            id: TypeId::of::<T>(),
            name: type_name::<T>(),
        });
    }

    /// What the route needs when `replacement` gives the wiring of the
    /// function that takes the place of a dependency, if any. It is asked at
    /// most once for each dependency the route reaches.
    pub(crate) fn needs(mut self, mut replacement: impl FnMut(TypeId) -> Option<Wiring>) -> Needs {
        let mut needs = Needs::default();
        // The nodes from the handler to the one being visited, each with how
        // many of its dependencies were visited. Not recursive: the depth is
        // up to the app.
        let mut path: Vec<(usize, usize)> = Vec::new();
        let mut visited = vec![false; self.nodes.len()];
        self.visit(0, &mut path, &mut visited, &mut needs);
        while let Some((node, next)) = path.last_mut() {
            let Some(&id) = self.nodes[*node].dependencies.get(*next) else {
                path.pop();
                continue;
            };
            *next += 1;
            let Some(found) = self.position(Some(id)) else {
                continue;
            };
            if visited[found] {
                let start = path.iter().position(|(node, _)| *node == found);
                if let Some(start) = start {
                    needs.cycle.get_or_insert_with(|| {
                        let cycle = path[start..].iter();
                        cycle.map(|(node, _)| self.nodes[*node].name).collect()
                    });
                }
                continue;
            }
            if let Some(wiring) = replacement(id) {
                self.replace(found, wiring);
                visited.resize(self.nodes.len(), false);
            }
            self.visit(found, &mut path, &mut visited, &mut needs);
        }
        needs
    }

    fn visit(
        &self,
        index: usize,
        path: &mut Vec<(usize, usize)>,
        visited: &mut [bool],
        needs: &mut Needs,
    ) {
        visited[index] = true;
        path.push((index, 0));
        if needs.error.is_none() {
            needs.error.clone_from(&self.nodes[index].error);
        }
        for state in &self.nodes[index].states {
            if !needs.states.contains(state) {
                needs.states.push(*state);
            }
        }
    }

    /// Gives the node `index` what the handler of `wiring` needs, and adds
    /// the dependencies this one does not know.
    fn replace(&mut self, index: usize, wiring: Wiring) {
        for node in wiring.nodes {
            if node.owner.is_none() {
                self.nodes[index].dependencies = node.dependencies;
                self.nodes[index].states = node.states;
                self.nodes[index].error = node.error;
            } else if self.position(node.owner).is_none() {
                self.nodes.push(node);
            }
        }
    }
}
