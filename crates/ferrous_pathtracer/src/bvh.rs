//! Bounding tree in visiting order. A node stores where to jump on a miss, so
//! the shader walks it without a stack.

use glam::Vec3;

use crate::scene::Prim;

/// Two texels per node: `(lo, next on a miss)` and `(hi, shape or -1)`.
pub(crate) fn build(prims: &[Prim]) -> Vec<[f32; 4]> {
    let mut order: Vec<usize> = (0..prims.len()).collect();
    let mut out = Vec::with_capacity(prims.len() * 4);
    if !order.is_empty() {
        node(prims, &mut order, &mut out);
    }
    out
}

fn bounds(prims: &[Prim], ids: &[usize]) -> (Vec3, Vec3) {
    ids.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), &i| (lo.min(prims[i].lo), hi.max(prims[i].hi)))
}

fn area(lo: Vec3, hi: Vec3) -> f32 {
    let e = hi - lo;
    e.x * e.y + e.y * e.z + e.z * e.x
}

fn node(prims: &[Prim], ids: &mut [usize], out: &mut Vec<[f32; 4]>) {
    let (lo, hi) = bounds(prims, ids);
    let at = out.len();
    out.push(lo.extend(0.0).to_array());
    out.push(hi.extend(if ids.len() == 1 { ids[0] as f32 } else { -1.0 }).to_array());
    if ids.len() > 1 {
        let cut = split(prims, ids);
        let (a, b) = ids.split_at_mut(cut);
        node(prims, a, out);
        node(prims, b, out);
    }
    out[at][3] = (out.len() / 2) as f32;
}

/// Sorts along the axis with the cheapest cut (surface area heuristic).
fn split(prims: &[Prim], ids: &mut [usize]) -> usize {
    let by = |axis: usize| move |a: &usize, b: &usize| (prims[*a].lo + prims[*a].hi)[axis].total_cmp(&(prims[*b].lo + prims[*b].hi)[axis]);
    let mut best = (f32::INFINITY, 0, ids.len() / 2);
    for axis in 0..3 {
        ids.sort_by(by(axis));
        let mut right = vec![0.0; ids.len()];
        let mut acc = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in (1..ids.len()).rev() {
            acc = (acc.0.min(prims[ids[i]].lo), acc.1.max(prims[ids[i]].hi));
            right[i] = area(acc.0, acc.1) * (ids.len() - i) as f32;
        }
        acc = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in 1..ids.len() {
            acc = (acc.0.min(prims[ids[i - 1]].lo), acc.1.max(prims[ids[i - 1]].hi));
            let cost = area(acc.0, acc.1) * i as f32 + right[i];
            if cost < best.0 {
                best = (cost, axis, i);
            }
        }
    }
    ids.sort_by(by(best.1));
    best.2
}

#[cfg(test)]
mod tests {
    use crate::{Layers, Material, PathScene};
    use glam::{vec3, Vec3};

    #[test]
    fn every_shape_is_reached_once_and_jumps_go_forward() {
        let mut scene = PathScene::new();
        for i in 0..37 {
            let p = vec3((i % 7) as f32, (i % 5) as f32, i as f32 * 0.1);
            scene.block(p, p + 0.5, 0.01, Material::Pan);
        }
        let packed = scene.pack(Layers::ALL);
        let count = packed.node_count as usize;
        assert_eq!(count, 37 * 2 - 1);
        let mut seen = [0; 37];
        for n in 0..count {
            let (lo, hi) = (packed.texels[n * 2], packed.texels[n * 2 + 1]);
            assert!(lo[3] as usize > n && lo[3] as usize <= count);
            if hi[3] >= 0.0 {
                seen[hi[3] as usize] += 1;
                assert_eq!(lo[3] as usize, n + 1);
            }
        }
        assert!(seen.iter().all(|&s| s == 1));
    }

    #[test]
    fn hidden_layers_leave_no_trace() {
        let mut scene = PathScene::new();
        scene.on_layer(3).block(Vec3::ZERO, Vec3::ONE, 0.01, Material::Pan);
        scene.on_layer(5).wire(Vec3::ZERO, Vec3::ONE, 0.01);
        let nodes = |layers| scene.pack(layers).node_count;
        assert_eq!(nodes(Layers::ALL), 3);
        assert_eq!(nodes(Layers::ALL.with(3, false)), 1);
        assert_eq!(nodes(Layers(0)), 0);
        assert_eq!(nodes(Layers(0).with(5, true)), 1);
    }

    #[test]
    fn an_empty_scene_has_no_nodes() {
        assert_eq!(PathScene::new().pack(Layers::ALL).node_count, 0);
    }
}
