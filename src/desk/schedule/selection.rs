//! A subtree rule follows the visible management hierarchy. A single-home
//! override (e.g. "show the item I just created") never changes inheritance.
use super::*;
use gpui_kit::accesskit::Toggled;

#[derive(Clone, Default, PartialEq)]
pub(in crate::desk) enum Selection {
    /// Original SDK board, including its direct collections.
    #[default]
    Current,
    Filter {
        all: bool,
        branches: HashMap<Id, bool>,
        homes: HashMap<Id, bool>,
    },
}

impl Selection {
    pub fn all(show: bool) -> Self {
        Self::Filter {
            all: show,
            branches: HashMap::new(),
            homes: HashMap::new(),
        }
    }

    pub fn only(id: Id) -> Self {
        Self::Filter {
            all: false,
            branches: HashMap::new(),
            homes: [(id, true)].into(),
        }
    }

    /// The SDK supplies visible parents first. Never infer a missing parent
    /// from an old rule, a scope name, indentation, or the list of open rows.
    pub fn resolve(&self, desk: &Desk) -> HashSet<Id> {
        let Self::Filter {
            all,
            branches,
            homes,
        } = self
        else {
            return desk
                .scopes
                .iter()
                .find(|s| s.id == desk.scope)
                .map(|s| s.id)
                .into_iter()
                .collect();
        };
        let mut inherited = HashMap::with_capacity(desk.scopes.len());
        let mut visible = HashSet::new();
        for s in &desk.scopes {
            let show = branches
                .get(&s.id)
                .copied()
                .or_else(|| s.home.and_then(|parent| inherited.get(&parent).copied()))
                .unwrap_or(*all);
            inherited.insert(s.id, show);
            if homes.get(&s.id).copied().unwrap_or(show) {
                visible.insert(s.id);
            }
        }
        visible
    }

    /// Compute once for the entire tree, including descendants hidden by folds.
    /// The node's own work counts too, even when every child is checked.
    pub fn marks(&self, desk: &Desk) -> HashMap<Id, Toggled> {
        let visible = self.resolve(desk);
        let mut marks: HashMap<Id, Toggled> = desk
            .scopes
            .iter()
            .map(|s| (s.id, visible.contains(&s.id).into()))
            .collect();
        for scope in desk.scopes.iter().rev() {
            let state = marks[&scope.id];
            if let Some(parent) = scope.home.and_then(|p| marks.get_mut(&p))
                && *parent != state
            {
                *parent = Toggled::Mixed;
            }
        }
        marks
    }

    pub(super) fn empty(&self) -> bool {
        matches!(self, Self::Filter { all: false, branches, homes }
            if branches.is_empty() && homes.is_empty())
    }

    fn manual(&self, current: Id) -> Self {
        match self {
            Self::Current => Self::only(current),
            filter => filter.clone(),
        }
    }

    pub(super) fn toggle(&self, desk: &Desk, id: Id, single: bool) -> Self {
        let visible = self.resolve(desk);
        let mut family = HashSet::new();
        for scope in &desk.scopes {
            if scope.id == id || (!single && scope.home.is_some_and(|p| family.contains(&p))) {
                family.insert(scope.id);
            }
        }
        if family.is_empty() {
            return self.clone();
        }
        // An indeterminate check box fills in missing descendants. A full
        // one clears the branch. Neither operation changes adjacent branches.
        let show = !family.is_subset(&visible);
        // An empty projection is not a global "hide all" decision. New
        // siblings still inherit their parent's explicit selection.
        let mut result = self.manual(desk.scope);
        if let Self::Filter {
            branches, homes, ..
        } = &mut result
        {
            if single {
                homes.insert(id, show);
            } else {
                branches.retain(|k, _| !family.contains(k));
                homes.retain(|k, _| !family.contains(k));
                branches.insert(id, show);
            }
        }
        result
    }
}

#[cfg(test)]
mod checks;
