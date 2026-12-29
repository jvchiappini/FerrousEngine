use ferrous_assets::AssetServer;
use ferrous_core::glam::{Mat4, Vec3, Vec4};
use ferrous_core::scene::{axis_vector, Axis, GizmoMode, GizmoState, Plane};
use ferrous_core::{Handle, InputState, MouseButton, RenderStats, Time, Viewport, World};
use ferrous_renderer::scene::GizmoDraw;
use winit::window::{ResizeDirection, Window};

use crate::redraw::{Instant, Waker};
use crate::render_context::RenderContext;

/// Direction from which the user is dragging a window edge or corner to resize it.
///
/// Re-exported from winit so callers don't need a direct winit dependency.
pub use winit::window::ResizeDirection as WindowResizeDirection;

/// The usable area of a monitor, in logical pixels.
///
/// [`AppContext::work_area`] returns it relative to the window's client origin
/// (so `(0, 0)` is the window's top-left corner and the rectangle can be
/// negative), while [`AppContext::work_area_screen`] returns it in physical
/// screen pixels. It excludes the taskbar and any other reserved screen area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// Per-frame context passed to every `FerrousApp` callback.
///
/// `AppContext` bundles together all the read/write access a game or app
/// typically needs in one place, so method signatures stay simple:
///
/// ```rust,ignore
/// fn update(&mut self, ctx: &mut AppContext) {
///     ctx.world.set_position(self.player, ctx.time.delta * speed);
///     if ctx.input.just_pressed(KeyCode::Escape) {
///         ctx.request_exit();
///     }
/// }
/// ```
pub struct AppContext<'a> {
    // ── Read-only ──────────────────────────────────────────────────────────
    /// Keyboard and mouse state for this frame.
    pub input: &'a InputState,

    /// Frame timing: delta, elapsed, FPS.
    pub time: Time,

    /// Popup commands for the runner: `ctx.popups.open(spec)` returns an id at
    /// once and the runner creates the window in its next `about_to_wait`.
    pub popups: &'a mut crate::windows::PopupQueue,

    /// The current UI glyph atlas, so an app can test whether a character is
    /// drawable before requesting it.
    pub font: Option<&'a ferrous_assets::Font>,

    /// Characters the frame's text uses that the atlas lacks. The runner
    /// drains this between `update` and `draw_ui`, re-bakes the composite atlas
    /// and re-binds it for the same frame.
    pub glyph_requests: &'a mut Vec<char>,

    /// Current window size in physical pixels.
    pub window_size: (u32, u32),

    /// The window's DPI scale factor (logical to physical).
    pub scale_factor: f64,

    /// The window's text-editing session (soft keyboard / IME bridge).
    ///
    /// Call [`TextInputSession::set_request`] each frame with the active field
    /// or `None`. On the web the engine keeps one hidden text control in sync
    /// with it; on desktop winit IME events feed the same state machine.
    pub text_input: &'a mut crate::text_input::TextInputSession,

    /// The native window handle (for creating surfaces, grabbing cursor, etc.)
    pub window: &'a Window,

    /// Per-frame renderer statistics (vertices, triangles, draw calls).
    /// Populated at the start of every `draw_3d` call; zero before the first frame.
    pub render_stats: RenderStats,

    /// World-space position of the camera eye this frame.
    /// Populated at the start of every `draw_3d` call; `Vec3::ZERO` until then.
    pub camera_eye: Vec3,

    /// World-space position of the camera's look-at target this frame.
    /// Populated at the start of every `draw_3d` call; `Vec3::ZERO` until then.
    /// Use this together with `camera_eye` to compute the view direction.
    pub camera_target: Vec3,

    // ── Read-write ─────────────────────────────────────────────────────────
    /// The scene graph.  Modify this in `update()` and `ferrous_app` will
    /// automatically call `renderer.sync_world` at the right moment.
    pub world: &'a mut World,

    /// Area of the window dedicated to 3-D rendering.  Set this in `update()`
    /// to control where the 3-D view appears; the runner will propagate it to
    /// the renderer and UI viewport.
    pub viewport: Viewport,

    /// Gizmos queued for rendering this frame.
    ///
    /// Push one [`GizmoDraw`] per selected entity (or any overlay you want
    /// drawn as coloured lines) inside `draw_3d`.  The runner drains this
    /// list into the renderer after `draw_3d` returns.
    ///
    /// ```rust,ignore
    /// fn draw_3d(&mut self, ctx: &mut AppContext) {
    ///     if let Some(tr) = ctx.world.transform(self.selected) {
    ///         ctx.gizmos.push(GizmoDraw::new(tr.matrix(), GizmoMode::Translate));
    ///     }
    /// }
    /// ```
    pub gizmos: Vec<GizmoDraw>,

    /// User-facing renderer facade — the primary API for controlling rendering
    /// without touching GPU internals.
    ///
    /// ```rust,ignore
    /// // Switch to cel shading
    /// ctx.render.set_style(RenderStyle::CelShaded { toon_levels: 4, outline_width: 1.5 });
    /// // Disable SSAO
    /// ctx.render.set_ssao(false);
    /// // Create a material
    /// let mat = ctx.render.create_material(&desc);
    /// ```
    ///
    /// For advanced engine-internal use, the raw renderer is accessible via
    /// `ctx.render.inner` (crate-internal only).
    pub render: RenderContext<'a>,

    /// Asset server — call `load()` to begin loading an asset in the
    /// background and `get()` to poll its state.  The same handle returned
    /// by `load()` can be stored across frames and polled in subsequent
    /// `update()` callbacks.
    ///
    /// ```rust,ignore
    /// fn setup(&mut self, ctx: &mut AppContext) {
    ///     self.model = ctx.asset_server.load::<GltfModel>("assets/player.glb");
    /// }
    ///
    /// fn update(&mut self, ctx: &mut AppContext) {
    ///     if let AssetState::Ready(model) = ctx.asset_server.get(self.model) {
    ///         // spawn entities from model …
    ///     }
    /// }
    /// ```
    pub asset_server: &'a mut AssetServer,

    /// Set to `true` via [`request_exit`] to stop the event loop gracefully.
    pub(crate) exit_requested: bool,

    /// Active GPU backend, set by the runner after GPU init.
    pub(crate) _gpu_backend: wgpu::Backend,

    /// Render-scale override requested this frame via
    /// [`AppContext::set_resolution_scale`].  The runner consumes it after
    /// `update()` and resizes the surface (`css × dpr × scale`) on the next
    /// frame, so the setting can be changed live.
    pub(crate) requested_resolution_scale: Option<f64>,

    /// Set via [`AppContext::keep_awake`]: counts this frame as activity so
    /// the idle timeout does not throttle an ongoing animation.
    pub(crate) keep_awake_requested: bool,

    /// Set via [`AppContext::request_screenshot`]: the runner copies the
    /// frame it presents and delivers it to
    /// [`FerrousApp::on_screenshot`](crate::FerrousApp::on_screenshot).
    pub(crate) screenshot_requested: bool,

    /// Set via [`AppContext::request_redraw`]: draw another frame after this
    /// one. In [`RedrawPolicy::OnDemand`](crate::RedrawPolicy::OnDemand) this
    /// is how an animation keeps itself running.
    pub(crate) redraw_requested: bool,

    /// Set via [`AppContext::redraw_at`]: the earliest scheduled wake.
    pub(crate) redraw_at: Option<Instant>,

    /// Wakes the event loop from a worker (see [`Waker`]).
    pub(crate) waker: &'a Waker,
}

