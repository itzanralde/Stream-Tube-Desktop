//! Native Win32 child window host for zero-copy libmpv (`vo=gpu`, `gpu-api=d3d11`) output.

#[cfg(windows)]
mod imp {
    use parking_lot::Mutex;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut c_void,
        ) -> isize;
        fn SetParent(hwnd_child: isize, hwnd_new_parent: isize) -> isize;
        fn SetWindowPos(hwnd: isize, insert_after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
        fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn IsWindow(hwnd: isize) -> i32;
        fn GetParent(hwnd: isize) -> isize;
        fn DestroyWindow(hwnd: isize) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetStockObject(i: i32) -> isize;
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn DeleteObject(obj: isize) -> i32;
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: isize,
    }

    const WS_CHILD: u32 = 0x4000_0000;
    const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_DISABLED: u32 = 0x0800_0000;
    const SW_HIDE: i32 = 0;
    const SW_SHOWNA: i32 = 8;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_NOZORDER: u32 = 0x0004;
    const BLACK_BRUSH: i32 = 4;
    const WM_ERASEBKGND: u32 = 0x0014;

    const CLASS_NAME: &[u16] = &[
        b'S' as u16, b't' as u16, b'r' as u16, b'e' as u16, b'a' as u16, b'm' as u16,
        b'T' as u16, b'u' as u16, b'b' as u16, b'e' as u16, b'N' as u16, b'a' as u16,
        b't' as u16, b'i' as u16, b'v' as u16, b'e' as u16, b'M' as u16, b'p' as u16,
        b'v' as u16, b'H' as u16, b'o' as u16, b's' as u16, b't' as u16, 0,
    ];

    static PARENT_HWND: AtomicIsize = AtomicIsize::new(0);
    static CHILD_HWND: AtomicIsize = AtomicIsize::new(0);
    static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

    #[derive(Clone, Copy, PartialEq, Eq, Default)]
    struct RectState {
        parent: isize,
        rect: (i32, i32, i32, i32),
        clip: Option<(i32, i32, i32, i32)>,
        visible: bool,
    }

    fn rect_state() -> &'static Mutex<RectState> {
        static STATE: OnceLock<Mutex<RectState>> = OnceLock::new();
        STATE.get_or_init(|| Mutex::new(RectState::default()))
    }

    unsafe extern "system" fn wnd_proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        if msg == WM_ERASEBKGND {
            return 1;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub fn set_parent_hwnd(hwnd: isize) {
        if hwnd != 0 {
            PARENT_HWND.store(hwnd, Ordering::Relaxed);
        }
    }

    /// Moves the native video child window back to the main window and hides it,
    /// so closing a PiP window never destroys `mpv`'s `wid`.
    pub fn reparent_to_main() {
        let child = CHILD_HWND.load(Ordering::Relaxed);
        if child == 0 || unsafe { IsWindow(child) == 0 } {
            return;
        }
        unsafe {
            ShowWindow(child, SW_HIDE);
        }
        let main = PARENT_HWND.load(Ordering::Relaxed);
        if main != 0 && unsafe { IsWindow(main) != 0 && GetParent(child) != main } {
            unsafe {
                SetParent(child, main);
            }
        }
        *rect_state().lock() = RectState::default();
    }

    pub fn ensure_child_hwnd() -> Option<isize> {
        let parent = PARENT_HWND.load(Ordering::Relaxed);
        if parent == 0 {
            return None;
        }
        let existing = CHILD_HWND.load(Ordering::Relaxed);
        if existing != 0 && unsafe { IsWindow(existing) != 0 } {
            let cur_parent = unsafe { GetParent(existing) };
            if cur_parent != 0 && unsafe { IsWindow(cur_parent) != 0 } {
                return Some(existing);
            }
            unsafe {
                DestroyWindow(existing);
            }
            CHILD_HWND.store(0, Ordering::Relaxed);
            *rect_state().lock() = RectState::default();
        }

        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        CLASS_REGISTERED.get_or_init(|| {
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: 0,
                h_cursor: 0,
                hbr_background: unsafe { GetStockObject(BLACK_BRUSH) },
                lpsz_menu_name: std::ptr::null(),
                lpsz_class_name: CLASS_NAME.as_ptr(),
                h_icon_sm: 0,
            };
            unsafe { RegisterClassExW(&wc) != 0 }
        });

        let title: [u16; 1] = [0];
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS_NAME.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_DISABLED,
                0,
                0,
                16,
                16,
                parent,
                0,
                hinst,
                std::ptr::null_mut(),
            )
        };
        if hwnd == 0 {
            return None;
        }
        *rect_state().lock() = RectState::default();
        CHILD_HWND.store(hwnd, Ordering::Relaxed);
        Some(hwnd)
    }

    pub fn update_rect_for(parent_hwnd: isize, x: i32, y: i32, w: i32, h: i32, clip: Option<(i32, i32, i32, i32)>) {
        if w < 16 || h < 16 {
            hide();
            return;
        }
        if let Some((cx0, cy0, cx1, cy1)) = clip {
            let vis_w = (x + w).min(cx1) - x.max(cx0);
            let vis_h = (y + h).min(cy1) - y.max(cy0);
            if vis_w < 8 || vis_h < 8 {
                hide();
                return;
            }
        }
        let child = CHILD_HWND.load(Ordering::Relaxed);
        if child == 0 || unsafe { IsWindow(child) == 0 } {
            return;
        }
        let target_parent = if parent_hwnd != 0 && unsafe { IsWindow(parent_hwnd) != 0 } {
            parent_hwnd
        } else {
            PARENT_HWND.load(Ordering::Relaxed)
        };
        if target_parent == 0 {
            return;
        }
        let mut st = rect_state().lock();
        if unsafe { GetParent(child) != target_parent } {
            unsafe {
                ShowWindow(child, SW_HIDE);
                SetParent(child, target_parent);
            }
            *st = RectState::default();
        }
        let new_rect = (x, y, w, h);
        if st.visible && st.parent == target_parent && st.rect == new_rect && st.clip == clip {
            return;
        }
        let pos_changed = st.rect != new_rect;
        let rgn_changed = st.rect != new_rect || st.clip != clip;

        if pos_changed {
            unsafe {
                SetWindowPos(child, 0, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            }
        }
        if rgn_changed {
            unsafe {
                if let Some((cx0, cy0, cx1, cy1)) = clip {
                    let lx0 = (cx0 - x).clamp(0, w);
                    let ly0 = (cy0 - y).clamp(0, h);
                    let lx1 = (cx1 - x).clamp(0, w);
                    let ly1 = (cy1 - y).clamp(0, h);
                    let clip_rgn = CreateRectRgn(lx0, ly0, lx1, ly1);
                    if clip_rgn != 0 && SetWindowRgn(child, clip_rgn, 1) == 0 {
                        DeleteObject(clip_rgn);
                    }
                } else {
                    SetWindowRgn(child, 0, 1);
                }
            }
        }
        if !st.visible {
            unsafe {
                ShowWindow(child, SW_SHOWNA);
            }
        }
        st.parent = target_parent;
        st.rect = new_rect;
        st.clip = clip;
        st.visible = true;
    }

    pub fn hide() {
        let child = CHILD_HWND.load(Ordering::Relaxed);
        if child == 0 {
            return;
        }
        let mut st = rect_state().lock();
        if st.visible {
            if unsafe { IsWindow(child) != 0 } {
                unsafe {
                    ShowWindow(child, SW_HIDE);
                }
            }
            st.visible = false;
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set_parent_hwnd(_hwnd: isize) {}
    pub fn reparent_to_main() {}
    pub fn ensure_child_hwnd() -> Option<isize> {
        None
    }
    pub fn update_rect_for(_parent_hwnd: isize, _x: i32, _y: i32, _w: i32, _h: i32, _clip: Option<(i32, i32, i32, i32)>) {}
    pub fn hide() {}
}

pub use imp::{ensure_child_hwnd, hide, reparent_to_main, set_parent_hwnd, update_rect_for};
