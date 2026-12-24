//! General swept-circle (tube) mesh along a 3D polyline.
//!
//! Interior vertices are rounded with a fillet arc of `bend_radius`; the
//! circular cross-section is carried by rotation-minimizing (parallel
//! transport) frames so there is no twist, and body rings share vertices
//! around the circumference so there is no seam. Optional flat caps close
//! both ends. The generator is pure CPU/glam and shared by the renderer
//! primitive and the BIM mesh layer.

use glam::Vec3;

/// One tube vertex in local metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// Indexed triangle mesh produced by [`tube`].
#[derive(Debug, Clone, Default)]
pub struct SweepMesh {
    pub vertices: Vec<SweepVertex>,
    pub indices: Vec<u32>,
}

/// Configurable tube sweep parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TubeParams {
    /// Tube radius in metres.
    pub radius: f32,
    /// Fillet radius at each interior polyline vertex (clamped to fit).
    pub bend_radius: f32,
    /// Vertices around the circular cross-section.
    pub radial_segments: u32,
    /// Segments per rounded bend.
    pub bend_segments: u32,
    /// Adds flat caps at both open ends.
    pub caps: bool,
}

impl Default for TubeParams {
    fn default() -> Self {
        Self {
            radius: 0.05,
            bend_radius: 0.15,
            radial_segments: 32,
            bend_segments: 8,
            caps: true,
        }
    }
}

struct Corner {
    p_in: Vec3,
    center: Vec3,
    axis: Vec3,
    phi: f32,
    dir_in: Vec3,
}

struct Frame {
    pos: Vec3,
    tangent: Vec3,
    normal: Vec3,
    binormal: Vec3,
    arc: f32,
}

fn rotate_around(v: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    let c = angle.cos();
    let s = angle.sin();
    v * c + axis.cross(v) * s + axis * axis.dot(v) * (1.0 - c)
}

fn initial_normal(tangent: Vec3) -> Vec3 {
    let reference = if tangent.y.abs() < 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    (reference - tangent * reference.dot(tangent)).normalize_or_zero()
}

fn sanitize_points(points: &[Vec3]) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::with_capacity(points.len());
    for &p in points {
        if p.is_finite() && out.last().map(|q| q.distance(p) > 1e-5).unwrap_or(true) {
            out.push(p);
        }
    }
    out
}

fn make_corner(prev: Vec3, cur: Vec3, next: Vec3, bend_radius: f32) -> Option<Corner> {
    if bend_radius <= 1e-6 {
        return None;
    }
    let d0 = (cur - prev).normalize_or_zero();
    let d1 = (next - cur).normalize_or_zero();
    let len_prev = cur.distance(prev);
    let len_next = next.distance(cur);
    if d0.length_squared() < 0.5 || d1.length_squared() < 0.5 {
        return None;
    }
    let cross = d0.cross(d1);
    let sin_phi = cross.length();
    let cos_phi = d0.dot(d1).clamp(-1.0, 1.0);
    let phi = sin_phi.atan2(cos_phi);
    if !(1e-4..=std::f32::consts::PI - 1e-3).contains(&phi) {
        return None;
    }
    let tan_half = (phi * 0.5).tan();
    let t = (bend_radius * tan_half)
        .min(0.45 * len_prev)
        .min(0.45 * len_next);
    if t < 1e-6 {
        return None;
    }
    let radius_eff = t / tan_half;
    let axis = cross / sin_phi;
    let bisector = (-d0 + d1).normalize_or_zero();
    let center = cur + bisector * (radius_eff / (phi * 0.5).cos());
    Some(Corner {
        p_in: cur - d0 * t,
        center,
        axis,
        phi,
        dir_in: d0,
    })
}

fn push_raw(raw: &mut Vec<(Vec3, Vec3)>, pos: Vec3, tangent: Vec3) {
    if let Some(last) = raw.last_mut() {
        if last.0.distance(pos) < 1e-5 {
            last.1 = tangent;
            return;
        }
    }
    raw.push((pos, tangent));
}

