//! Mirror devices: the upstream server's toys, described as the server
//! library's "simulated" devices so each program connection can offer them.

use std::ops::RangeInclusive;
use std::sync::Arc;

pub use buttplug_core::message::OutputType;
use buttplug_core::util::range::RangeInclusive as StepRange;
use buttplug_server_device_config::{
    BaseDeviceIdentifier, DeviceConfigurationManager, ProtocolCommunicationSpecifier,
    RangeWithLimit, ServerDeviceDefinitionBuilder, ServerDeviceFeature, ServerDeviceFeatureOutput,
    ServerDeviceFeatureOutputPositionProperties, ServerDeviceFeatureOutputValueProperties,
    SimulatedDeviceConfigEntry, SimulatedSpecifier, UserDeviceIdentifier, load_protocol_configs,
};
use uuid::Uuid;

use crate::mixer::{OutputKey, OutputSpec, ToySpec};

/// A mirror device's address is this prefix and the upstream device index.
pub const MIRROR_PREFIX: &str = "mirror:";

/// An upstream toy, as much of it as is mirrored.
#[derive(Clone, Debug, PartialEq)]
pub struct ToyDescription {
    pub index: u32,
    pub name: String,
    pub features: Vec<FeatureDescription>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureDescription {
    pub index: u32,
    pub description: String,
    /// Each output type with its range in device steps.
    pub outputs: Vec<(OutputType, RangeInclusive<i32>)>,
}

impl ToyDescription {
    /// The toy as the mixer sees it.
    pub fn spec(&self) -> ToySpec {
        let outputs = self
            .features
            .iter()
            .flat_map(|f| {
                f.outputs.iter().map(|(t, range)| OutputSpec {
                    key: OutputKey {
                        toy: self.index,
                        feature: f.index,
                        output: t.to_string(),
                    },
                    range: range.clone(),
                })
            })
            .collect();
        ToySpec {
            index: self.index,
            name: self.name.clone(),
            outputs,
        }
    }
}

/// The upstream index of a mirror device's address.
pub fn upstream_index(address: &str) -> Option<u32> {
    address.strip_prefix(MIRROR_PREFIX)?.parse().ok()
}

/// A device configuration holding one simulated device per toy, with the
/// same names, feature indexes and step ranges. Features left with no
/// mirrored output are dropped.
pub fn build_mirror_config(toys: &[ToyDescription]) -> DeviceConfigurationManager {
    let mut builder =
        load_protocol_configs(&None, &None, false).expect("the built-in device config loads");
    let mut simulated = vec![];
    for toy in toys {
        let ident = format!("buttplug-mixer-{}", toy.index);
        builder.communication_specifier(
            "simulated",
            &[ProtocolCommunicationSpecifier::Simulated(
                SimulatedSpecifier::new(&ident),
            )],
        );
        let mut def = ServerDeviceDefinitionBuilder::new(&toy.name, &Uuid::new_v4());
        for feature in &toy.features {
            let outputs: Vec<ServerDeviceFeatureOutput> = feature
                .outputs
                .iter()
                .filter_map(|(t, range)| mirror_output(*t, range.clone()))
                .collect();
            if outputs.is_empty() {
                continue;
            }
            def.add_feature(&ServerDeviceFeature::new(
                feature.index,
                feature.description.clone(),
                Uuid::new_v4(),
                None,
                None,
                outputs.into(),
                Default::default(),
            ));
        }
        let base = def.finish();
        builder.base_device_definition(
            &BaseDeviceIdentifier::new_with_identifier("simulated", &ident),
            Arc::new(base.clone()),
        );
        // A user definition for the mirror's address pins its device index
        // to the upstream one, so programs see the same indexes.
        let address = format!("{MIRROR_PREFIX}{}", toy.index);
        let mut user = ServerDeviceDefinitionBuilder::from_base(&base, Uuid::new_v4(), true);
        user.index(toy.index).display_name(&Some(toy.name.clone()));
        builder
            .user_device_definition(
                &UserDeviceIdentifier::new(&address, "simulated", &Some(ident.clone())),
                &user.finish(),
            )
            .expect("the mirror's base definition is registered");
        simulated.push(SimulatedDeviceConfigEntry {
            identifier: ident,
            display_name: Some(toy.name.clone()),
            address,
        });
    }
    builder.add_simulated_devices(simulated);
    builder.finish().expect("the mirror device config is valid")
}

/// The library's own range type.
fn steps(range: &RangeInclusive<i32>) -> StepRange<i32> {
    StepRange::new(*range.start(), *range.end())
}

/// The server-side output for an upstream output. Linear outputs with a
/// duration are not mirrored: the observation stream drops the duration.
fn mirror_output(t: OutputType, range: RangeInclusive<i32>) -> Option<ServerDeviceFeatureOutput> {
    let value =
        ServerDeviceFeatureOutputValueProperties::new(RangeWithLimit::new(steps(&range)), false);
    Some(match t {
        OutputType::Vibrate => ServerDeviceFeatureOutput::Vibrate(value),
        OutputType::Rotate => ServerDeviceFeatureOutput::Rotate(value),
        OutputType::Oscillate => ServerDeviceFeatureOutput::Oscillate(value),
        OutputType::Constrict => ServerDeviceFeatureOutput::Constrict(value),
        OutputType::Temperature => ServerDeviceFeatureOutput::Temperature(value),
        OutputType::Led => ServerDeviceFeatureOutput::Led(value),
        OutputType::Spray => ServerDeviceFeatureOutput::Spray(value),
        OutputType::Position => {
            ServerDeviceFeatureOutput::Position(ServerDeviceFeatureOutputPositionProperties::new(
                RangeWithLimit::new(steps(&range)),
                false,
                false,
            ))
        }
        OutputType::HwPositionWithDuration => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge() -> ToyDescription {
        ToyDescription {
            index: 3,
            name: "Edge".into(),
            features: vec![
                FeatureDescription {
                    index: 0,
                    description: "Motor".into(),
                    outputs: vec![(OutputType::Vibrate, 0..=20)],
                },
                FeatureDescription {
                    index: 2,
                    description: "Stroke".into(),
                    outputs: vec![(OutputType::Position, 0..=100)],
                },
            ],
        }
    }

    fn definition(
        dcm: &DeviceConfigurationManager,
        index: u32,
    ) -> buttplug_server_device_config::ServerDeviceDefinition {
        let ident = UserDeviceIdentifier::new(
            &format!("{MIRROR_PREFIX}{index}"),
            "simulated",
            &Some(format!("buttplug-mixer-{index}")),
        );
        dcm.device_definition(&ident).expect("mirror definition")
    }

    #[test]
    fn mirror_keeps_names_feature_indexes_and_ranges() {
        let dcm = build_mirror_config(&[edge()]);
        let def = definition(&dcm, 3);
        assert_eq!(def.name(), "Edge");
        assert_eq!(def.index(), 3, "programs see the upstream index");
        let features: Vec<u32> = def.features().keys().copied().collect();
        assert_eq!(features, [0, 2]);
        let motor = def.features()[&0].as_device_feature().unwrap();
        assert_eq!(motor.description(), "Motor");
        let limit = motor
            .get_output_limits(OutputType::Vibrate)
            .unwrap()
            .step_limit();
        assert_eq!((limit.start(), limit.end()), (0, 20));
        let stroke = def.features()[&2].as_device_feature().unwrap();
        assert!(stroke.get_output(OutputType::Position).is_some());
        let addresses: Vec<String> = dcm
            .simulated_devices()
            .iter()
            .map(|d| d.address().clone())
            .collect();
        assert_eq!(addresses, ["mirror:3"]);
    }

    #[test]
    fn every_value_output_type_is_mirrored() {
        let types = [
            OutputType::Vibrate,
            OutputType::Rotate,
            OutputType::Oscillate,
            OutputType::Constrict,
            OutputType::Temperature,
            OutputType::Led,
            OutputType::Spray,
            OutputType::Position,
        ];
        for t in types {
            assert!(mirror_output(t, 0..=10).is_some(), "{t}");
        }
    }

    #[test]
    fn linear_outputs_are_not_mirrored() {
        assert!(mirror_output(OutputType::HwPositionWithDuration, 0..=100).is_none());
        let toy = ToyDescription {
            index: 0,
            name: "Linear".into(),
            features: vec![FeatureDescription {
                index: 0,
                description: "Stroke".into(),
                outputs: vec![(OutputType::HwPositionWithDuration, 0..=100)],
            }],
        };
        let dcm = build_mirror_config(&[toy]);
        assert!(definition(&dcm, 0).features().is_empty());
    }

    #[test]
    fn empty_mirror_config_has_no_devices() {
        assert!(build_mirror_config(&[]).simulated_devices().is_empty());
    }

    #[test]
    fn upstream_index_parses_only_mirror_addresses() {
        assert_eq!(upstream_index("mirror:3"), Some(3));
        assert_eq!(upstream_index("mirror:x"), None);
        assert_eq!(upstream_index("other:3"), None);
    }

    #[test]
    fn spec_lists_each_output_with_its_range() {
        let spec = edge().spec();
        assert_eq!(spec.index, 3);
        assert_eq!(spec.name, "Edge");
        assert_eq!(
            spec.outputs,
            vec![
                OutputSpec {
                    key: OutputKey {
                        toy: 3,
                        feature: 0,
                        output: "Vibrate".into()
                    },
                    range: 0..=20
                },
                OutputSpec {
                    key: OutputKey {
                        toy: 3,
                        feature: 2,
                        output: "Position".into()
                    },
                    range: 0..=100
                },
            ]
        );
    }
}
