//! Hides the pointer while the desktop takes a silent Wayland screenshot.
//!
//! The Screenshot portal has no cursor option, and KDE Plasma always draws the
//! pointer into non-interactive captures. A Wayland client decides how the
//! pointer looks over its own surfaces, so an invisible layer-shell surface on
//! every output can show no pointer at all. Unlike a normal window it never
//! takes keyboard focus, so the captured windows keep their active look.
//!
//! This is best-effort. Desktops without layer-shell, such as GNOME, simply
//! capture as before; GNOME leaves the pointer out of silent captures anyway.

use std::{
    future::Future,
    thread,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_compositor::WlCompositor,
        wl_output::WlOutput,
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

/// How long to wait for the pointer to enter one of the surfaces. An open menu
/// can hold the pointer, and then the capture has to go ahead regardless.
const ENTER_TIMEOUT: Duration = Duration::from_millis(400);
/// The surfaces swallow clicks, and the portal may answer a silent request with
/// a permission dialog. Never cover that dialog for longer than this.
const MAX_HIDDEN: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(4);

/// Runs `capture` while the pointer is hidden, or normally if it cannot be.
pub(crate) async fn with_hidden_pointer<T>(capture: impl Future<Output = T>) -> T {
    let Some(mut guard) = PointerGuard::hide() else {
        return capture.await;
    };
    let keep_hidden = async move {
        let started = Instant::now();
        // Crossing to another output enters a new surface, which needs its own
        // answer to stay without a pointer.
        while started.elapsed() < MAX_HIDDEN && guard.pump().is_some() {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    };
    tokio::pin!(capture);
    tokio::select! {
        result = &mut capture => return result,
        () = keep_hidden => {}
    }
    capture.await
}

/// Dropping this closes the connection, which removes the surfaces and gives
/// the pointer back to the window below.
struct PointerGuard {
    queue: EventQueue<State>,
    state: State,
}

struct State {
    buffer: WlBuffer,
    surfaces: Vec<Surface>,
    pointer_hidden: bool,
}

struct Surface {
    surface: WlSurface,
    viewport: WpViewport,
}

impl PointerGuard {
    fn hide() -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
        let handle = queue.handle();
        let layer_shell: ZwlrLayerShellV1 = globals.bind(&handle, 1..=1, ()).ok()?;
        let compositor: WlCompositor = globals.bind(&handle, 1..=4, ()).ok()?;
        let viewporter: WpViewporter = globals.bind(&handle, 1..=1, ()).ok()?;
        let pixels: WpSinglePixelBufferManagerV1 = globals.bind(&handle, 1..=1, ()).ok()?;

        let mut surfaces = Vec::new();
        for global in globals.contents().clone_list() {
            if global.interface == WlSeat::interface().name {
                globals
                    .registry()
                    .bind::<WlSeat, _, _>(global.name, 1, &handle, ());
            } else if global.interface == WlOutput::interface().name {
                let output: WlOutput = globals.registry().bind(global.name, 1, &handle, ());
                let surface = compositor.create_surface(&handle, ());
                let viewport = viewporter.get_viewport(&surface, &handle, ());
                let layer = layer_shell.get_layer_surface(
                    &surface,
                    Some(&output),
                    Layer::Overlay,
                    "pixelkit-hide-cursor".into(),
                    &handle,
                    surfaces.len(),
                );
                layer.set_anchor(Anchor::all());
                // Cover panels too instead of making room for them.
                layer.set_exclusive_zone(-1);
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                surface.commit();
                surfaces.push(Surface { surface, viewport });
            }
        }
        let state = State {
            buffer: pixels.create_u32_rgba_buffer(0, 0, 0, 0, &handle, ()),
            surfaces,
            pointer_hidden: false,
        };
        let mut guard = Self { queue, state };

        let deadline = Instant::now() + ENTER_TIMEOUT;
        while !guard.state.pointer_hidden {
            if Instant::now() >= deadline {
                return None;
            }
            guard.pump()?;
            thread::sleep(POLL_INTERVAL);
        }
        // The compositor has applied the empty cursor once this returns.
        guard.queue.roundtrip(&mut guard.state).ok()?;
        Some(guard)
    }

    /// Handles pending events without blocking. `None` means the connection is
    /// no longer usable.
    fn pump(&mut self) -> Option<()> {
        self.queue.dispatch_pending(&mut self.state).ok()?;
        self.queue.flush().ok()?;
        if let Some(events) = self.queue.prepare_read() {
            match events.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return None,
            }
        }
        self.queue.dispatch_pending(&mut self.state).ok()?;
        self.queue.flush().ok()
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwlr_layer_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        else {
            return;
        };
        layer.ack_configure(serial);
        let (Ok(width), Ok(height)) = (i32::try_from(width), i32::try_from(height)) else {
            return;
        };
        if width == 0 || height == 0 {
            return;
        }
        let Surface { surface, viewport } = &state.surfaces[*index];
        viewport.set_destination(width, height);
        surface.attach(Some(&state.buffer), 0, 0);
        surface.damage(0, 0, width, height);
        surface.commit();
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
            && capabilities.contains(wl_seat::Capability::Pointer)
        {
            seat.get_pointer(handle, ());
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Enter { serial, .. } = event {
            pointer.set_cursor(serial, None, 0, 0);
            state.pointer_hidden = true;
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpSinglePixelBufferManagerV1);
delegate_noop!(State: ZwlrLayerShellV1);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlOutput);
delegate_noop!(State: ignore WlSurface);
