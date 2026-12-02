//! The three panes of the views, and the words that name them.

/// A pane of the full-screen view and of the page of `urepo ui`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    /// The tasks of the selection, each with its state.
    Tasks,
    /// The output of the selected task.
    Output,
    /// The release status of every project.
    Release,
}

impl Pane {
    /// The pane `tab` moves to.
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Tasks => Self::Output,
            Self::Output => Self::Release,
            Self::Release => Self::Tasks,
        }
    }

    /// The pane's title, which the page of `urepo ui` writes the same way.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Tasks => "tasks",
            Self::Output => "output",
            Self::Release => "release status",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_visits_every_pane_and_returns_to_the_first() {
        let mut pane = Pane::Tasks;
        let mut visited = Vec::new();
        for _ in 0..3 {
            visited.push(pane);
            pane = pane.next();
        }
        assert_eq!(visited, [Pane::Tasks, Pane::Output, Pane::Release]);
        assert_eq!(pane, Pane::Tasks);
    }
}
