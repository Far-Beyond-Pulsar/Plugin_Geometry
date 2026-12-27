# Geometry (`pulsar.geometry`)

Level geometry for Pulsar-Native: rooms, walls, floors, stairs and openings built in the level editor, saved as an
editable shape and drawn and collided as the mesh made from it.

| Crate | What it holds |
|---|---|
| `geometry_kernel` (`kernel/`) | The shape and its operations. No engine dependency |
| `geometry_api` (`api/`) | Material slots, the blockout colours and the hotspot sheet file |
| `geometry_component` (`component/`) | `GeometryComponent`: the saved values, and the mesh and collider built from them |
| `geometry_editor` (`editor/`) | The Geometry tool mode, its panel, the hotspot editor and the assistant tools |
| `geometry_plugin` (this directory) | The plugin's root crate, the one place it registers what it contributes |

The repository builds only inside a Pulsar-Native checkout, where it is at `plugins/vendor/geometry`.
