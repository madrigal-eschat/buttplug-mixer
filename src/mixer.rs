//! Mixing: combines the levels several programs set on one toy's outputs.
//!
//! Pure logic, with no Buttplug types: an output is known by its toy index,
//! feature index and the output type's name (`"Vibrate"`, `"Position"`).

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// How a toy combines the levels of several programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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

/// A program connection, numbered by the listener.
pub type ClientId = u64;
/// A toy, by its device index on the upstream server.
pub type ToyIndex = u32;

/// One output of one feature of a toy.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OutputKey {
    pub toy: ToyIndex,
    pub feature: u32,
    /// The output type's name, such as `"Vibrate"` or `"Position"`.
    pub output: String,
}

/// An output a toy offers, with its range in device steps.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputSpec {
    pub key: OutputKey,
    pub range: RangeInclusive<i32>,
}

/// A toy and the outputs it offers.
#[derive(Clone, Debug, PartialEq)]
pub struct ToySpec {
    pub index: ToyIndex,
    pub name: String,
    pub outputs: Vec<OutputSpec>,
}

/// A mixed value to send to an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: OutputKey,
    pub value: i32,
}

/// One program's level on a toy, as a fraction of the full range.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramLevel {
    pub client: ClientId,
    pub name: String,
    pub level: f64,
}

/// What the interface shows of a toy.
#[derive(Clone, Debug, PartialEq)]
pub struct ToyView {
    pub index: ToyIndex,
    pub name: String,
    pub mode: Mode,
    pub modes: &'static [Mode],
    /// The mixed output, as a fraction of the full range.
    pub output: f64,
    /// The programs with a level on this toy, by client id.
    pub programs: Vec<ProgramLevel>,
}

struct Toy {
    name: String,
    mode: Mode,
    modes: &'static [Mode],
}

struct Output {
    range: RangeInclusive<i32>,
    class: OutputClass,
    /// Each program's level, with the sequence number of when it was set.
    levels: HashMap<ClientId, (i32, u64)>,
    /// The last value sent, if any.
    sent: Option<i32>,
}

struct Client {
    name: String,
    /// When it connected, as a sequence number.
    seq: u64,
}

/// The levels every program has set, and the modes that combine them.
#[derive(Default)]
pub struct Mixer {
    toys: BTreeMap<ToyIndex, Toy>,
    outputs: BTreeMap<OutputKey, Output>,
    clients: HashMap<ClientId, Client>,
    priority: Vec<String>,
    seq: u64,
}

