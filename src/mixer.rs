//! Mixing: combines the levels several programs set on one toy's outputs.
//!
//! Pure logic, with no Buttplug types: an output is known by its toy index,
//! feature index and the output type's name (`"Vibrate"`, `"Position"`).

/// How a toy combines the levels of several programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The highest level wins.
    Strongest,
    /// The most recent command wins.
    Latest,
    /// The program highest in the priority order wins while it is active.
    Priority,
    /// The levels are summed, capped at the maximum.
    Add,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Strongest, Mode::Latest, Mode::Priority, Mode::Add];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Strongest => "strongest",
            Mode::Latest => "latest",
            Mode::Priority => "priority",
            Mode::Add => "add",
        }
    }

    /// The mode after this one in `allowed`, wrapping round. A mode not in
    /// `allowed` goes to its first entry.
    pub fn next(self, allowed: &[Mode]) -> Mode {
        self.step(allowed, 1)
    }

    /// The mode before this one in `allowed`, wrapping round. A mode not in
    /// `allowed` goes to its first entry.
    pub fn prev(self, allowed: &[Mode]) -> Mode {
        self.step(allowed, allowed.len() - 1)
    }

    fn step(self, allowed: &[Mode], by: usize) -> Mode {
        match allowed.iter().position(|m| *m == self) {
            Some(i) => allowed[(i + by) % allowed.len()],
            None => allowed[0],
        }
    }
}

/// Whether an output takes a strength or a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputClass {
    Level,
    Position,
}

impl OutputClass {
    pub fn of(output_type: &str) -> OutputClass {
        if output_type == "Position" {
            OutputClass::Position
        } else {
            OutputClass::Level
        }
    }

    /// The modes that make sense for this class: positions cannot be
    /// compared or summed.
    pub fn modes(self) -> &'static [Mode] {
        match self {
            OutputClass::Level => &Mode::ALL,
            OutputClass::Position => &[Mode::Latest, Mode::Priority],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_wraps_round_all_modes() {
        let all = &Mode::ALL;
        assert_eq!(Mode::Strongest.next(all), Mode::Latest);
        assert_eq!(Mode::Latest.next(all), Mode::Priority);
        assert_eq!(Mode::Priority.next(all), Mode::Add);
        assert_eq!(Mode::Add.next(all), Mode::Strongest);
    }

    #[test]
    fn prev_is_the_reverse() {
        let all = &Mode::ALL;
        assert_eq!(Mode::Strongest.prev(all), Mode::Add);
        assert_eq!(Mode::Add.prev(all), Mode::Priority);
        assert_eq!(Mode::Priority.prev(all), Mode::Latest);
        assert_eq!(Mode::Latest.prev(all), Mode::Strongest);
    }

    #[test]
    fn position_offers_only_latest_and_priority() {
        assert_eq!(OutputClass::of("Position"), OutputClass::Position);
        assert_eq!(OutputClass::of("Vibrate"), OutputClass::Level);
        assert_eq!(
            OutputClass::Position.modes(),
            &[Mode::Latest, Mode::Priority]
        );
        assert_eq!(OutputClass::Level.modes(), &Mode::ALL);
    }

    #[test]
    fn next_from_a_disallowed_mode_goes_to_the_first_allowed() {
        let position = OutputClass::Position.modes();
        assert_eq!(Mode::Add.next(position), Mode::Latest);
        assert_eq!(Mode::Strongest.prev(position), Mode::Latest);
        assert_eq!(Mode::Priority.next(position), Mode::Latest);
        assert_eq!(Mode::Latest.prev(position), Mode::Priority);
    }

    #[test]
    fn labels_are_lowercase_names() {
        let labels: Vec<_> = Mode::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(labels, ["strongest", "latest", "priority", "add"]);
    }
}
