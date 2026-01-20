//! Graphics protocol support (Sixel, Kitty, iTerm2)

use std::os::raw::{c_int, c_void};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsProtocol {
    Sixel = 1,
    Kitty = 2,
    ITerm2 = 3,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GraphicsData {
    pub protocol: GraphicsProtocol,
    pub data: *const u8,
    pub len: usize,
    pub width: c_int,
    pub height: c_int,
}

#[derive(Debug, Clone, Copy, Default)]
struct SixelParams {
    aspect_ratio: Option<c_int>,
    background_mode: Option<c_int>,
    horizontal_grid_size: Option<c_int>,
}

#[derive(Debug, Clone, Copy, Default)]
struct KittyParams {
    action: Option<c_int>,
    format: Option<c_int>,
    width: Option<c_int>,
    height: Option<c_int>,
}

#[derive(Debug, Clone, Default)]
struct ITerm2Params {
    name: Option<String>,
    width: Option<String>,
    height: Option<String>,
    inline: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphicsCallbacks {
    pub render: Option<unsafe extern "C" fn(*const GraphicsData, *mut c_void) -> c_int>,
}

pub struct GraphicsState {
    pub callbacks: Option<*const GraphicsCallbacks>,
    pub cbdata: *mut c_void,
    pub enabled: bool,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            callbacks: None,
            cbdata: std::ptr::null_mut(),
            enabled: false,
        }
    }
}

