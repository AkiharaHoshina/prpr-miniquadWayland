#![allow(dead_code)]

mod libwayland_client;
mod libwayland_egl;

mod decorations;
mod extensions;
mod shm;

use libwayland_client::*;
use libwayland_egl::*;

use crate::{
    event::EventHandler,
    native::{
        egl, linux_wayland::extensions::wayland_protocol::wl_touch_interface, NativeDisplayData,
    },
    Context, GraphicsContext,
};

pub(crate) struct WaylandDisplay {
    client: LibWaylandClient,
    // this is libwayland-egl.so, a library with ~4 functions
    // not the libEGL.so(which will be loaded, but not here)
    egl: LibWaylandEgl,
    compositor: *mut wl_compositor,
    subcompositor: *mut wl_subcompositor,
    xdg_toplevel: *mut extensions::xdg_shell::xdg_toplevel,
    xdg_wm_base: *mut extensions::xdg_shell::xdg_wm_base,
    surface: *mut wl_surface,
    decoration_manager: *mut extensions::xdg_decoration::zxdg_decoration_manager_v1,
    viewporter: *mut extensions::viewporter::wp_viewporter,
    shm: *mut wl_shm,
    seat: *mut wl_seat,

    egl_window: *mut wl_egl_window,
    pointer: *mut wl_pointer,
    keyboard: *mut wl_keyboard,
    focused_window: *mut wl_surface,
    //xkb_state: xkb::XkbState,
    decorations: Option<decorations::Decorations>,
    closed: bool,

    mouse_x: f32,
    mouse_y: f32,
    touch_points: [(f32, f32); 16],

    data: NativeDisplayData,
}

impl crate::native::NativeDisplay for WaylandDisplay {
    fn screen_size(&self) -> (f32, f32) {
        (self.data.screen_width as _, self.data.screen_height as _)
    }
    fn dpi_scale(&self) -> f32 {
        self.data.dpi_scale
    }
    fn high_dpi(&self) -> bool {
        self.data.high_dpi
    }
    fn order_quit(&mut self) {
        self.data.quit_ordered = true;
    }
    fn request_quit(&mut self) {
        self.data.quit_requested = true;
    }
    fn cancel_quit(&mut self) {
        self.data.quit_requested = false;
    }

