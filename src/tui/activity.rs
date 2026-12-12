//! Recent levels, for the activity graphs: the mixed output of each toy and
//! the level of each program on it.

use std::collections::BTreeMap;

use crate::mixer::{ClientId, ToyIndex, ToyView};

const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// The newest levels of each toy and of each program on it.
#[derive(Debug)]
pub struct Activity {
    width: usize,
    toys: BTreeMap<ToyIndex, ToyHistory>,
}

#[derive(Debug, Default)]
struct ToyHistory {
    output: Vec<f64>,
    programs: BTreeMap<ClientId, (String, Vec<f64>)>,
}

/// A program on a toy, with its recent levels.
#[derive(Debug, PartialEq)]
pub struct Incoming<'a> {
    pub name: &'a str,
    pub history: &'a [f64],
}

impl Incoming<'_> {
    /// The newest level.
    pub fn level(&self) -> f64 {
        self.history.last().copied().unwrap_or(0.0)
    }
}

impl Activity {
    /// Keeps the newest `width` samples.
    pub fn new(width: usize) -> Self {
        Activity {
            width,
            toys: BTreeMap::new(),
        }
    }

    /// Adds one sample of every toy. A program that has stopped reads 0
    /// until its whole history is 0, then it is dropped.
    pub fn sample(&mut self, toys: &[ToyView]) {
        let width = self.width;
        let push = |history: &mut Vec<f64>, level: f64| {
            history.push(level);
            let excess = history.len().saturating_sub(width);
            history.drain(..excess);
        };
        self.toys
            .retain(|index, _| toys.iter().any(|t| t.index == *index));
        for toy in toys {
            let history = self.toys.entry(toy.index).or_default();
            push(&mut history.output, toy.output);
            for (client, (_, levels)) in &mut history.programs {
                let level = toy.programs.iter().find(|p| p.client == *client);
                push(levels, level.map_or(0.0, |p| p.level));
            }
            for program in &toy.programs {
                history
                    .programs
                    .entry(program.client)
                    .or_insert_with(|| (program.name.clone(), vec![program.level]));
            }
            history.programs.retain(|client, (_, levels)| {
                toy.programs.iter().any(|p| p.client == *client) || levels.iter().any(|l| *l != 0.0)
            });
        }
    }

    /// The toy's recent mixed output, oldest first.
    pub fn output(&self, toy: ToyIndex) -> &[f64] {
        self.toys.get(&toy).map_or(&[], |t| &t.output)
    }

    /// The program's recent levels on the toy, oldest first.
    pub fn program(&self, toy: ToyIndex, client: ClientId) -> &[f64] {
        self.toys
            .get(&toy)
            .and_then(|t| t.programs.get(&client))
            .map_or(&[], |(_, levels)| levels)
    }

    /// The programs on the toy, in the `priority` order, then the rest in
    /// the order they connected.
    pub fn incoming(&self, toy: ToyIndex, priority: &[String]) -> Vec<Incoming<'_>> {
        let mut incoming: Vec<Incoming> = self
            .toys
            .get(&toy)
            .into_iter()
            .flat_map(|t| &t.programs)
            .map(|(_, (name, history))| Incoming { name, history })
            .collect();
        incoming.sort_by_key(|p| {
            priority
                .iter()
                .position(|n| n == p.name)
                .unwrap_or(priority.len())
        });
        incoming
    }
}

/// Draws levels from 0 to 1 as block characters; 0 is the lowest block.
pub fn sparkline(levels: &[f64]) -> String {
    levels
        .iter()
        .map(|l| BLOCKS[(l.clamp(0.0, 1.0) * 7.0).round() as usize])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::{Mode, ProgramLevel, ToyView};

    fn view(index: u32, output: f64, programs: &[(u64, &str, f64)]) -> ToyView {
        ToyView {
            index,
            name: format!("toy {index}"),
            mode: Mode::Strongest,
            modes: &Mode::ALL,
            output,
            programs: programs
                .iter()
                .map(|(client, name, level)| ProgramLevel {
                    client: *client,
                    name: (*name).into(),
                    level: *level,
                })
                .collect(),
        }
    }

    #[test]
    fn sample_appends_and_caps_at_width() {
        let mut activity = Activity::new(3);
        for level in [0.1, 0.2, 0.3, 0.4] {
            activity.sample(&[view(7, level, &[(1, "a", level / 2.0)])]);
        }
        assert_eq!(activity.output(7), [0.2, 0.3, 0.4]);
        assert_eq!(activity.program(7, 1), [0.1, 0.15, 0.2]);
    }

    #[test]
    fn a_program_that_stops_falls_to_zero_before_it_is_dropped() {
        let mut activity = Activity::new(2);
        activity.sample(&[view(7, 0.5, &[(1, "a", 0.5)])]);
        activity.sample(&[view(7, 0.0, &[])]);
        assert_eq!(activity.program(7, 1), [0.5, 0.0]);
        activity.sample(&[view(7, 0.0, &[])]);
        assert_eq!(activity.program(7, 1), [] as [f64; 0]);
        assert!(activity.incoming(7, &[]).is_empty());
    }

    #[test]
    fn a_program_at_zero_stays_while_it_is_present() {
        let mut activity = Activity::new(2);
        for _ in 0..3 {
            activity.sample(&[view(7, 0.0, &[(1, "a", 0.0)])]);
        }
        assert_eq!(activity.program(7, 1), [0.0, 0.0]);
    }

    #[test]
    fn gone_toys_are_dropped() {
        let mut activity = Activity::new(2);
        activity.sample(&[view(7, 0.5, &[(1, "a", 0.5)])]);
        activity.sample(&[]);
        assert_eq!(activity.output(7), [] as [f64; 0]);
        assert_eq!(activity.program(7, 1), [] as [f64; 0]);
    }

    #[test]
    fn incoming_follows_the_priority_order() {
        let mut activity = Activity::new(2);
        activity.sample(&[view(7, 0.9, &[(1, "a", 0.1), (2, "b", 0.2), (3, "c", 0.3)])]);
        let priority = ["c".to_owned(), "a".to_owned()];
        let names: Vec<&str> = activity
            .incoming(7, &priority)
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["c", "a", "b"]);
        let incoming = activity.incoming(7, &priority);
        assert_eq!(incoming[0].history, [0.3]);
        assert_eq!(incoming[0].level(), 0.3);
    }

    #[test]
    fn sparkline_maps_levels_to_blocks() {
        assert_eq!(sparkline(&[0.0, 0.5, 1.0]), "▁▅█");
        assert_eq!(sparkline(&[-1.0, 0.14, 0.15, 2.0]), "▁▂▂█");
        assert_eq!(sparkline(&[]), "");
    }

    #[test]
    fn an_empty_history_has_level_zero() {
        let incoming = Incoming {
            name: "a",
            history: &[],
        };
        assert_eq!(incoming.level(), 0.0);
    }
}
