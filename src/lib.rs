//! Geometry (`pulsar.geometry`): the plugin's root crate, the one place the
//! plugin registers everything it contributes.
//!
//! `geometry_kernel` holds the shape and its operations, `geometry_api` what
//! the saved values mean, `geometry_component` the component and what it
//! builds, and `geometry_editor` the tool mode. None registers anything; this
//! file and the two modules below are the whole list of what the plugin
//! brings.

pulsar_plugins::installed!("pulsar-plugin.toml", build);

pub use geometry_component;
#[cfg(feature = "editor")]
pub use geometry_editor;

pub mod runtime;

#[cfg(feature = "editor")]
pub mod editor;

/// Everything the plugin registers (runtime always, editor with the `editor`
/// feature), through the builder the kernel hands the plugin's root.
pub fn build(p: &mut pulsar_plugins::PluginBuilder) {
    #[cfg(feature = "editor")]
    p.add(pulsar_plugins::PluginIcon {
        origin: p.origin(),
        format: pulsar_plugins::IconFormat::Png,
        bytes: include_bytes!("../icon.png"),
    });
    runtime::build(p);
    #[cfg(feature = "editor")]
    editor::build(p);
}

#[cfg(feature = "dll")]
plugin_editor_api::export_library_plugin!();