    fn set_cursor_grab(&mut self, _grab: bool) {}
    fn show_mouse(&mut self, _shown: bool) {}
    fn set_mouse_cursor(&mut self, _cursor_icon: crate::CursorIcon) {}
    fn set_window_size(&mut self, _new_width: u32, _new_height: u32) {}
    fn set_fullscreen(&mut self, _fullscreen: bool) {}
    fn clipboard_get(&mut self) -> Option<String> {
        None
    }
    fn clipboard_set(&mut self, _data: &str) {}
    fn as_any(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// A thing to pass around within *void pointer of wayland's event handler
struct WaylandPayload {
    display: WaylandDisplay,
    context: Option<GraphicsContext>,
    event_handler: Option<Box<dyn EventHandler>>,
}

impl WaylandPayload {
    pub fn context(
        &mut self,
    ) -> Option<(&mut GraphicsContext, &mut Option<Box<dyn EventHandler>>)> {
        if let Some(ref mut ctx) = self.context {
            Some((ctx.with_display(&mut self.display), &mut self.event_handler))
        } else {
            None // 如果还没初始化，温和地返回 None
        }
    }
}

#[macro_export]
macro_rules! wl_request_constructor {
    ($libwayland:expr, $instance:expr, $request_name:expr, $interface:expr) => {
        wl_request_constructor!($libwayland, $instance, $request_name, $interface, ())
    };

    ($libwayland:expr, $instance:expr, $request_name:expr, $interface:expr, $($arg:expr),*) => {{
        let id: *mut wl_proxy;

        id = ($libwayland.wl_proxy_marshal_constructor)(
            $instance as _,
            $request_name,
            $interface as _,
            std::ptr::null_mut::<std::ffi::c_void>(),
            $($arg,)*
        );

        id as *mut _
    }};
}

#[macro_export]
macro_rules! wl_request {
    ($libwayland:expr, $instance:expr, $request_name:expr) => {
        wl_request!($libwayland, $instance, $request_name, ())
    };

    ($libwayland:expr, $instance:expr, $request_name:expr, $($arg:expr),*) => {{
        ($libwayland.wl_proxy_marshal)(
            $instance as _,
            $request_name,
            $($arg,)*
        )
    }};
}

static mut SEAT_LISTENER: wl_seat_listener = wl_seat_listener {
    capabilities: Some(seat_handle_capabilities),
    name: Some(seat_handle_name),
};

//unsafe extern "C" fn seat_handle_capabilities(
//    _data: *mut std::ffi::c_void,
//    _seat: *mut wl_seat,
//    _caps: wl_seat_capability,
//) {
//}

unsafe extern "C" fn seat_handle_capabilities(
    data: *mut std::ffi::c_void,
    _seat: *mut wl_seat,
    _caps: wl_seat_capability,
) {
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    let caps = _caps as u32;

    if (caps & wl_seat_capability_WL_SEAT_CAPABILITY_POINTER) != 0 {
        let pointer: *mut wl_pointer = unsafe {
            (payload.display.client.wl_proxy_marshal_constructor)(
                _seat as _,
                0, // WL_SEAT_GET_POINTER
                &crate::native::linux_wayland::extensions::wayland_protocol::wl_pointer_interface
                    as *const _ as *mut _,
                std::ptr::null_mut::<std::ffi::c_void>(),
            ) as _
        };

        unsafe {
            (payload.display.client.wl_proxy_add_listener)(
                pointer as _,
                &POINTER_LISTENER as *const _ as *mut _,
                data,
            );
        }
    }

    if (caps & wl_seat_capability_WL_SEAT_CAPABILITY_TOUCH) != 0 {
        let touch: *mut wl_touch = unsafe {
            (payload.display.client.wl_proxy_marshal_constructor)(
                _seat as _,
                2, // WL_SEAT_GET_TOUCH
                &wl_touch_interface as *const _ as *mut _,
                std::ptr::null_mut::<std::ffi::c_void>(),
            ) as _
        };

        unsafe {
            (payload.display.client.wl_proxy_add_listener)(
                touch as _,
                &TOUCH_LISTENER as *const _ as *mut _,
                data,
            );
        }
    }
}

// 定义静态的 touch 监听器
static mut TOUCH_LISTENER: wl_touch_listener = wl_touch_listener {
    down: Some(touch_handle_down),
    up: Some(touch_handle_up),
    motion: Some(touch_handle_motion),
    frame: Some(touch_handle_frame),
    cancel: Some(touch_handle_cancel),
    shape: Some(touch_handle_shape),
    orientation: Some(touch_handle_orientation),
};

// Wayland 的定点数转换宏/函数 (如果库里没有，可以自己手写：fixed as f64 / 256.0)
fn wl_fixed_to_double(f: i32) -> f64 {
    (f as f64) / 256.0
}

use crate::event::{MouseButton, TouchPhase};

macro_rules! invoke_handler {
    ($payload:expr, $method:ident $(, $args:expr)*) => {
        if let Some((mut context, handler_opt)) = $payload.context() {
            if let Some(handler) = handler_opt.as_mut() {
                handler.$method(&mut context $(, $args)*);
            }
        }
    };
}

unsafe extern "C" fn touch_handle_down(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _serial: u32,
    time: u32,
    _surface: *mut wl_surface,
    id: i32,
    x_w: i32, // wl_fixed_t
    y_w: i32, // wl_fixed_t
) {
    let x = wl_fixed_to_double(x_w) as f32;
    let y = wl_fixed_to_double(y_w) as f32;
    println!("touch_handle_down: x={x}, y={y}");
    let payload = &mut *(data as *mut WaylandPayload);
    if (id as usize) < payload.display.touch_points.len() {
        payload.display.touch_points[id as usize] = (x, y);
    }
    invoke_handler!(
        payload,
        touch_event,
        TouchPhase::Started,
        id as u64,
        x,
        y,
        (time as f64) / 1000.0
    );
}

unsafe extern "C" fn touch_handle_up(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _serial: u32,
    time: u32,
    id: i32,
) {
    println!("touch_handle_up");
    let payload = &mut *(data as *mut WaylandPayload);
    let (x, y) = if (id as usize) < payload.display.touch_points.len() {
        payload.display.touch_points[id as usize]
    } else {
        (0.0, 0.0)
    };
    invoke_handler!(
        payload,
        touch_event,
        TouchPhase::Ended,
        id as u64,
        x,
        y,
        (time as f64) / 1000.0
    );
}

unsafe extern "C" fn touch_handle_motion(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    time: u32,
    id: i32,
    x_w: i32, // wl_fixed_t
    y_w: i32, // wl_fixed_t
) {
    let x = wl_fixed_to_double(x_w) as f32;
    let y = wl_fixed_to_double(y_w) as f32;
    println!("touch_handle_motion: x={x}, y={y}");
    let payload = &mut *(data as *mut WaylandPayload);
    if (id as usize) < payload.display.touch_points.len() {
        payload.display.touch_points[id as usize] = (x, y);
    }
    invoke_handler!(
        payload,
        touch_event,
        TouchPhase::Moved,
        id as u64,
        x,
        y,
        (time as f64) / 1000.0
    );
}

unsafe extern "C" fn touch_handle_frame(_data: *mut std::ffi::c_void, _touch: *mut wl_touch) {
    println!("touch_handle_frame");
    // Wayland 特有的帧同步。多指同时按下时，先发几个 down，再发一个 frame。
    // 如果 miniquad 底层有 flush_events 之类的需求，在这里调用。没有可以直接留空。
}

unsafe extern "C" fn touch_handle_cancel(data: *mut std::ffi::c_void, _touch: *mut wl_touch) {
    println!("touch_handle_cancel");
    let payload = &mut *(data as *mut WaylandPayload);
    invoke_handler!(
        payload,
        touch_event,
        TouchPhase::Cancelled,
        0,
        0.0,
        0.0,
        0.0
    );
}

unsafe extern "C" fn touch_handle_shape(
    _data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _id: i32,
    _major: i32,
    _minor: i32,
) {
    println!("touch_handle_shape");
}

unsafe extern "C" fn touch_handle_orientation(
    _data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _id: i32,
    _orientation: i32,
) {
    println!("touch_handle_orientation");
}

unsafe extern "C" fn pointer_handle_enter(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _serial: u32,
    _surface: *mut wl_surface,
    x_w: i32,
    y_w: i32,
) {
    let x = wl_fixed_to_double(x_w) as f32;
    let y = wl_fixed_to_double(y_w) as f32;
    // TODO: miniquad 鼠标进入窗口
    println!("pointer_handle_enter x={x}, y={y}");
}
unsafe extern "C" fn pointer_handle_leave(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _serial: u32,
    _surface: *mut wl_surface,
) {
    println!("pointer_handle_leave");
}
unsafe extern "C" fn pointer_handle_motion(
    data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _time: u32,
    x_w: i32,
    y_w: i32,
) {
    let x = wl_fixed_to_double(x_w) as f32;
    let y = wl_fixed_to_double(y_w) as f32;
    println!("Mouse motion: {x}, {y}");
    let payload = &mut *(data as *mut WaylandPayload);
    payload.display.mouse_x = x;
    payload.display.mouse_y = y;
    invoke_handler!(payload, mouse_motion_event, x, y);
}
unsafe extern "C" fn pointer_handle_button(
    data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _serial: u32,
    _time: u32,
    button: u32,
    state: u32,
) {
    println!("Mouse button: {button}, state: {state}");
    let payload = &mut *(data as *mut WaylandPayload);
    let x = payload.display.mouse_x;
    let y = payload.display.mouse_y;
    let mb = match button {
        272 => MouseButton::Left,
        273 => MouseButton::Right,
        274 => MouseButton::Middle,
        _ => MouseButton::Unknown,
    };
    if state == 1 {
        invoke_handler!(payload, mouse_button_down_event, mb, x, y);
    } else {
        invoke_handler!(payload, mouse_button_up_event, mb, x, y);
    }
}
unsafe extern "C" fn pointer_handle_axis(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _time: u32,
    _axis: u32,
    _value: i32,
) {
    println!("pointer_handle_axis");
}
unsafe extern "C" fn pointer_handle_frame(_data: *mut std::ffi::c_void, _pointer: *mut wl_pointer) {
    println!("pointer_handle_frame");
}
unsafe extern "C" fn pointer_handle_axis_source(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _axis_source: u32,
) {
    println!("pointer_handle_axis_source");
}
unsafe extern "C" fn pointer_handle_axis_stop(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _time: u32,
    _axis: u32,
) {
    println!("pointer_handle_axis_stop");
}
unsafe extern "C" fn pointer_handle_axis_discrete(
    _data: *mut std::ffi::c_void,
    _pointer: *mut wl_pointer,
    _axis: u32,
    _discrete: i32,
) {
    println!("pointer_handle_axis_discrete");
}

static mut POINTER_LISTENER: wl_pointer_listener = wl_pointer_listener {
    enter: Some(pointer_handle_enter),
    leave: Some(pointer_handle_leave),
    motion: Some(pointer_handle_motion),
    button: Some(pointer_handle_button),
    axis: Some(pointer_handle_axis),
    frame: Some(pointer_handle_frame),
    axis_source: Some(pointer_handle_axis_source),
    axis_stop: Some(pointer_handle_axis_stop),
    axis_discrete: Some(pointer_handle_axis_discrete),
};

extern "C" fn seat_handle_name(
    _data: *mut std::ffi::c_void,
    _seat: *mut wl_seat,
    _name: *const ::std::os::raw::c_char,
) {
}

unsafe extern "C" fn registry_add_object(
    data: *mut std::ffi::c_void,
    registry: *mut wl_registry,
    name: u32,
    interface: *const ::std::os::raw::c_char,
    version: u32,
) {
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    let display = &mut payload.display;

    let interface = std::ffi::CStr::from_ptr(interface).to_str().unwrap();
    println!("{:?}", interface);
    match interface {
        "wl_compositor" => {
            display.compositor = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_compositor_interface,
                1,
            ) as _;
        }
        "wl_subcompositor" => {
            display.subcompositor = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_subcompositor_interface,
                1,
            ) as _;
        }
        "xdg_wm_base" => {
            display.xdg_wm_base = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::xdg_shell::xdg_wm_base_interface,
                1,
            ) as _;
        }
        "zxdg_decoration_manager" => {
            display.decoration_manager = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::xdg_decoration::zxdg_decoration_manager_v1_interface,
                1,
            ) as _;
        }
        "wp_viewporter" => {
            display.viewporter = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::viewporter::wp_viewporter_interface,
                1,
            ) as _;
        }
        "wl_shm" => {
            display.shm =
                display
                    .client
                    .wl_registry_bind(registry, name, display.client.wl_shm_interface, 1)
                    as _;
        }
        "wl_seat" => {
            let seat_version = 7.min(version);
            display.seat = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_seat_interface,
                seat_version,
            ) as _;
            (display.client.wl_proxy_add_listener)(
                display.seat as _,
                &SEAT_LISTENER as *const _ as _,
                data,
            );
        }

        _ => {}
    }
}