impl<'a> AppContext<'a> {
    /// Asks the runner to make `text`'s missing characters drawable.
    ///
    /// Characters already in the atlas (and whitespace) are ignored, so an
    /// ASCII-only app never triggers an OS font scan.
    pub fn request_glyphs(&mut self, text: &str) {
        let Some(font) = self.font else {
            return;
        };
        for ch in text.chars() {
            if !ch.is_whitespace()
                && !font.atlas.metrics.contains_key(&ch)
                && !self.glyph_requests.contains(&ch)
            {
                self.glyph_requests.push(ch);
            }
        }
    }

    /// Signal the event loop to shut down after the current frame.
    pub fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Keep rendering at the full frame rate: counts this frame as activity
    /// for the idle timeout (`AppConfig::idle_timeout`). Call it every frame
    /// while something animates without user input.
    pub fn keep_awake(&mut self) {
        self.keep_awake_requested = true;
    }

    /// Ask the runner to copy the frame it is about to present and deliver it
    /// to [`FerrousApp::on_screenshot`](crate::FerrousApp::on_screenshot) as
    /// tight RGBA8.
    ///
    /// A request made in `update` or in `draw_ui` is honoured on the frame
    /// presented after it: the runner carries the flag from the update pass
    /// into the capture decision.
    ///
    /// The copy needs `COPY_SRC` on the window surface.  The runner enables it
    /// when the adapter advertises support; otherwise the request is accepted
    /// and never delivered (`on_screenshot` is simply not called), so callers
    /// need no capability check of their own.
    pub fn request_screenshot(&mut self) {
        self.screenshot_requested = true;
    }

