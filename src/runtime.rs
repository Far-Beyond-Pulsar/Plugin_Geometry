//! What the geometry plugin registers for a game (and the editor).

use engine_backend::scene::class_spec::ActorTable;
use engine_backend::scene::{ClassSpec, ComponentsBuilder};
use geometry_component::{GeometryComponent, streaming_reach};

pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    // The component, whose construct builds the drawn mesh and the collider,
    // and how far from its object the shape reaches for level streaming.
    p.components().class::<GeometryComponent>(ClassSpec {
        actor: Some(ActorTable::of_world::<GeometryComponent>()),
        streams: Some(streaming_reach),
        ..ClassSpec::default()
    });
}

#[cfg(test)]
mod tests {
    /// Every registration of the plugin names this root, so it resolves to
    /// the plugin's id.
    #[test]
    fn every_registration_resolves_to_the_plugin() {
        let ours: Vec<_> = pulsar_plugins::contributions()
            .into_iter()
            .filter(|summary| summary.origin == pulsar_plugins::origin!())
            .collect();
        assert!(
            ours.iter()
                .any(|summary| summary.category == "component.class")
        );
        for summary in &ours {
            assert_eq!(
                pulsar_plugins::plugin_of(summary.origin).map(|plugin| plugin.id.as_str()),
                Some("pulsar.geometry"),
                "{summary:?}"
            );
        }
    }
}
