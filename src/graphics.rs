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

    pub fn handle_kitty(&mut self, data: &[u8]) -> bool {
        if !self.enabled {
            return false;
        }

        if let Some(callbacks_ptr) = self.callbacks {
            unsafe {
                if let Some(render) = (*callbacks_ptr).render {
                    let gfx_data = GraphicsData {
                        protocol: GraphicsProtocol::Kitty,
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

    pub fn handle_iterm2(&mut self, data: &[u8]) -> bool {
        if !self.enabled {
            return false;
        }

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
