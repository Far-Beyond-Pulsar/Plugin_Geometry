//! The tools' descriptions name what they accept, and what they accept parses.

use std::collections::BTreeSet;

use geometry_kernel::{FaceId, Opening, Operation, VertexId};
use serde_json::{Value, json};
use tool_registry::{PluginToolRegistry, ToolRegistry};

use super::*;

fn description(tool: &str, argument: &str) -> String {
    let mut registry = ToolRegistry::new();
    registry.merge_plugin(&PluginToolRegistry::from_namespace(AI_TOOL_NAMESPACE));
    let definition = registry
        .definitions()
        .into_iter()
        .find(|d| d.name == tool)
        .unwrap_or_else(|| panic!("no tool {tool}"));
    definition.parameters_schema["properties"][argument]["description"]
        .as_str()
        .unwrap_or_else(|| panic!("no description of {argument}"))
        .to_string()
}

/// One of every operation.
fn operations() -> Vec<Operation> {
    let faces = vec![FaceId(0)];
    let vertices = vec![VertexId(0)];
    let edge = (VertexId(0), VertexId(1));
    let edges = vec![edge];
    let offset = [0.0; 3];
    vec![
        Operation::MoveVertices {
            vertices: vertices.clone(),
            offset,
        },
        Operation::MoveEdges {
            edges: edges.clone(),
            offset,
        },
        Operation::MoveFaces {
            faces: faces.clone(),
            offset,
        },
        Operation::ExtrudeFaces {
            faces: faces.clone(),
            offset,
        },
        Operation::ExtrudeEdges {
            edges: edges.clone(),
            offset,
        },
        Operation::DeleteFaces {
            faces: faces.clone(),
        },
        Operation::Hollow { thickness: 0.2 },
        Operation::Opening(Opening {
            corner: offset,
            across: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            depth: 1.0,
        }),
        Operation::SetMaterial {
            faces: faces.clone(),
            material: 0,
        },
        Operation::SetEdges {
            edges: edges.clone(),
            hard: None,
        },
        Operation::Transform {
            vertices: vertices.clone(),
            pivot: offset,
            scale: [1.0; 3],
            rotation: offset,
            offset,
        },
        Operation::PushFaces {
            faces: faces.clone(),
            distance: 1.0,
        },
        Operation::SplitEdge { edge, at: 0.5 },
        Operation::Connect {
            a: VertexId(0),
            b: VertexId(1),
        },
        Operation::Cut {
            from: (edge, 0.5),
            to: (edge, 0.5),
        },
        Operation::InsertLoop { edge, at: 0.5 },
        Operation::Inset {
            faces: faces.clone(),
            distance: 0.1,
        },
        Operation::Bridge {
            a: FaceId(0),
            b: FaceId(1),
        },
        Operation::Merge {
            vertices: vertices.clone(),
        },
        Operation::DissolveEdges {
            edges: edges.clone(),
        },
        Operation::DissolveVertices {
            vertices: vertices.clone(),
        },
        Operation::FillHole {
            edges: edges.clone(),
        },
        Operation::Clip {
            point: offset,
            normal: [0.0, 1.0, 0.0],
            cap: true,
        },
        Operation::Mirror {
            axis: 0,
            pivot: 0.0,
        },
        Operation::Flip {
            faces: faces.clone(),
        },
        Operation::Bevel { edges, width: 0.1 },
        Operation::Thicken { distance: 0.1 },
        Operation::SoftMove {
            vertices,
            offset,
            radius: 1.0,
        },
        Operation::SplitToQuads { faces },
    ]
}

#[test]
fn every_operation_is_described_with_its_fields() {
    // The names the enum accepts, as its own refusal lists them.
    let refusal = serde_json::from_value::<Operation>(json!({ "no_such_operation": {} }))
        .unwrap_err()
        .to_string();
    let known: BTreeSet<&str> = refusal
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| *name != "no_such_operation")
        .collect();
    let text = description("level_editor_edit_geometry", "operation");
    let mut seen = BTreeSet::new();
    for operation in operations() {
        let Value::Object(value) = serde_json::to_value(operation).unwrap() else {
            panic!("an operation is an object");
        };
        let (name, fields) = value.into_iter().next().unwrap();
        let start = text
            .find(&format!("{name}{{"))
            .unwrap_or_else(|| panic!("{name} is not described"));
        let listed = &text[start..start + text[start..].find('}').unwrap()];
        for field in fields.as_object().unwrap().keys() {
            assert!(listed.contains(field.as_str()), "{name} lacks {field}");
        }
        seen.insert(name);
    }
    assert_eq!(
        seen.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        known,
        "add the operation here and to the tool's description"
    );
}

#[test]
fn the_examples_of_operations_parse() {
    let text = description("level_editor_edit_geometry", "operation");
    for example in [
        r#"{"move_faces":{"faces":[1],"offset":[0,1,0]}}"#,
        r#"{"hollow":{"thickness":0.2}}"#,
        r#"{"opening":{"corner":[-0.5,0,1],"across":[1,0,0],"up":[0,2,0],"depth":1}}"#,
    ] {
        assert!(text.contains(example), "{example}");
        serde_json::from_str::<Operation>(example).unwrap();
    }
}

#[test]
fn every_texture_command_is_described_and_found() {
    let text = description("level_editor_dress_geometry", "action");
    for command in dress::TEXTURE {
        let id = commands::entry_for(command).expect("in the table").id;
        assert!(text.contains(id), "{id}");
        assert_eq!(texture_command(id).unwrap(), command);
    }
    assert!(texture_command("hollow").is_err());
}

#[test]
fn dress_actions_parse() {
    for action in [
        json!({ "material": 3 }),
        json!({ "material": "materials/Brick.mat" }),
        json!({ "replace_material": { "from": 1, "to": 2 } }),
        json!({ "texture": "fit" }),
        json!({ "alignment": { "from": { "id": "a", "face": 2 } } }),
        json!({ "alignment": {
            "u_axis": [1, 0, 0], "v_axis": [0, 1, 0], "scale": [1, 1], "offset": [0, 0]
        } }),
        json!({ "hotspot": {} }),
        json!({ "refit": {} }),
    ] {
        serde_json::from_value::<Dress>(action.clone()).unwrap_or_else(|e| panic!("{action}: {e}"));
    }
    assert_eq!(
        slot_name(&MaterialRef::Blockout(4)),
        MaterialEntry::blockout(4).material
    );
}

#[test]
fn a_material_folder_and_a_material_file_are_materials() {
    use engine_fs::virtual_fs;

    let project =
        std::env::temp_dir().join(format!("pulsar-geometry-materials-{}", std::process::id()));
    let _ = virtual_fs::delete_path(&project);
    let write = |path: &str| {
        let full = project.join(path);
        virtual_fs::create_dir_all(full.parent().unwrap()).unwrap();
        virtual_fs::write_file_atomically(&full, b"{}").unwrap();
    };
    write(&format!("materials/Gold.material/{SHADER_GRAPH_FILE}"));
    write("materials/Brick.mat");
    write("materials/Empty.material/notes.txt");
    write("materials/Folder.png/notes.txt");

    for path in ["materials/Gold.material", "materials/Brick.mat"] {
        let entry = project_material(&project, path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(entry.material, path);
    }
    for path in [
        "materials/Empty.material",
        "materials/Folder.png",
        "materials/Gone.material",
        "../Gold.material",
    ] {
        assert!(project_material(&project, path).is_err(), "{path}");
    }

    virtual_fs::delete_path(&project).unwrap();
}