    /// Ask for another frame after this one.
    ///
    /// In [`RedrawPolicy::Continuous`](crate::RedrawPolicy::Continuous) it is
    /// redundant (the loop draws anyway). In
    /// [`RedrawPolicy::OnDemand`](crate::RedrawPolicy::OnDemand) it is the
    /// animation loop: call it from `update` every frame while something is
    /// moving. The display's vsync paces the frames.
    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }

    /// Schedule a one-shot wake at `when`.
    ///
    /// Use it for anything that must happen at a known instant while the app
    /// is otherwise idle: a caret blink, a hover transition, a tooltip delay,
    /// a debounced write or an autosave heartbeat. In on-demand mode the wake
    /// presents exactly one frame at (or after) that instant; call
    /// [`Self::request_redraw`] from that frame if the animation continues.
    pub fn redraw_at(&mut self, when: Instant) {
        self.redraw_at = Some(match self.redraw_at {
            Some(current) if current <= when => current,
            _ => when,
        });
    }

    /// A handle that wakes the event loop from a worker.
    ///
    /// Clone it into background jobs during `setup`; a finished job calls
    /// [`Waker::wake`] so the app gets a frame to install the result. It is a
    /// no-op after the loop closed.
    #[must_use]
    pub fn waker(&self) -> &Waker {
        self.waker
    }

    /// Request a new render scale (engine surface = `css × dpr × scale`).
    ///
    /// The runner applies it on the next frame.  Use this together with the
    /// caller's own logical→physical compensation so the UI keeps its size
    /// while the canvas gains/loses resolution.
    pub fn set_resolution_scale(&mut self, scale: f64) {
        if scale.is_finite() && scale > 0.0 {
            self.requested_resolution_scale = Some(scale);
        }
    }

    /// Active GPU backend as a readable string (e.g. `"WebGPU"`, `"WebGL2"`, `"Vulkan"`).
    /// Useful to show which backend is in use in a debug overlay.
    pub fn gpu_backend(&self) -> &str {
        match self._gpu_backend {
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::Dx12 => "Dx12",
            wgpu::Backend::Gl => "WebGL2",
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            _ => "Unknown",
        }
    }

    /// Switch the renderer's active shading style.
    ///
    /// This is a convenience shortcut for `ctx.render.set_style(style)`.
    ///
    /// ```rust,ignore
    /// ctx.set_render_style(RenderStyle::CelShaded { toon_levels: 4, outline_width: 0.02 });
    /// ```
    pub fn set_render_style(&mut self, style: ferrous_renderer::RenderStyle) {
        self.render.set_style(style);
    }

    /// Publishes the field being edited this frame (or `None`).
    pub fn set_text_input(&mut self, request: Option<crate::text_input::TextSessionRequest>) {
        self.text_input.set_request(request);
    }

    /// Asks the engine to focus the hidden web text control now.
    ///
    /// Call it from `on_window_event` while handling a pointer/touch press: the
    /// focus call stays inside the user gesture, which iOS requires to open the
    /// keyboard. Safe to call on desktop (it only marks the request).
    pub fn focus_text_input(&mut self) {
        self.text_input.request_focus();
    }

    /// Drains committed edits, selection moves and submit/cancel events.
    #[must_use]
    pub fn drain_text_input(&mut self) -> Vec<crate::text_input::TextInputEvent> {
        self.text_input.drain_events()
    }

    /// The height really visible to the user (browser `visualViewport` on the
    /// web, the window height elsewhere), in logical/CSS pixels.
    #[must_use]
    pub fn visible_height(&self) -> f32 {
        self.text_input.visible_height().unwrap_or_else(|| {
            let scale = if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
                self.scale_factor
            } else {
                1.0
            };
            (f64::from(self.window_size.1) / scale) as f32
        })
    }

    /// Shortcut: window width in physical pixels.
    #[inline]
    pub fn width(&self) -> u32 {
        self.window_size.0
    }

    /// Shortcut: window height in physical pixels.
    #[inline]
    pub fn height(&self) -> u32 {
        self.window_size.1
    }

    /// The usable area of the monitor the window is on, in window-local logical
    /// pixels.
    ///
    /// This is the work area (`rcWork` on Windows: the monitor minus its
    /// taskbar and reserved edges), translated so `(0, 0)` is the window's
    /// client top-left and divided by [`Self::scale_factor`]. A menu hosted in
    /// a popup window is clamped against it, so the popup stays on screen even
    /// when the window sits next to an edge.
    ///
    /// Falls back to the window's own client rectangle when the platform cannot
    /// report a monitor (the web, or a headless window).
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // reason: window/monitor pixel geometry fits f32
    pub fn work_area(&self) -> WorkArea {
        let scale = self.physical_scale();
        let Some(screen) = self.work_area_screen_pixels() else {
            return WorkArea {
                x: 0.0,
                y: 0.0,
                width: self.window_size.0 as f32 / scale as f32,
                height: self.window_size.1 as f32 / scale as f32,
            };
        };
        let origin = self
            .window
            .inner_position()
            .map_or((0, 0), |position| (position.x, position.y));
        WorkArea {
            x: (f64::from(screen.0 - origin.0) / scale) as f32,
            y: (f64::from(screen.1 - origin.1) / scale) as f32,
            width: (f64::from(screen.2) / scale) as f32,
            height: (f64::from(screen.3) / scale) as f32,
        }
    }

    /// The monitor work area in physical screen pixels, when the platform can
    /// report it.
    ///
    /// Evidence harnesses compose their own captures against this rectangle and
    /// assert a popup lies inside it. `None` on the web or a headless window.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // reason: monitor pixel coordinates fit f32
    pub fn work_area_screen(&self) -> Option<WorkArea> {
        self.work_area_screen_pixels()
            .map(|(x, y, width, height)| WorkArea {
                x: x as f32,
                y: y as f32,
                width: width as f32,
                height: height as f32,
            })
    }

    /// The window's scale factor, guaranteed finite and positive.
    ///
    /// Read from the window itself: the runner's cached value is the last
    /// `ScaleFactorChanged` factor and is stale for the first frames (a 1.25
    /// monitor would otherwise report the work area 1.25x too large).
    fn physical_scale(&self) -> f64 {
        let scale = self.window.scale_factor();
        if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        }
    }

    /// `(x, y, width, height)` of the work area in physical screen pixels.
    #[cfg(target_os = "windows")]
    fn work_area_screen_pixels(&self) -> Option<(i32, i32, i32, i32)> {
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let handle = self.window.window_handle().ok()?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return None;
        };
        let hwnd = win32.hwnd.get() as *mut core::ffi::c_void;
        // SAFETY: `hwnd` is the live window; Windows returns the nearest monitor
        // for an invalid handle instead of failing.
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if monitor.is_null() {
            return None;
        }
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        // SAFETY: `monitor` is a live `HMONITOR` and `info` describes a
        // correctly sized `MONITORINFO`.
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let work = info.rcWork;
        Some((
            work.left,
            work.top,
            work.right - work.left,
            work.bottom - work.top,
        ))
    }

    /// `(x, y, width, height)` of the current monitor in physical screen pixels.
    #[cfg(not(target_os = "windows"))]
    fn work_area_screen_pixels(&self) -> Option<(i32, i32, i32, i32)> {
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let monitor = self.window.current_monitor()?;
            let position = monitor.position();
            let size = monitor.size();
            Some((
                position.x,
                position.y,
                i32::try_from(size.width).ok()?,
                i32::try_from(size.height).ok()?,
            ))
        }
    }

    /// Move the OS window so that its top-left corner is at `(x, y)` in
    /// physical screen pixels (relative to the primary monitor's origin).
    ///
    /// This is a no-op on platforms where the OS does not allow programmatic
    /// window positioning (e.g. some Wayland compositors).  On those platforms
    /// the call is silently ignored.
    ///
    /// # Example — drag the window by a custom title bar
    /// ```rust,ignore
    /// fn update(&mut self, ctx: &mut AppContext) {
    ///     // `self.drag_offset` is set when the user presses on the title bar.
    ///     if ctx.input.button_held(MouseButton::Left) {
    ///         if let Some(offset) = self.drag_offset {
    ///             let (mx, my) = ctx.input.mouse_position();
    ///             ctx.set_window_position(mx as i32 - offset.0, my as i32 - offset.1);
    ///         }
    ///     } else {
    ///         self.drag_offset = None;
    ///     }
    /// }
    /// ```
    pub fn set_window_position(&self, x: i32, y: i32) {
        self.window
            .set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
    }

    /// Returns the current position of the window's top-left corner in
    /// physical screen pixels, or `None` if the platform does not support
    /// querying the window position.
    pub fn window_position(&self) -> Option<(i32, i32)> {
        self.window.outer_position().ok().map(|p| (p.x, p.y))
    }

    /// Begin an OS-native resize drag in the given direction.
    ///
    /// Call this on the frame the user **presses** the left mouse button while
    /// the cursor is over a resize handle you drew with `ferrous_gui`.  The OS
    /// then takes over the resize interaction until the button is released —
    /// you don't need to track mouse deltas yourself.
    ///
    /// This is a no-op on platforms that don't support it (e.g. some Wayland
    /// compositors).  The call is silently ignored in those cases.
    ///
    /// # Example
    /// ```rust,ignore
    /// use ferrous_engine::WindowResizeDirection;
    ///
    /// fn update(&mut self, ctx: &mut AppContext) {
    ///     let (mx, my) = ctx.input.mouse_pos_f32();
    ///     let dir = resize_direction_for_pos(mx, my, ctx.width(), ctx.height());
    ///
    ///     if let Some(dir) = dir {
    ///         // Change cursor to a resize arrow
    ///         if ctx.input.button_just_pressed(MouseButton::Left) {
    ///             ctx.start_window_resize(dir);
    ///         }
    ///     }
    /// }
    ///
    /// fn resize_direction_for_pos(
    ///     mx: f32, my: f32, w: u32, h: u32,
    /// ) -> Option<WindowResizeDirection> {
    ///     const E: f32 = 8.0; // edge hit zone in pixels
    ///     let (w, h) = (w as f32, h as f32);
    ///     match (mx < E, mx > w - E, my < E, my > h - E) {
    ///         (true,  false, true,  false) => Some(WindowResizeDirection::NorthWest),
    ///         (false, true,  true,  false) => Some(WindowResizeDirection::NorthEast),
    ///         (true,  false, false, true)  => Some(WindowResizeDirection::SouthWest),
    ///         (false, true,  false, true)  => Some(WindowResizeDirection::SouthEast),
    ///         (true,  false, false, false) => Some(WindowResizeDirection::West),
    ///         (false, true,  false, false) => Some(WindowResizeDirection::East),
    ///         (false, false, true,  false) => Some(WindowResizeDirection::North),
    ///         (false, false, false, true)  => Some(WindowResizeDirection::South),
    ///         _ => None,
    ///     }
    /// }
    /// ```
    pub fn start_window_resize(&self, direction: ResizeDirection) {
        let _ = self.window.drag_resize_window(direction);
    }

    /// Aspect ratio (width / height). Returns 1.0 if height is zero.
    #[inline]
    pub fn aspect(&self) -> f32 {
        let (w, h) = self.window_size;
        if h == 0 {
            1.0
        } else {
            w as f32 / h as f32
        }
    }

    // ── Gizmo helper ───────────────────────────────────────────────────────

    /// All-in-one gizmo update. Call this once per frame from `draw_3d` for
    /// the selected entity. Routes to translate or rotate interaction based
    /// on `gizmo.mode`.
    ///
    /// 1. Sync the gizmo transform to the entity's current world position.
    /// 2. Project handles into screen space using current camera matrices.
    /// 3. On left-click: pick the nearest handle within a 24 px threshold.
    /// 4. While dragging: apply the transform (translate or rotate around pivot).
    /// 5. Queue a [`GizmoDraw`] so the renderer draws the handles this frame.
    pub fn update_gizmo(&mut self, handle: Handle, gizmo: &mut GizmoState) {
        // 1. Sync gizmo origin to entity position (strip scale/rotation).
        if let Some(tr) = self.world.transform(handle) {
            gizmo.update_world_transform(tr);
        }

        let (win_w, win_h) = (self.window_size.0 as f32, self.window_size.1 as f32);
        let (mx, my) = {
            let (px, py) = self.input.mouse_position();
            (px as f32, py as f32)
        };

        // Build view-projection matrix from current camera data.
        let eye = self.camera_eye;
        let target = self.camera_target;
        let fwd = if (target - eye).length() > 1e-6 {
            (target - eye).normalize()
        } else {
            Vec3::NEG_Z
        };
        let right_v = fwd.cross(Vec3::Y).normalize();
        let up_v = right_v.cross(fwd).normalize();
        let view = Mat4::look_at_rh(eye, target, up_v);
        let aspect = if win_h > 0.0 { win_w / win_h } else { 1.0 };
        let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 2000.0);
        let vp = proj * view;

        // Project a world point → screen pixels. Returns None if behind camera.
        let project = |world: Vec3| -> Option<(f32, f32)> {
            let clip = vp * Vec4::new(world.x, world.y, world.z, 1.0);
            if clip.w <= 0.0 {
                return None;
            }
            let ndc_x = clip.x / clip.w;
            let ndc_y = clip.y / clip.w;
            Some((
                (ndc_x * 0.5 + 0.5) * win_w,
                (1.0 - (ndc_y * 0.5 + 0.5)) * win_h,
            ))
        };

        let arm_len = gizmo.style.arm_length;
        // Pivot point used for rotation gizmo origin and rotate-around target.
        let origin = gizmo.effective_pivot();

        match gizmo.mode {
            GizmoMode::Translate => {
                let plane_off = gizmo.style.plane_offset();
                let plane_size = gizmo.style.plane_size();

                // 2. On left-click: pick nearest axis OR plane handle.
                if self.input.button_just_pressed(MouseButton::Left) {
                    let mut best_axis: Option<Axis> = None;
                    let mut best_axis_dist = 24.0_f32;
                    for &axis in &[Axis::X, Axis::Y, Axis::Z] {
                        let tip = origin + axis_vector(axis) * arm_len;
                        if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                            let dx = ts.0 - os.0;
                            let dy = ts.1 - os.1;
                            let len2 = dx * dx + dy * dy;
                            let dist = if len2 < 1e-4 {
                                let ex = mx - os.0;
                                let ey = my - os.1;
                                (ex * ex + ey * ey).sqrt()
                            } else {
                                let t = ((mx - os.0) * dx + (my - os.1) * dy) / len2;
                                let t = t.clamp(0.0, 1.0);
                                let cx = os.0 + t * dx - mx;
                                let cy = os.1 + t * dy - my;
                                (cx * cx + cy * cy).sqrt()
                            };
                            if dist < best_axis_dist {
                                best_axis_dist = dist;
                                best_axis = Some(axis);
                            }
                        }
                    }

                    // Plane picking: test if mouse is inside the projected screen quad.
                    let mut best_plane: Option<Plane> = None;
                    'planes: for &plane in &[Plane::XY, Plane::XZ, Plane::YZ] {
                        let (a, b) = plane.axes();
                        let corners_world = [
                            origin + a * plane_off + b * plane_off,
                            origin + a * (plane_off + plane_size) + b * plane_off,
                            origin + a * (plane_off + plane_size) + b * (plane_off + plane_size),
                            origin + a * plane_off + b * (plane_off + plane_size),
                        ];
                        let mut sc = [(0.0_f32, 0.0_f32); 4];
                        for (i, &cw) in corners_world.iter().enumerate() {
                            match project(cw) {
                                Some(p) => sc[i] = p,
                                None => continue 'planes,
                            }
                        }
                        let mut quad_area = 0.0_f32;
                        for i in 0..4 {
                            let j = (i + 1) % 4;
                            quad_area += sc[i].0 * sc[j].1 - sc[j].0 * sc[i].1;
                        }
                        let sign = quad_area.signum();
                        let mut inside = true;
                        for i in 0..4 {
                            let j = (i + 1) % 4;
                            let cross = (sc[j].0 - sc[i].0) * (my - sc[i].1)
                                - (sc[j].1 - sc[i].1) * (mx - sc[i].0);
                            if cross * sign < 0.0 {
                                inside = false;
                                break;
                            }
                        }
                        if inside {
                            best_plane = Some(plane);
                            break;
                        }
                    }

                    if best_plane.is_some() {
                        gizmo.highlighted_axis = None;
                        gizmo.highlighted_plane = best_plane;
                        gizmo.dragging = true;
                    } else if best_axis.is_some() {
                        gizmo.highlighted_axis = best_axis;
                        gizmo.highlighted_plane = None;
                        gizmo.dragging = best_axis.is_some();
                    } else {
                        gizmo.highlighted_axis = None;
                        gizmo.highlighted_plane = None;
                        gizmo.dragging = false;
                    }
                }

                if self.input.button_just_released(MouseButton::Left) {
                    gizmo.dragging = false;
                }

                if gizmo.dragging {
                    if let Some(axis) = gizmo.highlighted_axis {
                        let av = axis_vector(axis);
                        let tip = origin + av * arm_len;
                        if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                            let sx = ts.0 - os.0;
                            let sy = ts.1 - os.1;
                            let slen = (sx * sx + sy * sy).sqrt();
                            if slen > 1.0 {
                                let (dx, dy) = self.input.mouse_delta();
                                let screen_dot = (dx * sx + dy * sy) / slen;
                                let world_delta = screen_dot / slen * arm_len;
                                self.world.translate(handle, av * world_delta);
                            }
                        }
                    }
                    if let Some(plane) = gizmo.highlighted_plane {
                        let (a, b) = plane.axes();
                        let (dx, dy) = self.input.mouse_delta();
                        let mut total = Vec3::ZERO;
                        for av in [a, b] {
                            let tip = origin + av * arm_len;
                            if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                                let sx = ts.0 - os.0;
                                let sy = ts.1 - os.1;
                                let slen = (sx * sx + sy * sy).sqrt();
                                if slen > 1.0 {
                                    let screen_dot = (dx * sx + dy * sy) / slen;
                                    let world_delta = screen_dot / slen * arm_len;
                                    total += av * world_delta;
                                }
                            }
                        }
                        self.world.translate(handle, total);
                    }
                }
            }

            GizmoMode::Rotate => {
                // Pick: test proximity to each axis ring.
                // The ring for axis A lives in the plane perpendicular to A.
                // We approximate it as N screen points sampled around the circle
                // and find the minimum distance from the mouse to any segment.
                const RING_SEGS: usize = 32;
                let ring_pick_thresh = 18.0_f32;

                if self.input.button_just_pressed(MouseButton::Left) {
                    let mut best_axis: Option<Axis> = None;
                    let mut best_dist = ring_pick_thresh;

                    for &axis in &[Axis::X, Axis::Y, Axis::Z] {
                        let axis_vec = axis_vector(axis);
                        // Pick two stable perpendiculars in the ring plane.
                        let perp1 = if axis_vec.dot(Vec3::Y).abs() < 0.9 {
                            axis_vec.cross(Vec3::Y).normalize()
                        } else {
                            axis_vec.cross(Vec3::X).normalize()
                        };
                        let perp2 = axis_vec.cross(perp1).normalize();

                        // Sample ring points in world space, project to screen.
                        let mut ring_screen: Vec<(f32, f32)> = Vec::with_capacity(RING_SEGS);
                        let mut all_visible = true;
                        for i in 0..RING_SEGS {
                            let theta = (i as f32 / RING_SEGS as f32) * std::f32::consts::TAU;
                            let wp = origin + (perp1 * theta.cos() + perp2 * theta.sin()) * arm_len;
                            match project(wp) {
                                Some(sp) => ring_screen.push(sp),
                                None => {
                                    all_visible = false;
                                    break;
                                }
                            }
                        }
                        if !all_visible || ring_screen.is_empty() {
                            continue;
                        }

                        // Distance from mouse to ring polyline.
                        let n = ring_screen.len();
                        for i in 0..n {
                            let j = (i + 1) % n;
                            let (ax, ay) = ring_screen[i];
                            let (bx, by) = ring_screen[j];
                            let dx = bx - ax;
                            let dy = by - ay;
                            let len2 = dx * dx + dy * dy;
                            let dist = if len2 < 1e-4 {
                                let ex = mx - ax;
                                let ey = my - ay;
                                (ex * ex + ey * ey).sqrt()
                            } else {
                                let t = ((mx - ax) * dx + (my - ay) * dy) / len2;
                                let t = t.clamp(0.0, 1.0);
                                let cx = ax + t * dx - mx;
                                let cy = ay + t * dy - my;
                                (cx * cx + cy * cy).sqrt()
                            };
                            if dist < best_dist {
                                best_dist = dist;
                                best_axis = Some(axis);
                            }
                        }
                    }

                    gizmo.highlighted_axis = best_axis;
                    gizmo.highlighted_plane = None;
                    gizmo.dragging = best_axis.is_some();
                }

                if self.input.button_just_released(MouseButton::Left) {
                    gizmo.dragging = false;
                }

                // Drag: rotate entity around pivot by projecting mouse delta
                // onto the tangent of the ring at its "top" screen point.
                if gizmo.dragging {
                    if let Some(axis) = gizmo.highlighted_axis {
                        let axis_vec = axis_vector(axis);
                        // Find the tangent direction of the ring at the point
                        // closest to "right" on screen: rotate 90° around
                        // the axis to get a tangent.
                        let perp1 = if axis_vec.dot(Vec3::Y).abs() < 0.9 {
                            axis_vec.cross(Vec3::Y).normalize()
                        } else {
                            axis_vec.cross(Vec3::X).normalize()
                        };
                        // tangent = perp rotated 90° around axis = axis × perp1
                        let tangent = axis_vec.cross(perp1).normalize();
                        let tip = origin + tangent * arm_len;
                        if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                            let sx = ts.0 - os.0;
                            let sy = ts.1 - os.1;
                            let slen = (sx * sx + sy * sy).sqrt();
                            if slen > 1.0 {
                                let (dx, dy) = self.input.mouse_delta();
                                let screen_dot = (dx * sx + dy * sy) / slen;
                                // Map screen pixels to radians (scale by arm_len heuristic).
                                let angle = screen_dot / slen * std::f32::consts::PI;
                                let pivot = gizmo.effective_pivot();
                                self.world.rotate_around(handle, pivot, axis_vec, angle);
                            }
                        }
                    }
                }
            }

            GizmoMode::Scale => {
                // Scale mode: no handles yet; clear drag state so nothing fires.
                if self.input.button_just_released(MouseButton::Left) {
                    gizmo.dragging = false;
                }
            }
        }

        // Queue draw — position_matrix() strips entity scale so handles
        // are always the same size regardless of object dimensions.
        let mut draw = GizmoDraw::new(Mat4::from_translation(origin), gizmo.mode);
        draw.highlighted_axis = gizmo.highlighted_axis;
        draw.highlighted_plane = gizmo.highlighted_plane;
        draw.style = gizmo.style.clone();
        self.gizmos.push(draw);
    }

    /// Update a dedicated pivot-point gizmo.
    ///
    /// Call this from `draw_3d` alongside `update_gizmo` when you want to let
    /// the user move the rotation pivot independently.  The pivot gizmo always
    /// operates in `Translate` mode.  On each drag frame it adjusts
    /// `rotation_gizmo.pivot_offset` (local space) so that the pivot always
    /// follows the entity when it is translated.
    pub fn update_pivot_gizmo(
        &mut self,
        entity_handle: Handle,
        pivot_gizmo: &mut GizmoState,
        rotation_gizmo: &mut GizmoState,
    ) {
        // Keep pivot gizmo world-transform at the current pivot location.
        let pivot_pos = rotation_gizmo.effective_pivot();
        if let Some(tr) = self.world.transform(entity_handle) {
            let mut pivot_tr = tr;
            pivot_tr.position = pivot_pos;
            pivot_gizmo.update_world_transform(pivot_tr);
        }

        let (win_w, win_h) = (self.window_size.0 as f32, self.window_size.1 as f32);
        let (mx, my) = {
            let (px, py) = self.input.mouse_position();
            (px as f32, py as f32)
        };

        let eye = self.camera_eye;
        let target = self.camera_target;
        let fwd = if (target - eye).length() > 1e-6 {
            (target - eye).normalize()
        } else {
            Vec3::NEG_Z
        };
        let right_v = fwd.cross(Vec3::Y).normalize();
        let up_v = right_v.cross(fwd).normalize();
        let view = Mat4::look_at_rh(eye, target, up_v);
        let aspect = if win_h > 0.0 { win_w / win_h } else { 1.0 };
        let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 2000.0);
        let vp = proj * view;

        let project = |world: Vec3| -> Option<(f32, f32)> {
            let clip = vp * Vec4::new(world.x, world.y, world.z, 1.0);
            if clip.w <= 0.0 {
                return None;
            }
            let ndc_x = clip.x / clip.w;
            let ndc_y = clip.y / clip.w;
            Some((
                (ndc_x * 0.5 + 0.5) * win_w,
                (1.0 - (ndc_y * 0.5 + 0.5)) * win_h,
            ))
        };

        let arm_len = pivot_gizmo.style.arm_length;
        let origin = pivot_gizmo.world_transform.position;

        // Axis picking (translate only, no planes for pivot gizmo).
        if self.input.button_just_pressed(MouseButton::Left) {
            let mut best_axis: Option<Axis> = None;
            let mut best_dist = 24.0_f32;
            for &axis in &[Axis::X, Axis::Y, Axis::Z] {
                let tip = origin + axis_vector(axis) * arm_len;
                if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                    let dx = ts.0 - os.0;
                    let dy = ts.1 - os.1;
                    let len2 = dx * dx + dy * dy;
                    let dist = if len2 < 1e-4 {
                        let ex = mx - os.0;
                        let ey = my - os.1;
                        (ex * ex + ey * ey).sqrt()
                    } else {
                        let t = ((mx - os.0) * dx + (my - os.1) * dy) / len2;
                        let t = t.clamp(0.0, 1.0);
                        let cx = os.0 + t * dx - mx;
                        let cy = os.1 + t * dy - my;
                        (cx * cx + cy * cy).sqrt()
                    };
                    if dist < best_dist {
                        best_dist = dist;
                        best_axis = Some(axis);
                    }
                }
            }
            pivot_gizmo.highlighted_axis = best_axis;
            pivot_gizmo.highlighted_plane = None;
            pivot_gizmo.dragging = best_axis.is_some();
        }

        if self.input.button_just_released(MouseButton::Left) {
            pivot_gizmo.dragging = false;
        }

        if pivot_gizmo.dragging {
            if let Some(axis) = pivot_gizmo.highlighted_axis {
                let av = axis_vector(axis);
                let tip = origin + av * arm_len;
                if let (Some(os), Some(ts)) = (project(origin), project(tip)) {
                    let sx = ts.0 - os.0;
                    let sy = ts.1 - os.1;
                    let slen = (sx * sx + sy * sy).sqrt();
                    if slen > 1.0 {
                        let (dx, dy) = self.input.mouse_delta();
                        let screen_dot = (dx * sx + dy * sy) / slen;
                        let world_delta = screen_dot / slen * arm_len;
                        let offset_w = av * world_delta;

                        // Move the pivot offset in local space.
                        let local_delta =
                            rotation_gizmo.world_transform.rotation.inverse() * offset_w;
                        rotation_gizmo.pivot_offset += local_delta;

                        pivot_gizmo.world_transform.position += offset_w;
                    }
                }
            }
        }

        // Queue draw for pivot gizmo.
        let mut draw = GizmoDraw::new(Mat4::from_translation(origin), GizmoMode::Translate);
        draw.highlighted_axis = pivot_gizmo.highlighted_axis;
        draw.highlighted_plane = None;
        draw.style = pivot_gizmo.style.clone();
        self.gizmos.push(draw);
    }
}