fn build_raw_samples(pts: &[Vec3], params: &TubeParams) -> Vec<(Vec3, Vec3)> {
    let dirs: Vec<Vec3> = pts
        .windows(2)
        .map(|w| (w[1] - w[0]).normalize_or_zero())
        .collect();
    let corners: Vec<Option<Corner>> = (1..pts.len() - 1)
        .map(|i| make_corner(pts[i - 1], pts[i], pts[i + 1], params.bend_radius))
        .collect();
    let mut raw = vec![(pts[0], dirs[0])];
    let steps = params.bend_segments.max(1);
    for i in 1..pts.len() - 1 {
        if let Some(corner) = &corners[i - 1] {
            push_raw(&mut raw, corner.p_in, corner.dir_in);
            let v_in = corner.p_in - corner.center;
            for k in 1..=steps {
                let angle = corner.phi * k as f32 / steps as f32;
                let pos = corner.center + rotate_around(v_in, corner.axis, angle);
                let tangent = rotate_around(corner.dir_in, corner.axis, angle);
                push_raw(&mut raw, pos, tangent);
            }
        } else {
            push_raw(&mut raw, pts[i], dirs[i]);
        }
    }
    push_raw(&mut raw, pts[pts.len() - 1], dirs[dirs.len() - 1]);
    raw
}

fn build_frames(raw: &[(Vec3, Vec3)]) -> Vec<Frame> {
    let mut frames: Vec<Frame> = Vec::with_capacity(raw.len());
    let mut tangent = raw[0].1.normalize_or_zero();
    if tangent.length_squared() < 0.5 {
        tangent = Vec3::Z;
    }
    let mut normal = initial_normal(tangent);
    let mut arc = 0.0;
    for (i, &(pos, raw_tangent)) in raw.iter().enumerate() {
        let mut next_tangent = raw_tangent.normalize_or_zero();
        if next_tangent.length_squared() < 0.5 {
            next_tangent = tangent;
        }
        if i > 0 {
            arc += pos.distance(raw[i - 1].0);
            let cross = tangent.cross(next_tangent);
            let sin = cross.length();
            if sin > 1e-6 {
                let angle = sin.atan2(tangent.dot(next_tangent).clamp(-1.0, 1.0));
                normal = rotate_around(normal, cross / sin, angle);
            }
            normal = (normal - next_tangent * normal.dot(next_tangent)).normalize_or_zero();
            if normal.length_squared() < 0.5 {
                normal = initial_normal(next_tangent);
            }
        }
        let binormal = next_tangent.cross(normal);
        frames.push(Frame {
            pos,
            tangent: next_tangent,
            normal,
            binormal,
            arc,
        });
        tangent = next_tangent;
    }
    frames
}

fn radial_dir(frame: &Frame, theta: f32) -> Vec3 {
    frame.normal * theta.cos() + frame.binormal * theta.sin()
}

fn push_body(vertices: &mut Vec<SweepVertex>, frames: &[Frame], radius: f32, radial: u32) {
    for frame in frames {
        for s in 0..radial {
            let theta = std::f32::consts::TAU * s as f32 / radial as f32;
            let dir = radial_dir(frame, theta);
            vertices.push(SweepVertex {
                position: (frame.pos + dir * radius).to_array(),
                normal: dir.to_array(),
                uv: [s as f32 / radial as f32, frame.arc],
            });
        }
    }
}

fn push_cap(
    vertices: &mut Vec<SweepVertex>,
    indices: &mut Vec<u32>,
    frame: &Frame,
    radius: f32,
    radial: u32,
    sign: f32,
) {
    let normal = frame.tangent * sign;
    let center = vertices.len() as u32;
    vertices.push(SweepVertex {
        position: frame.pos.to_array(),
        normal: normal.to_array(),
        uv: [0.5, 0.5],
    });
    let ring = vertices.len() as u32;
    for s in 0..radial {
        let theta = std::f32::consts::TAU * s as f32 / radial as f32;
        let dir = radial_dir(frame, theta);
        vertices.push(SweepVertex {
            position: (frame.pos + dir * radius).to_array(),
            normal: normal.to_array(),
            uv: [0.5 + 0.5 * theta.cos(), 0.5 + 0.5 * theta.sin()],
        });
    }
    for s in 0..radial {
        let next = (s + 1) % radial;
        if sign < 0.0 {
            indices.extend_from_slice(&[center, ring + next, ring + s]);
        } else {
            indices.extend_from_slice(&[center, ring + s, ring + next]);
        }
    }
}

