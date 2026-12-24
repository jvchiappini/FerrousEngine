// Section planes for every pass that shades surfaces. Uses the `camera`
// uniform of the shader it is joined to; flag 8 keeps an element whole.

fn is_clipped(world_pos: vec3<f32>, flags: u32) -> bool {
    if ((flags & 8u) != 0u) {
        return false;
    }
    let clip_count = u32(camera.params.w);
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        if (i >= clip_count) {
            break;
        }
        let plane = camera.clip_planes[i];
        if (dot(plane.xyz, world_pos) - plane.w > 0.0) {
            return true;
        }
    }
    return false;
}