unsafe extern "C" fn registry_remove_object(
    _data: *mut std::ffi::c_void,
    _registry: *mut wl_registry,
    _name: u32,
) {
}

unsafe extern "C" fn xdg_surface_handle_configure(
    data: *mut std::ffi::c_void,
    xdg_surface: *mut extensions::xdg_shell::xdg_surface,
    serial: u32,
) {
    assert!(!data.is_null());
    let payload: &mut WaylandPayload = &mut *(data as *mut _);

    wl_request!(
        payload.display.client,
        xdg_surface,
        extensions::xdg_shell::xdg_surface::ack_configure,
        serial
    );
    wl_request!(
        payload.display.client,
        payload.display.surface,
        WL_SURFACE_COMMIT
    );
}

unsafe extern "C" fn xdg_toplevel_handle_close(
    data: *mut std::ffi::c_void,
    _xdg_toplevel: *mut extensions::xdg_shell::xdg_toplevel,
) {
    assert!(!data.is_null());
    let mut payload: &mut WaylandPayload = &mut *(data as *mut _);

    payload.display.closed = true;
}

unsafe extern "C" fn xdg_toplevel_handle_configure(
    data: *mut std::ffi::c_void,
    _toplevel: *mut extensions::xdg_shell::xdg_toplevel,
    width: i32,
    height: i32,
    _states: *mut wl_array,
) {
    assert!(!data.is_null());
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    let display = &mut payload.display;

    if width != 0 && height != 0 {
        // --- 修复点 1: 只有 egl_window 非空时才 resize ---
        if !display.egl_window.is_null() {
            let (egl_w, egl_h) = if display.decorations.is_some() {
                (
                    width - decorations::Decorations::WIDTH * 2,
                    height - decorations::Decorations::BAR_HEIGHT - decorations::Decorations::WIDTH,
                )
            } else {
                (width, height)
            };
            (display.egl.wl_egl_window_resize)(display.egl_window, egl_w, egl_h, 0, 0);
        }

        // 更新逻辑大小是安全的
        display.data.screen_width = width;
        display.data.screen_height = height;

        if let Some(ref decorations) = display.decorations {
            decorations.resize(&mut display.client, width, height);
        }

        // --- 修复点 2: 同样对 event_handler 进行防护 ---
        // 早期配置时 event_handler 可能还没被 f(context) 创建出来
        drop(display);
        if let Some((mut context, Some(event_handler))) = payload.context() {
            event_handler.resize_event(&mut context, width as f32, height as f32);
        } else {
        }
    }
}