/// Sweeps a circle of `params.radius` along `points`. Returns an empty mesh
/// for fewer than two distinct points or a non-positive radius.
pub fn tube(points: &[Vec3], params: &TubeParams) -> SweepMesh {
    let radius = params.radius;
    if !radius.is_finite() || radius <= 0.0 {
        return SweepMesh::default();
    }
    let pts = sanitize_points(points);
    if pts.len() < 2 {
        return SweepMesh::default();
    }
    let raw = build_raw_samples(&pts, params);
    if raw.len() < 2 {
        return SweepMesh::default();
    }
    let frames = build_frames(&raw);
    let radial = params.radial_segments.max(3);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    push_body(&mut vertices, &frames, radius, radial);
    for i in 0..frames.len() - 1 {
        for s in 0..radial {
            let next = (s + 1) % radial;
            let a = (i as u32) * radial + s;
            let b = (i as u32) * radial + next;
            let c = ((i + 1) as u32) * radial + s;
            let d = ((i + 1) as u32) * radial + next;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    if params.caps {
        let first = &frames[0];
        let last = &frames[frames.len() - 1];
        push_cap(&mut vertices, &mut indices, first, radius, radial, -1.0);
        push_cap(&mut vertices, &mut indices, last, radius, radial, 1.0);
    }
    SweepMesh { vertices, indices }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_tube_keeps_radius_and_closed_caps() {
        let pts = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0)];
        let params = TubeParams {
            radius: 0.1,
            radial_segments: 32,
            bend_segments: 4,
            ..Default::default()
        };
        let mesh = tube(&pts, &params);
        assert!(!mesh.indices.is_empty());
        let radial = params.radial_segments;
        let body = (2 * radial) as usize;
        let caps = (2 * (1 + radial)) as usize;
        assert_eq!(mesh.vertices.len(), body + caps);
        for v in &mesh.vertices[..body] {
            let p = Vec3::from_array(v.position);
            let radial = (p.x * p.x + p.y * p.y).sqrt();
            assert!((radial - 0.1).abs() < 1e-4, "radial={radial}");
        }
        for tri in mesh.indices.chunks_exact(3) {
            let a = Vec3::from_array(mesh.vertices[tri[0] as usize].position);
            let b = Vec3::from_array(mesh.vertices[tri[1] as usize].position);
            let c = Vec3::from_array(mesh.vertices[tri[2] as usize].position);
            assert!((b - a).cross(c - a).length() > 1e-10);
        }
    }

    #[test]
    fn rounded_polyline_has_three_bends_without_twist() {
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(2.0, 2.0, 2.0),
            Vec3::new(0.0, 2.0, 2.0),
        ];
        let params = TubeParams {
            radius: 0.08,
            bend_radius: 0.3,
            radial_segments: 16,
            bend_segments: 6,
            caps: true,
        };
        let mesh = tube(&pts, &params);
        let rings = mesh.vertices.len().saturating_sub(34) / 16;
        assert!(rings > 18, "rings={rings}");
        assert!(mesh.vertices.iter().all(|v| {
            v.position.iter().all(|c| c.is_finite()) && v.normal.iter().all(|c| c.is_finite())
        }));
        // Neighbouring ring normals stay close: parallel transport without twist.
        for ring in 1..rings {
            for s in 0..16 {
                let a = Vec3::from_array(mesh.vertices[ring * 16 + s].normal);
                let b = Vec3::from_array(mesh.vertices[(ring - 1) * 16 + s].normal);
                assert!(a.dot(b) > 0.2, "normal flipped/twisted at ring {ring}");
            }
        }
    }

    #[test]
    fn degenerate_input_is_rejected() {
        let params = TubeParams::default();
        assert!(tube(&[], &params).vertices.is_empty());
        assert!(tube(&[Vec3::ZERO, Vec3::ZERO], &params).vertices.is_empty());
    }
}
