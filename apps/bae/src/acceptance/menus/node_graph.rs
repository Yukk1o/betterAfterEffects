use super::*;

fn open_graph(h: &mut Ui) {
    assert!(h.state_mut().menu("shell.window.node_graph"));
    settle(h);
    // The compact toolbar shows only the template icon. Exercise the full labels.
    h.state_mut().workspace.focus_panel("node_graph");
    h.state_mut()
        .dispatch(Invocation::new(bae_ui::action::ids::MAXIMIZE_FRAME));
    settle(h);
}

fn click(h: &mut Ui, label: &str) {
    let rect = find_text(h, label).unwrap_or_else(|| panic!("missing {label}"));
    click_at(h, rect.center());
    settle(h);
}

#[test]
fn node_graph_updates_the_selected_effect_in_place() {
    use bae_model::effect::{STATE_ATTR, image_graph};
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let layer = h.state().layers()[0].clone();
    open_graph(&mut h);
    click(&mut h, "Add to Layer");
    let effects = bae_motion::effect::effects_of(h.state().stage(), &layer);
    assert_eq!(effects.len(), 1);
    click(&mut h, "Three-node Gradient");
    click(&mut h, "Invert input");
    click(&mut h, "Update Effect");
    assert_eq!(
        bae_motion::effect::effects_of(h.state().stage(), &layer),
        effects
    );
    assert_eq!(
        h.state()
            .stage()
            .prim(&effects[0])
            .unwrap()
            .value(STATE_ATTR),
        Some(&bae_model::Value::Bytes(
            image_graph::INVERT.to_vec().into()
        ))
    );
    click(&mut h, "Image Invert");
    click(&mut h, "Gradient template");
    click(&mut h, "Load from Layer");
    assert!(find_text(&h, "Image Invert").is_some());
}

#[test]
fn node_graph_opens_the_native_panel() {
    let mut h = gui();
    open_graph(&mut h);
    click(&mut h, "Three-node Gradient");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("测试.baegraph");
    let mut doc: serde_json::Value =
        serde_json::from_slice(bae_motion::node_graph::EXAMPLE).unwrap();
    doc["english_name"] = serde_json::json!("Opened from disk");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    h.state_mut()
        .app
        .insert_resource(bae_ui::files::SharedFilePicker::new(PickOnce(
            std::sync::Mutex::new(vec![path]),
        )));
    click(&mut h, "Open Graph...");
    assert!(find_text(&h, "Opened from disk").is_some());
    assert!(h.state().doc.undo_state().0.is_none());
    assert!(h.state_mut().menu("shell.window.node_graph"));
    settle(&mut h);
    assert!(find_text(&h, "Opened from disk").is_none());
}