pub fn run<F>(conf: &crate::conf::Conf, f: &mut Option<F>) -> Option<()>
where
    F: 'static + FnOnce(&mut Context) -> Box<dyn EventHandler>,
{
    unsafe {
        let client = LibWaylandClient::try_load()?;
        let egl = LibWaylandEgl::try_load()?;

        let wdisplay = (client.wl_display_connect)(std::ptr::null_mut());
        if wdisplay.is_null() {
            println!("Failed to connect to Wayland payload.display.");
            return None;
        }

        let registry: *mut wl_proxy = wl_request_constructor!(
            client,
            wdisplay,
            WL_DISPLAY_GET_REGISTRY,
            client.wl_registry_interface
        );
        assert!(!registry.is_null());

        let registry_listener = wl_registry_listener {
            global: Some(registry_add_object),
            global_remove: Some(registry_remove_object),
        };

        let display = WaylandDisplay {
            client,
            egl,
            compositor: std::ptr::null_mut(),
            subcompositor: std::ptr::null_mut(),
            xdg_toplevel: std::ptr::null_mut(),
            xdg_wm_base: std::ptr::null_mut(),
            surface: std::ptr::null_mut(),
            decoration_manager: std::ptr::null_mut(),
            viewporter: std::ptr::null_mut(),
            shm: std::ptr::null_mut(),
            seat: std::ptr::null_mut(),
            egl_window: std::ptr::null_mut(),
            pointer: std::ptr::null_mut(),
            keyboard: std::ptr::null_mut(),
            focused_window: std::ptr::null_mut(),
            //xkb_state: xkb::XkbState::new(),
            decorations: None,
            closed: false,
            mouse_x: 0.0,
            mouse_y: 0.0,
            touch_points: [(0.0, 0.0); 16],
            data: Default::default(),
        };
        let mut payload = WaylandPayload {
            display,
            context: None,
            event_handler: None,
        };
        (payload.display.client.wl_proxy_add_listener)(
            registry,
            &registry_listener as *const _ as _,
            &mut payload as *mut _ as _,
        );
        (payload.display.client.wl_display_roundtrip)(wdisplay);

        assert!(payload.display.compositor.is_null() == false);
        assert!(payload.display.xdg_wm_base.is_null() == false);
        assert!(payload.display.subcompositor.is_null() == false);
        assert!(payload.display.seat.is_null() == false);

        if payload.display.decoration_manager.is_null() {
            println!("Decoration manager not found, will draw fallback decorations");
        }

        let mut libegl = egl::LibEgl::try_load()?;
        let (context, config, egl_display) = egl::create_egl_context(
            &mut libegl,
            wdisplay as *mut _,
            conf.platform.framebuffer_alpha,
        )
        .unwrap();

        payload.display.surface = wl_request_constructor!(
            payload.display.client,
            payload.display.compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            payload.display.client.wl_surface_interface
        );
        assert!(payload.display.surface.is_null() == false);

        let xdg_surface: *mut extensions::xdg_shell::xdg_surface = wl_request_constructor!(
            payload.display.client,
            payload.display.xdg_wm_base,
            extensions::xdg_shell::xdg_wm_base::get_xdg_surface,
            &extensions::xdg_shell::xdg_surface_interface,
            payload.display.surface
        );
        assert!(xdg_surface.is_null() == false);

        let xdg_surface_listener = extensions::xdg_shell::xdg_surface_listener {
            configure: Some(xdg_surface_handle_configure),
        };

        (payload.display.client.wl_proxy_add_listener)(
            xdg_surface as _,
            &xdg_surface_listener as *const _ as _,
            &mut payload as *mut _ as _,
        );

        payload.display.xdg_toplevel = wl_request_constructor!(
            payload.display.client,
            xdg_surface,
            extensions::xdg_shell::xdg_surface::get_toplevel,
            &extensions::xdg_shell::xdg_toplevel_interface
        );
        assert!(payload.display.xdg_toplevel.is_null() == false);

        let xdg_toplevel_listener = extensions::xdg_shell::xdg_toplevel_listener {
            configure: Some(xdg_toplevel_handle_configure),
            close: Some(xdg_toplevel_handle_close),
        };

        (payload.display.client.wl_proxy_add_listener)(
            payload.display.xdg_toplevel as _,
            &xdg_toplevel_listener as *const _ as _,
            &mut payload as *mut _ as _,
        );

        wl_request!(
            payload.display.client,
            payload.display.surface,
            WL_SURFACE_COMMIT
        );
        (payload.display.client.wl_display_roundtrip)(wdisplay);

        payload.display.egl_window = (payload.display.egl.wl_egl_window_create)(
            payload.display.surface as _,
            conf.window_width as _,
            conf.window_height as _,
        );

        let egl_surface = (libegl.eglCreateWindowSurface.unwrap())(
            egl_display,
            config,
            payload.display.egl_window as _,
            std::ptr::null_mut(),
        );

        if egl_surface == /* EGL_NO_SURFACE  */ std::ptr::null_mut() {
            panic!("surface creation failed");
        }
        if (libegl.eglMakeCurrent.unwrap())(egl_display, egl_surface, egl_surface, context) == 0 {
            panic!("eglMakeCurrent failed");
        }

        crate::native::gl::load_gl_funcs(|proc| {
            let name = std::ffi::CString::new(proc).unwrap();
            libegl.eglGetProcAddress.expect("non-null function pointer")(name.as_ptr() as _)
        });

        if payload.display.decoration_manager.is_null() == false {
            let server_decoration: *mut extensions::xdg_decoration::zxdg_toplevel_decoration_v1 = wl_request_constructor!(
                payload.display.client,
                payload.display.decoration_manager,
                extensions::xdg_decoration::zxdg_decoration_manager_v1::get_toplevel_decoration,
                &extensions::xdg_decoration::zxdg_toplevel_decoration_v1_interface,
                payload.display.xdg_toplevel
            );
            assert!(server_decoration.is_null() == false);

            wl_request!(
                payload.display.client,
                server_decoration,
                extensions::xdg_decoration::zxdg_toplevel_decoration_v1::set_mode,
                extensions::xdg_decoration::ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE
            );
        } else {
            payload.display.decorations = Some(decorations::Decorations::new(
                &mut payload.display,
                conf.window_width,
                conf.window_height,
            ));
        }

        payload.context = Some(crate::GraphicsContext::new(false));
        payload.display.data.screen_width = conf.window_width;
        payload.display.data.screen_height = conf.window_height;

        let event_handler = (f.take().unwrap())(&mut payload.context().unwrap().0);
        payload.event_handler = Some(event_handler);

        while payload.display.closed == false {
            (payload.display.client.wl_display_dispatch_pending)(wdisplay);

            if let Some((mut context, Some(event_handler))) = payload.context() {
                // let (mut context, event_handler) = payload.context().unwrap();
                event_handler.as_mut().update(&mut context);
                event_handler.as_mut().draw(&mut context);

                (libegl.eglSwapBuffers.unwrap())(egl_display, egl_surface);
            }
        }
    }

    Some(())
}