impl Mixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the toys. Outputs that remain keep their levels; each toy
    /// takes its mode from `mode_of(name)`, else its current mode, else the
    /// first mode it allows.
    pub fn set_toys(&mut self, toys: Vec<ToySpec>, mode_of: impl Fn(&str) -> Option<Mode>) {
        let mut outputs = BTreeMap::new();
        let mut new_toys = BTreeMap::new();
        for toy in toys {
            let all_positions = toy
                .outputs
                .iter()
                .all(|o| OutputClass::of(&o.key.output) == OutputClass::Position);
            let modes = if all_positions && !toy.outputs.is_empty() {
                OutputClass::Position.modes()
            } else {
                OutputClass::Level.modes()
            };
            let mode = mode_of(&toy.name)
                .or_else(|| self.toys.get(&toy.index).map(|t| t.mode))
                .filter(|m| modes.contains(m))
                .unwrap_or(modes[0]);
            for spec in toy.outputs {
                let output = match self.outputs.remove(&spec.key) {
                    Some(mut kept) => {
                        kept.range = spec.range;
                        kept
                    }
                    None => Output {
                        range: spec.range,
                        class: OutputClass::of(&spec.key.output),
                        levels: HashMap::new(),
                        sent: None,
                    },
                };
                outputs.insert(spec.key, output);
            }
            new_toys.insert(
                toy.index,
                Toy {
                    name: toy.name,
                    mode,
                    modes,
                },
            );
        }
        self.outputs = outputs;
        self.toys = new_toys;
    }

    /// The modes a toy offers: only Latest and Priority when all its outputs
    /// are positions.
    pub fn modes_for(&self, toy: ToyIndex) -> &'static [Mode] {
        self.toys.get(&toy).map_or(&Mode::ALL, |t| t.modes)
    }

    pub fn mode(&self, toy: ToyIndex) -> Option<Mode> {
        self.toys.get(&toy).map(|t| t.mode)
    }

    /// Sets a toy's mode, if it offers it, and returns the outputs whose mix
    /// changed.
    pub fn set_mode(&mut self, toy: ToyIndex, mode: Mode) -> Vec<Change> {
        match self.toys.get_mut(&toy) {
            Some(t) if t.modes.contains(&mode) => t.mode = mode,
            _ => return vec![],
        }
        self.remix(|key| key.toy == toy)
    }

    pub fn priority(&self) -> &[String] {
        &self.priority
    }

    /// Sets the priority order of program names, highest first.
    pub fn set_priority(&mut self, order: Vec<String>) -> Vec<Change> {
        self.priority = order;
        self.remix(|_| true)
    }

    /// The priority order as it applies: the set order, then the names of
    /// connected programs not in it, in connection order.
    pub fn effective_priority(&self) -> Vec<String> {
        let mut order = self.priority.clone();
        let mut clients: Vec<&Client> = self.clients.values().collect();
        clients.sort_by_key(|c| c.seq);
        for c in clients {
            if !order.contains(&c.name) {
                order.push(c.name.clone());
            }
        }
        order
    }

    /// Moves a program one place up (towards first) or down in the
    /// effective priority order, which becomes the set order.
    pub fn move_priority(&mut self, name: &str, up: bool) -> Vec<Change> {
        let mut order = self.effective_priority();
        let Some(from) = order.iter().position(|n| n == name) else {
            return vec![];
        };
        let to = if up {
            from.checked_sub(1)
        } else {
            Some(from + 1)
        };
        let Some(to) = to.filter(|t| *t < order.len()) else {
            return vec![];
        };
        order.swap(from, to);
        self.set_priority(order)
    }

    pub fn connect(&mut self, client: ClientId, name: &str) {
        self.seq += 1;
        self.clients.insert(
            client,
            Client {
                name: name.to_owned(),
                seq: self.seq,
            },
        );
    }

    /// Records a program's level on an output. A level output set to 0 drops
    /// that program's level, as stop does.
    pub fn set_level(&mut self, client: ClientId, key: &OutputKey, value: i32) -> Vec<Change> {
        if !self.clients.contains_key(&client) {
            return vec![];
        }
        let Some(output) = self.outputs.get_mut(key) else {
            return vec![];
        };
        if output.class == OutputClass::Level && value == 0 {
            output.levels.remove(&client);
        } else {
            self.seq += 1;
            output.levels.insert(client, (value, self.seq));
        }
        self.remix(|k| k == key)
    }

    /// Drops every level of a program that has gone.
    pub fn disconnect(&mut self, client: ClientId) -> Vec<Change> {
        if self.clients.remove(&client).is_none() {
            return vec![];
        }
        let mut touched = vec![];
        for (key, output) in &mut self.outputs {
            if output.levels.remove(&client).is_some() {
                touched.push(key.clone());
            }
        }
        self.remix(|k| touched.contains(k))
    }

    /// Forgets every level and every value sent, as when the upstream server
    /// has gone.
    pub fn reset_levels(&mut self) {
        for output in self.outputs.values_mut() {
            output.levels.clear();
            output.sent = None;
        }
    }

    /// The toys with their modes, mixed output and each program's level. A
    /// level is the largest over the toy's outputs, as a fraction of each
    /// output's range.
    pub fn snapshot(&self) -> Vec<ToyView> {
        self.toys
            .iter()
            .map(|(index, toy)| {
                let outputs: Vec<&Output> = self
                    .outputs
                    .iter()
                    .filter(|(k, _)| k.toy == *index)
                    .map(|(_, o)| o)
                    .collect();
                let output = outputs
                    .iter()
                    .map(|o| fraction(o, o.sent.unwrap_or(0)))
                    .fold(0.0, f64::max);
                let mut levels: BTreeMap<ClientId, f64> = BTreeMap::new();
                for o in &outputs {
                    for (client, (value, _)) in &o.levels {
                        let level = levels.entry(*client).or_default();
                        *level = level.max(fraction(o, *value));
                    }
                }
                let programs = levels
                    .into_iter()
                    .map(|(client, level)| ProgramLevel {
                        client,
                        name: self.clients[&client].name.clone(),
                        level,
                    })
                    .collect();
                ToyView {
                    index: *index,
                    name: toy.name.clone(),
                    mode: toy.mode,
                    modes: toy.modes,
                    output,
                    programs,
                }
            })
            .collect()
    }

    fn remix(&mut self, which: impl Fn(&OutputKey) -> bool) -> Vec<Change> {
        let mut changes = vec![];
        for (key, output) in &mut self.outputs {
            if !which(key) {
                continue;
            }
            let toy = &self.toys[&key.toy];
            let mode = if output.class == OutputClass::Position && !Self::ranks(toy.mode) {
                Mode::Latest
            } else {
                toy.mode
            };
            let rank = |client: &ClientId| {
                let c = &self.clients[client];
                let place = self.priority.iter().position(|n| *n == c.name);
                (place.unwrap_or(self.priority.len()), c.seq)
            };
            let Some(value) = mix(output, mode, rank) else {
                continue;
            };
            if output.sent != Some(value) {
                output.sent = Some(value);
                changes.push(Change {
                    key: key.clone(),
                    value,
                });
            }
        }
        changes
    }

    /// Whether a mode picks one program's value, so it also suits positions.
    fn ranks(mode: Mode) -> bool {
        OutputClass::Position.modes().contains(&mode)
    }
}