impl GraphicsState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_callbacks(&mut self, callbacks: *const GraphicsCallbacks, user: *mut c_void) {
        self.callbacks = if callbacks.is_null() {
            None
        } else {
            Some(callbacks)
        };
        self.cbdata = user;
    }

    pub fn handle_sixel(&mut self, data: &[u8]) -> bool {
        if !self.enabled {
            return false;
        }

        let _params = Self::parse_sixel_params(data);

        if let Some(callbacks_ptr) = self.callbacks {
            unsafe {
                if let Some(render) = (*callbacks_ptr).render {
                    let gfx_data = GraphicsData {
                        protocol: GraphicsProtocol::Sixel,
                        data: data.as_ptr(),
                        len: data.len(),
                        width: 0,
                        height: 0,
                    };
                    return render(&gfx_data, self.cbdata) != 0;
                }
            }
        }
        false
    }

    fn parse_sixel_params(data: &[u8]) -> SixelParams {
        let mut params = SixelParams::default();

        if data.is_empty() {
            return params;
        }

        let mut i = 0;
        let mut param_values = Vec::new();
        let mut current_num = 0;
        let mut has_num = false;

        while i < data.len() {
            let ch = data[i];

            if ch >= b'0' && ch <= b'9' {
                current_num = current_num * 10 + (ch - b'0') as c_int;
                has_num = true;
            } else if ch == b';' {
                param_values.push(if has_num { Some(current_num) } else { None });
                current_num = 0;
                has_num = false;
            } else {
                break;
            }

            i += 1;
        }

        if has_num {
            param_values.push(Some(current_num));
        }

        if !param_values.is_empty() {
            params.aspect_ratio = param_values[0];
        }
        if param_values.len() > 1 {
            params.background_mode = param_values[1];
        }
        if param_values.len() > 2 {
            params.horizontal_grid_size = param_values[2];
        }

        params
    }

    pub fn handle_kitty(&mut self, data: &[u8]) -> bool {
        if !self.enabled {
            return false;
        }

        let params = Self::parse_kitty_params(data);

        if let Some(callbacks_ptr) = self.callbacks {
            unsafe {
                if let Some(render) = (*callbacks_ptr).render {
                    let gfx_data = GraphicsData {
                        protocol: GraphicsProtocol::Kitty,
                        data: data.as_ptr(),
                        len: data.len(),
                        width: params.width.unwrap_or(0),
                        height: params.height.unwrap_or(0),
                    };
                    return render(&gfx_data, self.cbdata) != 0;
                }
            }
        }
        false
    }

    fn parse_kitty_params(data: &[u8]) -> KittyParams {
        let mut params = KittyParams::default();

        if data.is_empty() {
            return params;
        }

        let mut i = 0;
        let mut key = String::new();
        let mut value = String::new();
        let mut in_value = false;

        while i < data.len() {
            let ch = data[i] as char;

            if ch == '=' {
                in_value = true;
            } else if ch == ',' || ch == ';' {
                if !key.is_empty() {
                    Self::apply_kitty_param(&mut params, &key, &value);
                }
                key.clear();
                value.clear();
                in_value = false;
            } else if in_value {
                value.push(ch);
            } else if ch.is_alphanumeric() {
                key.push(ch);
            } else {
                break;
            }

            i += 1;
        }

        if !key.is_empty() {
            Self::apply_kitty_param(&mut params, &key, &value);
        }

        params
    }

    fn apply_kitty_param(params: &mut KittyParams, key: &str, value: &str) {
        let val = value.parse::<c_int>().ok();

        match key {
            "a" => params.action = val,
            "f" => params.format = val,
            "w" => params.width = val,
            "h" => params.height = val,
            _ => {}
        }
    }

    pub fn handle_iterm2(&mut self, data: &[u8]) -> bool {
        if !self.enabled {
            return false;
        }

        let _params = Self::parse_iterm2_params(data);

        if let Some(callbacks_ptr) = self.callbacks {
            unsafe {
                if let Some(render) = (*callbacks_ptr).render {
                    let gfx_data = GraphicsData {
                        protocol: GraphicsProtocol::ITerm2,
                        data: data.as_ptr(),
                        len: data.len(),
                        width: 0,
                        height: 0,
                    };
                    return render(&gfx_data, self.cbdata) != 0;
                }
            }
        }
        false
    }

    fn parse_iterm2_params(data: &[u8]) -> ITerm2Params {
        let mut params = ITerm2Params::default();

        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => return params,
        };

        for part in s.split(';') {
            if let Some(eq_pos) = part.find('=') {
                let key = &part[..eq_pos];
                let value = &part[eq_pos + 1..];

                match key {
                    "name" => params.name = Some(value.to_string()),
                    "width" => params.width = Some(value.to_string()),
                    "height" => params.height = Some(value.to_string()),
                    "inline" => params.inline = value == "1",
                    _ => {}
                }
            }
        }

        params
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_graphics_set_callbacks(
    state: *mut crate::state::VTermState,
    callbacks: *const GraphicsCallbacks,
    user: *mut c_void,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).graphics.set_callbacks(callbacks, user);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_graphics_enable(state: *mut crate::state::VTermState, enabled: c_int) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).graphics.enabled = enabled != 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{vterm_obtain_state, VTerm};
    use std::ptr;

    #[test]
    fn test_graphics_state_new() {
        let state = GraphicsState::new();
        assert!(!state.enabled);
        assert!(state.callbacks.is_none());
    }

    #[test]
    fn test_sixel_params_empty() {
        let params = GraphicsState::parse_sixel_params(b"");
        assert_eq!(params.aspect_ratio, None);
        assert_eq!(params.background_mode, None);
        assert_eq!(params.horizontal_grid_size, None);
    }

    #[test]
    fn test_sixel_params_single() {
        let params = GraphicsState::parse_sixel_params(b"7");
        assert_eq!(params.aspect_ratio, Some(7));
        assert_eq!(params.background_mode, None);
    }

    #[test]
    fn test_sixel_params_multiple() {
        let params = GraphicsState::parse_sixel_params(b"1;2;100");
        assert_eq!(params.aspect_ratio, Some(1));
        assert_eq!(params.background_mode, Some(2));
        assert_eq!(params.horizontal_grid_size, Some(100));
    }

    #[test]
    fn test_sixel_params_with_data() {
        let params = GraphicsState::parse_sixel_params(b"1;1;100#0;2;0;0;0");
        assert_eq!(params.aspect_ratio, Some(1));
        assert_eq!(params.background_mode, Some(1));
        assert_eq!(params.horizontal_grid_size, Some(100));
    }

    #[test]
    fn test_kitty_params_empty() {
        let params = GraphicsState::parse_kitty_params(b"");
        assert_eq!(params.action, None);
        assert_eq!(params.format, None);
    }

    #[test]
    fn test_kitty_params_single() {
        let params = GraphicsState::parse_kitty_params(b"a=t");
        assert_eq!(params.action, None);
    }

    #[test]
    fn test_kitty_params_numeric() {
        let params = GraphicsState::parse_kitty_params(b"a=1,f=24");
        assert_eq!(params.action, Some(1));
        assert_eq!(params.format, Some(24));
    }

    #[test]
    fn test_kitty_params_dimensions() {
        let params = GraphicsState::parse_kitty_params(b"a=1,f=24,w=800,h=600");
        assert_eq!(params.action, Some(1));
        assert_eq!(params.format, Some(24));
        assert_eq!(params.width, Some(800));
        assert_eq!(params.height, Some(600));
    }

    #[test]
    fn test_iterm2_params_empty() {
        let params = GraphicsState::parse_iterm2_params(b"");
        assert_eq!(params.name, None);
        assert!(!params.inline);
    }

    #[test]
    fn test_iterm2_params_basic() {
        let params = GraphicsState::parse_iterm2_params(b"name=test.png;inline=1");
        assert_eq!(params.name, Some("test.png".to_string()));
        assert!(params.inline);
    }

    #[test]
    fn test_iterm2_params_dimensions() {
        let params =
            GraphicsState::parse_iterm2_params(b"name=img.jpg;width=800px;height=600px;inline=1");
        assert_eq!(params.name, Some("img.jpg".to_string()));
        assert_eq!(params.width, Some("800px".to_string()));
        assert_eq!(params.height, Some("600px".to_string()));
        assert!(params.inline);
    }

    #[test]
    fn test_graphics_disabled() {
        let mut state = GraphicsState::new();
        assert!(!state.handle_sixel(b"test"));
        assert!(!state.handle_kitty(b"test"));
        assert!(!state.handle_iterm2(b"test"));
    }

    #[test]
    fn test_graphics_enabled_no_callback() {
        let mut state = GraphicsState::new();
        state.enabled = true;
        assert!(!state.handle_sixel(b"test"));
        assert!(!state.handle_kitty(b"test"));
        assert!(!state.handle_iterm2(b"test"));
    }

    #[test]
    fn test_graphics_ffi_enable() {
        let vt = VTerm::new(24, 80);
        let vt_ptr = Box::into_raw(vt);
        let state = vterm_obtain_state(vt_ptr);

        vterm_graphics_enable(state, 1);
        unsafe {
            assert!((*state).graphics.enabled);
        }

        vterm_graphics_enable(state, 0);
        unsafe {
            assert!(!(*state).graphics.enabled);
            drop(Box::from_raw(vt_ptr));
        }
    }

    #[test]
    fn test_graphics_ffi_callbacks() {
        let vt = VTerm::new(24, 80);
        let vt_ptr = Box::into_raw(vt);
        let state = vterm_obtain_state(vt_ptr);

        let callbacks = GraphicsCallbacks {
            render: Some(test_render_callback),
        };

        let mut user_data: c_int = 42;
        vterm_graphics_set_callbacks(
            state,
            &callbacks,
            &mut user_data as *mut c_int as *mut c_void,
        );

        unsafe {
            assert!((*state).graphics.callbacks.is_some());
            assert_eq!(
                (*state).graphics.cbdata as *const c_int,
                &user_data as *const c_int
            );
            drop(Box::from_raw(vt_ptr));
        }
    }

    unsafe extern "C" fn test_render_callback(
        _data: *const GraphicsData,
        _user: *mut c_void,
    ) -> c_int {
        1
    }

    #[test]
    fn test_dcs_sixel_routing() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Mutex;

        static RENDER_CALLED: AtomicBool = AtomicBool::new(false);
        static RENDER_PROTOCOL: Mutex<Option<GraphicsProtocol>> = Mutex::new(None);

        unsafe extern "C" fn capture_render(
            data: *const GraphicsData,
            _user: *mut c_void,
        ) -> c_int {
            RENDER_CALLED.store(true, Ordering::SeqCst);
            *RENDER_PROTOCOL.lock().unwrap() = Some(unsafe { (*data).protocol });
            1
        }

        let vt = VTerm::new(24, 80);
        let vt_ptr = Box::into_raw(vt);
        let state = vterm_obtain_state(vt_ptr);

        let callbacks = GraphicsCallbacks {
            render: Some(capture_render),
        };

        vterm_graphics_set_callbacks(state, &callbacks, ptr::null_mut());
        vterm_graphics_enable(state, 1);

        unsafe {
            let vt_mut = &mut *vt_ptr;
            vt_mut.input_write(b"\x1bPq\"1;1;100;100\x1b\\");
        }

        assert!(
            RENDER_CALLED.load(Ordering::SeqCst),
            "Render callback should have been called"
        );
        assert_eq!(
            *RENDER_PROTOCOL.lock().unwrap(),
            Some(GraphicsProtocol::Sixel)
        );

        unsafe {
            drop(Box::from_raw(vt_ptr));
        }
    }
}
