use crate::{ImportedScene, validate_local_transform};

// Селекторы коллизий могут обходить предков до самого корня. Проверяем
// сразу весь лес, в том числе узлы за пределами выбранной сцены.
pub(super) fn validate(scene: &ImportedScene) -> Result<(), String> {
    let nodes = scene.nodes();
    if scene
        .default_scene()
        .is_some_and(|id| id.get() >= scene.scenes().len())
    {
        return Err("invalid default scene".into());
    }
    let mut child = vec![false; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        validate_local_transform(index, node.local_transform()).map_err(|e| e.to_string())?;
        if node
            .camera()
            .is_some_and(|id| id.get() >= scene.cameras().len())
            || node
                .directional_light()
                .is_some_and(|id| id.get() >= scene.directional_lights().len())
        {
            return Err(format!("invalid camera or light at node {index}"));
        }
        for reference in node.children() {
            let id = reference.get();
            let slot = child
                .get_mut(id)
                .ok_or_else(|| format!("invalid child {id} at node {index}"))?;
            if std::mem::replace(slot, true) {
                return Err(format!("repeated child {id} at node {index}"));
            }
        }
    }

    // Один родитель на узел позволяет проверить циклы без рекурсии.
    let mut pending = Vec::new();
    pending
        .try_reserve_exact(nodes.len())
        .map_err(|e| e.to_string())?;
    pending.extend((0..nodes.len()).filter(|&i| !child[i]));
    let mut visited = 0;
    while let Some(index) = pending.pop() {
        visited += 1;
        pending.extend(nodes[index].children().iter().map(|id| id.get()));
    }
    if visited != nodes.len() {
        return Err("cycle in static scene hierarchy".into());
    }
    // Один корень может входить в несколько разных сцен.
    for (index, root_scene) in scene.scenes().iter().enumerate() {
        for root in root_scene.roots() {
            let id = root.get();
            if child.get(id) != Some(&false) {
                return Err(format!("invalid or repeated root {id} in scene {index}"));
            }
            child[id] = true;
        }
        for root in root_scene.roots() {
            child[root.get()] = false;
        }
    }
    Ok(())
}
