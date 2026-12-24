// TypeScript definitions for ferrous_viewer_web (WebAssembly module).
// All lengths are metres. Colours are linear RGB in 0..=1. Unknown JSON fields
// are rejected. Errors are JS Errors whose message starts with a code:
// NO_GRAPHICS_BACKEND, SURFACE_UNAVAILABLE, DEVICE_UNAVAILABLE, DEVICE_LOST,
// INVALID_DESCRIPTION, UNSUPPORTED_VERSION, INVALID_OPTIONS, INVALID_CLIP,
// INVALID_VIEW, INVALID_ZOOM, INVALID_OPACITY, INVALID_PICK, UNKNOWN_LAYER,
// UNKNOWN_ELEMENT, PICK_FAILED, PICK_TIMEOUT, DISPOSED.

export default function init(
  input?: RequestInfo | URL | Response | BufferSource | WebAssembly.Module,
): Promise<void>;

export interface MaterialDescription {
  name: string;
  color: [number, number, number];
  metallic?: number;
  roughness?: number;
  opacity?: number;
}

export interface BoxShape {
  kind: "box";
  /** Full size in metres, before the piece rotation. */
  size: [number, number, number];
}

export interface TubeShape {
  kind: "tube";
  /** Polyline in piece-local metres; bends are rounded. */
  points: [number, number, number][];
  radius: number;
  bend_radius?: number;
  radial_segments?: number;
  bend_segments?: number;
  caps?: boolean;
}

export interface MeshShape {
  kind: "mesh";
  /** Piece-local vertices in metres. */
  vertices: [number, number, number][];
  /** Face normals; omitted or empty computes smooth normals. */
  normals?: [number, number, number][];
  indices: number[];
}

export type ShapeDescription = BoxShape | TubeShape | MeshShape;

export interface PieceDescription {
  id: number;
  layer: string;
  material: string;
  position: [number, number, number];
  /** Quaternion [x, y, z, w]; defaults to identity. */
  rotation?: [number, number, number, number];
  shape: ShapeDescription;
}

export interface SceneDescription {
  version: 1;
  materials: MaterialDescription[];
  pieces: PieceDescription[];
}

export interface ClipPlane {
  /** Normal pointing toward the discarded half-space. */
  normal: [number, number, number];
  /** Point on the plane in scene metres. */
  point: [number, number, number];
}

export interface QualityOptions {
  /** Smooth edges with 4x MSAA. */
  antialias?: boolean;
  /** Directional shadow map. */
  shadows?: boolean;
}

export interface ViewerOptions {
  clearColor?: [number, number, number] | [number, number, number, number];
  quality?: QualityOptions;
  /** Called once if the GPU device is lost while the viewer is alive. */
  onDeviceLost?: (info: string) => void;
}

export type StandardView =
  | "front"
  | "back"
  | "left"
  | "right"
  | "top"
  | "bottom"
  | "iso"
  | "isometric";

export class Viewer {
  /** "webgpu", "webgl2" or "other". */
  readonly backend: string;
  /** Device-lost notice, or undefined while the device is healthy. */
  readonly deviceLost: string | undefined;

  load(json: string): void;
  setLayerVisible(layer: string, visible: boolean): void;
  setLayerOpacity(layer: string, opacity: number): void;
  /** Orbit deltas in canvas pixels. */
  orbit(dx: number, dy: number): void;
  /** Pan deltas in canvas pixels. */
  pan(dx: number, dy: number): void;
  /** Multiplier: < 1 zooms in, > 1 zooms out; cursor in canvas pixels. */
  zoom(factor: number, x?: number, y?: number): void;
  frame(): void;
  standardView(view: StandardView): void;
  setClip(planes: ClipPlane[] | null): void;
  setSelected(id: number | null): void;
  /** Picks canvas pixel (x, y); resolves to element id or null for background. */
  pick(x: number, y: number): Promise<number | null>;
  setQuality(quality: QualityOptions): void;
  resize(width: number, height: number): void;
  /** Draws one frame only if something changed; returns whether it drew. */
  render(): boolean;
  dispose(): void;
}

export function create(
  canvas: HTMLCanvasElement,
  options?: ViewerOptions,
): Promise<Viewer>;