/// The mixed value of one output, clamped into its range. `None` when a
/// position has no levels: it holds where it is.
fn mix<R: Ord>(output: &Output, mode: Mode, rank: impl Fn(&ClientId) -> R) -> Option<i32> {
    let levels = &output.levels;
    let value = if levels.is_empty() {
        match output.class {
            OutputClass::Level => 0,
            OutputClass::Position => return None,
        }
    } else {
        match mode {
            Mode::Strongest => levels.values().map(|(v, _)| *v).max_by_key(|v| v.abs())?,
            Mode::Latest => levels.values().max_by_key(|(_, seq)| *seq)?.0,
            Mode::Priority => levels.iter().min_by_key(|(c, _)| rank(c))?.1.0,
            Mode::Add => levels.values().map(|(v, _)| *v).sum(),
        }
    };
    Some(value.clamp(*output.range.start(), *output.range.end()))
}

/// A value as a fraction of the largest magnitude in the output's range.
fn fraction(output: &Output, value: i32) -> f64 {
    let full = output.range.start().abs().max(output.range.end().abs());
    if full == 0 {
        return 0.0;
    }
    let value = value.clamp(*output.range.start(), *output.range.end());
    f64::from(value.abs()) / f64::from(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Toy 0 "Edge": two vibrators, 0..=20. Toy 1 "Stroker": one position, 0..=100.
    // Toy 2 "Combo": a vibrator 0..=20 and a position 0..=100.
    fn key(toy: ToyIndex, feature: u32, output: &str) -> OutputKey {
        OutputKey {
            toy,
            feature,
            output: output.to_owned(),
        }
    }

    fn vib(toy: ToyIndex, feature: u32) -> OutputKey {
        key(toy, feature, "Vibrate")
    }

    fn pos(toy: ToyIndex, feature: u32) -> OutputKey {
        key(toy, feature, "Position")
    }

    fn toys() -> Vec<ToySpec> {
        let out = |key: OutputKey, max| OutputSpec {
            key,
            range: 0..=max,
        };
        vec![
            ToySpec {
                index: 0,
                name: "Edge".into(),
                outputs: vec![out(vib(0, 0), 20), out(vib(0, 1), 20)],
            },
            ToySpec {
                index: 1,
                name: "Stroker".into(),
                outputs: vec![out(pos(1, 0), 100)],
            },
            ToySpec {
                index: 2,
                name: "Combo".into(),
                outputs: vec![out(vib(2, 0), 20), out(pos(2, 1), 100)],
            },
        ]
    }

    const A: ClientId = 1;
    const B: ClientId = 2;

    fn mixer(mode: Mode) -> Mixer {
        let mut m = Mixer::new();
        m.set_toys(toys(), |_| None);
        m.connect(A, "a");
        m.connect(B, "b");
        for toy in 0..3 {
            m.set_mode(toy, mode);
        }
        m
    }

    fn change(key: OutputKey, value: i32) -> Vec<Change> {
        vec![Change { key, value }]
    }

    #[test]
    fn strongest_sends_the_highest_level() {
        let mut m = mixer(Mode::Strongest);
        assert_eq!(m.set_level(A, &vib(0, 0), 5), change(vib(0, 0), 5));
        assert_eq!(m.set_level(B, &vib(0, 0), 12), change(vib(0, 0), 12));
        assert_eq!(m.set_level(A, &vib(0, 0), 15), change(vib(0, 0), 15));
        assert_eq!(m.set_level(B, &vib(0, 0), 3), vec![]);
    }

    #[test]
    fn latest_sends_the_most_recent() {
        let mut m = mixer(Mode::Latest);
        assert_eq!(m.set_level(A, &vib(0, 0), 5), change(vib(0, 0), 5));
        assert_eq!(m.set_level(B, &vib(0, 0), 12), change(vib(0, 0), 12));
        assert_eq!(m.set_level(A, &vib(0, 0), 7), change(vib(0, 0), 7));
    }

    #[test]
    fn priority_follows_the_order_while_active() {
        let mut m = mixer(Mode::Priority);
        m.set_priority(vec!["b".into(), "a".into()]);
        assert_eq!(m.priority(), ["b", "a"]);
        assert_eq!(m.set_level(A, &vib(0, 0), 5), change(vib(0, 0), 5));
        assert_eq!(m.set_level(B, &vib(0, 0), 12), change(vib(0, 0), 12));
        assert_eq!(m.set_level(A, &vib(0, 0), 15), vec![]);
        assert_eq!(m.set_level(B, &vib(0, 0), 0), change(vib(0, 0), 15));
    }

    #[test]
    fn priority_ranks_unlisted_programs_by_connection_order() {
        let mut m = mixer(Mode::Priority);
        m.connect(3, "c");
        m.set_priority(vec!["c".into()]);
        m.set_level(B, &vib(0, 0), 5);
        assert_eq!(m.set_level(A, &vib(0, 0), 9), change(vib(0, 0), 9));
        assert_eq!(m.set_level(3, &vib(0, 0), 2), change(vib(0, 0), 2));
        assert_eq!(m.disconnect(3), change(vib(0, 0), 9));
    }

    #[test]
    fn changing_the_priority_order_remixes() {
        let mut m = mixer(Mode::Priority);
        m.set_level(A, &vib(0, 0), 5);
        m.set_level(B, &vib(0, 0), 12);
        assert_eq!(
            m.set_priority(vec!["b".into(), "a".into()]),
            change(vib(0, 0), 12)
        );
    }

    #[test]
    fn add_sums_and_caps_at_the_maximum() {
        let mut m = mixer(Mode::Add);
        assert_eq!(m.set_level(A, &vib(0, 0), 12), change(vib(0, 0), 12));
        assert_eq!(m.set_level(B, &vib(0, 0), 12), change(vib(0, 0), 20));
    }

    #[test]
    fn stop_drops_only_that_programs_level() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 5);
        m.set_level(B, &vib(0, 0), 12);
        assert_eq!(m.set_level(B, &vib(0, 0), 0), change(vib(0, 0), 5));
        assert_eq!(m.set_level(A, &vib(0, 0), 0), change(vib(0, 0), 0));
    }

    #[test]
    fn latest_falls_back_when_the_latest_program_stops() {
        let mut m = mixer(Mode::Latest);
        m.set_level(A, &vib(0, 0), 5);
        m.set_level(B, &vib(0, 0), 12);
        assert_eq!(m.set_level(B, &vib(0, 0), 0), change(vib(0, 0), 5));
    }

    #[test]
    fn disconnect_drops_every_level_of_that_program() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 9);
        m.set_level(A, &vib(0, 1), 9);
        m.set_level(B, &vib(0, 1), 4);
        let mut changes = m.disconnect(A);
        changes.sort_by(|x, y| x.key.cmp(&y.key));
        assert_eq!(
            changes,
            vec![
                Change {
                    key: vib(0, 0),
                    value: 0
                },
                Change {
                    key: vib(0, 1),
                    value: 4
                },
            ]
        );
    }

    #[test]
    fn features_are_mixed_independently() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 15);
        assert_eq!(m.set_level(B, &vib(0, 1), 3), change(vib(0, 1), 3));
    }

    #[test]
    fn position_keeps_zero_as_a_level() {
        let mut m = mixer(Mode::Latest);
        assert_eq!(m.set_level(A, &pos(1, 0), 50), change(pos(1, 0), 50));
        assert_eq!(m.set_level(B, &pos(1, 0), 0), change(pos(1, 0), 0));
        assert_eq!(m.set_level(A, &pos(1, 0), 70), change(pos(1, 0), 70));
    }

    #[test]
    fn position_holds_when_its_programs_leave() {
        let mut m = mixer(Mode::Latest);
        m.set_level(A, &pos(1, 0), 50);
        assert_eq!(m.disconnect(A), vec![]);
    }

    #[test]
    fn position_uses_latest_when_the_toy_mode_is_strongest() {
        let mut m = mixer(Mode::Strongest);
        assert_eq!(m.mode(2), Some(Mode::Strongest));
        m.set_level(A, &pos(2, 1), 80);
        assert_eq!(m.set_level(B, &pos(2, 1), 30), change(pos(2, 1), 30));
    }

    #[test]
    fn position_follows_priority_on_a_priority_toy() {
        let mut m = mixer(Mode::Priority);
        m.set_level(A, &pos(2, 1), 80);
        assert_eq!(m.set_level(B, &pos(2, 1), 30), vec![]);
    }

    #[test]
    fn all_position_toy_offers_two_modes() {
        let mut m = mixer(Mode::Latest);
        assert_eq!(m.modes_for(1), &[Mode::Latest, Mode::Priority]);
        assert_eq!(m.modes_for(0), &Mode::ALL);
        assert_eq!(m.modes_for(2), &Mode::ALL);
        assert_eq!(m.modes_for(9), &Mode::ALL);
        m.set_mode(1, Mode::Add);
        assert_eq!(m.mode(1), Some(Mode::Latest));
    }

    #[test]
    fn changing_mode_remixes() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(B, &vib(0, 0), 12);
        m.set_level(A, &vib(0, 0), 5);
        assert_eq!(m.set_mode(0, Mode::Latest), change(vib(0, 0), 5));
        assert_eq!(m.mode(0), Some(Mode::Latest));
    }

    #[test]
    fn mode_of_an_unknown_toy_is_none_and_setting_it_does_nothing() {
        let mut m = mixer(Mode::Latest);
        assert_eq!(m.set_mode(9, Mode::Add), vec![]);
        assert_eq!(m.mode(9), None);
    }

    #[test]
    fn same_name_clients_are_separate() {
        let mut m = mixer(Mode::Strongest);
        m.connect(3, "a");
        m.set_level(A, &vib(0, 0), 4);
        m.set_level(3, &vib(0, 0), 8);
        assert_eq!(m.disconnect(3), change(vib(0, 0), 4));
    }

    #[test]
    fn unchanged_mix_sends_nothing() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 5);
        assert_eq!(m.set_level(A, &vib(0, 0), 5), vec![]);
        assert_eq!(m.set_level(B, &vib(0, 0), 0), vec![]);
    }

    #[test]
    fn unknown_outputs_and_clients_are_ignored() {
        let mut m = mixer(Mode::Strongest);
        assert_eq!(m.set_level(A, &vib(9, 0), 5), vec![]);
        assert_eq!(m.set_level(A, &key(0, 0, "Rotate"), 5), vec![]);
        assert_eq!(m.set_level(99, &vib(0, 0), 5), vec![]);
        assert_eq!(m.disconnect(99), vec![]);
    }

    #[test]
    fn levels_are_clamped_into_the_range() {
        let mut m = mixer(Mode::Strongest);
        assert_eq!(m.set_level(A, &vib(0, 0), 50), change(vib(0, 0), 20));
    }

    #[test]
    fn reset_levels_forgets_levels_and_last_values() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 5);
        m.reset_levels();
        assert_eq!(m.set_level(B, &vib(0, 0), 3), change(vib(0, 0), 3));
        m.reset_levels();
        assert_eq!(m.set_level(B, &vib(0, 0), 3), change(vib(0, 0), 3));
    }

    #[test]
    fn set_toys_keeps_levels_of_remaining_outputs_and_takes_remembered_modes() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 5);
        m.set_level(A, &vib(2, 0), 5);
        let mut fewer = toys();
        fewer.remove(2);
        m.set_toys(fewer, |name| (name == "Stroker").then_some(Mode::Priority));
        assert_eq!(m.mode(0), Some(Mode::Strongest));
        assert_eq!(m.mode(1), Some(Mode::Priority));
        assert_eq!(m.mode(2), None);
        assert_eq!(m.set_level(B, &vib(0, 0), 3), vec![]);
        assert_eq!(m.set_level(B, &vib(2, 0), 3), vec![]);
    }

    #[test]
    fn new_toys_take_the_default_mode() {
        let mut m = Mixer::default();
        m.set_toys(toys(), |name| (name == "Stroker").then_some(Mode::Add));
        assert_eq!(m.mode(0), Some(Mode::Strongest));
        assert_eq!(m.mode(1), Some(Mode::Latest));
        assert_eq!(m.mode(2), Some(Mode::Strongest));
    }

    #[test]
    fn snapshot_shows_levels_as_fractions() {
        let mut m = mixer(Mode::Strongest);
        m.set_level(A, &vib(0, 0), 10);
        m.set_level(B, &vib(0, 1), 5);
        let toys = m.snapshot();
        assert_eq!(toys.len(), 3);
        let edge = &toys[0];
        assert_eq!((edge.index, edge.name.as_str()), (0, "Edge"));
        assert_eq!(edge.mode, Mode::Strongest);
        assert_eq!(edge.modes, &Mode::ALL);
        assert_eq!(edge.output, 0.5);
        assert_eq!(
            edge.programs,
            vec![
                ProgramLevel {
                    client: A,
                    name: "a".into(),
                    level: 0.5
                },
                ProgramLevel {
                    client: B,
                    name: "b".into(),
                    level: 0.25
                },
            ]
        );
    }

    #[test]
    fn snapshot_lists_only_programs_with_levels() {
        let mut m = mixer(Mode::Latest);
        m.set_level(A, &pos(1, 0), 25);
        let toys = m.snapshot();
        assert_eq!(toys[0].programs, vec![]);
        assert_eq!(toys[0].output, 0.0);
        assert_eq!(toys[1].programs.len(), 1);
        assert_eq!(toys[1].output, 0.25);
        assert_eq!(toys[1].modes, &[Mode::Latest, Mode::Priority]);
    }

    #[test]
    fn snapshot_of_a_toy_with_an_empty_range_is_zero() {
        let mut m = Mixer::new();
        m.set_toys(
            vec![ToySpec {
                index: 0,
                name: "Odd".into(),
                outputs: vec![OutputSpec {
                    key: vib(0, 0),
                    range: 0..=0,
                }],
            }],
            |_| None,
        );
        m.connect(A, "a");
        m.set_level(A, &vib(0, 0), 3);
        assert_eq!(m.snapshot()[0].programs[0].level, 0.0);
    }

    #[test]
    fn effective_priority_lists_unlisted_programs_in_connection_order() {
        let mut m = mixer(Mode::Priority);
        m.connect(3, "a");
        m.connect(4, "c");
        m.set_priority(vec!["c".into(), "gone".into()]);
        assert_eq!(m.effective_priority(), ["c", "gone", "a", "b"]);
    }

    #[test]
    fn moving_a_program_up_and_down_reorders_and_remixes() {
        let mut m = mixer(Mode::Priority);
        m.set_level(A, &vib(0, 0), 5);
        m.set_level(B, &vib(0, 0), 12);
        assert_eq!(m.move_priority("b", true), change(vib(0, 0), 12));
        assert_eq!(m.priority(), ["b", "a"]);
        assert_eq!(m.move_priority("b", true), vec![]);
        assert_eq!(m.move_priority("b", false), change(vib(0, 0), 5));
        assert_eq!(m.priority(), ["a", "b"]);
        assert_eq!(m.move_priority("b", false), vec![]);
        assert_eq!(m.move_priority("nobody", true), vec![]);
        assert_eq!(m.priority(), ["a", "b"]);
    }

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
