# Geometry (`pulsar.geometry`)

Block out and build levels inside the level editor: rooms, walls, floors, stairs and openings. A shape stays editable, and is drawn and collided as the mesh made from it.

## Getting started

1. Open your project in the Pulsar editor.
2. In the level editor's Create menu, add **Geometry block** or **Geometry stairs**, or another geometry shape.
3. Switch to the **Geometry** tool mode to reshape and texture it.

## What you need

- [Pulsar-Native](https://github.com/Far-Beyond-Pulsar/Pulsar-Native). The plugin comes with its source (`plugins/vendor/geometry`), so there is nothing else to download. It is on by default. To turn it off for a project, add `"pulsar.geometry" = false` under `[plugins]` in the project's `Pulsar.toml`.
- The meshes plugin.
- Optional: the physics plugin for collision, and the splines plugin.

## For developers

Pulsar-Native vendors this repository as a git submodule at `plugins/vendor/geometry`. It builds only inside a Pulsar-Native checkout.

| Crate | What it holds |
|---|---|
| `geometry_kernel` (`kernel/`) | The shape and its operations. No engine dependency |
| `geometry_api` (`api/`) | Material slots, the blockout colours and the hotspot sheet file |
| `geometry_component` (`component/`) | `GeometryComponent`: the saved values, and the mesh and collider built from them |
| `geometry_editor` (`editor/`) | The Geometry tool mode, its panel, the hotspot editor and the assistant tools |
| `geometry_plugin` (this directory) | The plugin's root crate, the one place it registers what it contributes |
