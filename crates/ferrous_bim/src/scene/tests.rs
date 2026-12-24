use super::*;

fn scene_with(count: u64) -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    for id in 1..=count {
        scene
            .add_box_local(id, Vec3::new(id as f32, 0.0, 0.0), Vec3::splat(0.5), 0)
            .unwrap();
    }
    scene
}

#[test]
fn changing_one_element_marks_one_slot_and_leaves_others_clean() {
    let mut scene = scene_with(500);
    let batch = &mut scene.batches_mut()[0];
    let _ = batch.take_dirty_ranges();
    assert!(scene.set_element_transform(
        42,
        [42.0, 3.0, 0.0],
        Vec3::new(1.0, 2.0, 0.5),
        Quat::IDENTITY,
    ));
    let ranges = scene.batches_mut()[0].take_dirty_ranges();
    assert_eq!(ranges, vec![(41, 1)]);
    assert_eq!(scene.element(42).unwrap().batch_slot, 41);
}

#[test]
fn remove_swap_keeps_remaining_elements_addressable() {
    let mut scene = scene_with(5);
    assert!(scene.remove_element(2));
    assert_eq!(scene.element_count(), 4);
    assert!(scene.element(2).is_none());
    assert!(scene.element(5).is_some());
    let slot = scene.element(5).unwrap().batch_slot as usize;
    let instance = &scene.batches_mut()[0].instances[slot];
    assert_eq!(instance.ids[0], 5);
}

#[test]
fn large_world_coordinates_render_relative_to_local_origin() {
    let origin = LocalOrigin::new([500_000.0, 7_000_000.0, 0.0]);
    let mut scene = BimScene::new(origin);
    scene
        .add_box_world(
            7,
            [500_000.0, 7_000_000.0, 0.0],
            Vec3::new(1.0, 1.0, 1.0),
            0,
        )
        .unwrap();
    let instance = &scene.batches_mut()[0].instances[0];
    let translation = glam::Vec3::new(
        instance.model[3][0],
        instance.model[3][1],
        instance.model[3][2],
    );
    assert!(translation.length() < 1e-4, "translation={translation:?}");
}

#[test]
fn duplicate_ids_and_unknown_materials_are_rejected() {
    let mut scene = BimScene::new(LocalOrigin::default());
    scene.add_box_local(1, Vec3::ZERO, Vec3::ONE, 0).unwrap();
    assert_eq!(
        scene.add_box_local(1, Vec3::ZERO, Vec3::ONE, 0),
        Err(BimError::DuplicateId(1))
    );
    assert_eq!(
        scene.add_box_local(2, Vec3::ZERO, Vec3::ONE, 9),
        Err(BimError::UnknownMaterial(9))
    );
}

#[test]
fn alpha_modes_become_instance_flags_and_cutoff() {
    let mut scene = BimScene::new(LocalOrigin::default());
    let mask = scene.add_material(BimMaterial {
        alpha_mode: AlphaMode::Mask { cutoff: 0.4 },
        finish: Default::default(),
        ..Default::default()
    });
    let blend = scene.add_material(BimMaterial {
        alpha_mode: AlphaMode::Blend,
        finish: Default::default(),
        ..Default::default()
    });
    scene.add_box_local(1, Vec3::ZERO, Vec3::ONE, mask).unwrap();
    scene
        .add_box_local(2, Vec3::ZERO, Vec3::ONE, blend)
        .unwrap();
    let instances = &scene.batches_mut()[0].instances;
    assert_eq!(instances[0].ids[2] & FLAG_ALPHA_MASK, FLAG_ALPHA_MASK);
    assert!((instances[0].params[3] - 0.4).abs() < 1e-6);
    assert_eq!(instances[1].ids[2] & FLAG_BLEND, FLAG_BLEND);
}
