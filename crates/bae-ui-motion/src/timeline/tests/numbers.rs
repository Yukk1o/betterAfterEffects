//! How values are written and dragged (AE 26.2.1).

use super::*;
use crate::actions::ids;

/// What the row of `attr` writes, from the left, and where. Its layer is selected.
fn row(h: &mut H, tl: &mut TimelinePanel, attr: &str) -> Vec<(String, Rect)> {
    let params = json!({"what": attr, "add": false});
    h.action(tl, Invocation::with_params(ids::REVEAL, params));
    h.painted_text = Some(Vec::new());
    for _ in 0..3 {
        h.frame(tl, vec![], Modifiers::NONE);
    }
    let all = h.painted_text.take().unwrap();
    let name = crate::common::attr_label(None, attr, false);
    let y = all.iter().find(|t| t.0 == name).unwrap().1.center().y;
    let left = all.iter().find(|t| t.0 == name).unwrap().1.right();
    let mut found = all;
    found.retain(|(_, r)| (r.center().y - y).abs() < 5.0 && r.left() > left && r.left() < 700.0);
    found.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    found
}

fn text(row: &[(String, Rect)]) -> String {
    row.iter().map(|t| t.0.as_str()).collect()
}

fn set(h: &mut H, attr: &str, value: Json) {
    let layer = h.layer.clone();
    h.run(
        "attr.set",
        json!({"path": layer, "attr": attr, "value": value}),
    );
}

#[test]
fn an_angle_has_one_sign() {
    let mut h = H::new();
    h.session().lock().selected_layers = vec![h.layer.clone()];
    let mut tl = TimelinePanel::default();
    for (angle, shown) in [
        (0.0, "0x+0.0°"),
        (-30.0, "0x-30.0°"),
        (400.5, "1x+40.5°"),
        (-400.5, "-1x-40.5°"),
        (-360.0, "-1x+0.0°"),
    ] {
        set(&mut h, ROT, json!({"type": "float", "value": angle}));
        assert_eq!(text(&row(&mut h, &mut tl, ROT)), shown);
        h.action(
            &mut tl,
            Invocation::with_params(ids::REVEAL, json!({"what": ROT, "add": false})),
        );
    }
}

#[test]
fn a_comma_stands_between_two_numbers_without_gaps() {
    let mut h = H::new();
    h.session().lock().selected_layers = vec![h.layer.clone()];
    let mut tl = TimelinePanel::default();
    let row = row(&mut h, &mut tl, POS);
    assert_eq!(text(&row), "320.0,180.0");
    let gaps: Vec<f32> = (row.windows(2))
        .map(|w| w[1].1.left() - w[0].1.right())
        .collect();
    assert!(gaps.iter().all(|g| (-0.5..=1.5).contains(g)), "{gaps:?}");
}

#[test]
fn a_point_dragged_is_one_ten_with_shift_and_a_tenth_with_command() {
    let mut h = H::new();
    h.session().lock().selected_layers = vec![h.layer.clone()];
    let mut tl = TimelinePanel::default();
    let at = row(&mut h, &mut tl, POS)[0].1.center();
    let mut dragged = |mods: Modifiers| {
        let r = h.drag(&mut tl, at, at + vec2(10.0, 0.0), mods);
        h.apply(&r);
        let v = query::sample_attr(&h.stage, &h.layer, POS, Time::ZERO).unwrap();
        h.undo();
        h.frame(&mut tl, vec![], Modifiers::NONE);
        v
    };
    assert_eq!(dragged(Modifiers::NONE), Value::Vec3([330.0, 180.0, 0.0]));
    assert_eq!(dragged(Modifiers::SHIFT), Value::Vec3([420.0, 180.0, 0.0]));
    assert_eq!(
        dragged(Modifiers::COMMAND),
        Value::Vec3([321.0, 180.0, 0.0])
    );
}
