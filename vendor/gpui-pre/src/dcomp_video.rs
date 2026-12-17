//! Shared state for layering an external DirectComposition video swapchain
//! (e.g., libmpv `d3d11-output-mode=composition`) strictly beneath GPUI's UI visual.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static RENDERER_READY: AtomicBool = AtomicBool::new(false);

/// Marks whether DirectComposition initialized cleanly for GPUI rendering.
pub fn set_renderer_ready(ready: bool) {
    RENDERER_READY.store(ready, Ordering::Release);
}

/// Returns true when DirectComposition is active and capable of hosting video swapchains.
pub fn is_renderer_ready() -> bool {
    RENDERER_READY.load(Ordering::Acquire)
}

/// Desired placement and visibility of the underlying D3D11 composition video swapchain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VideoOverlayState {
    /// Raw `IDXGISwapChain*` pointer (`0` when detached/inactive).
    pub swapchain_ptr: usize,
    /// Target Win32 window `HWND` (`isize`) currently hosting the video.
    pub target_hwnd: isize,
    /// Video origin X in physical pixels relative to the target window client area.
    pub x: f32,
    /// Video origin Y in physical pixels relative to the target window client area.
    pub y: f32,
    /// Video width in physical pixels.
    pub w: f32,
    /// Video height in physical pixels.
    pub h: f32,
    /// Optional clip rect `(left, top, right, bottom)` in physical window coordinates.
    pub clip: Option<(f32, f32, f32, f32)>,
    /// Whether the video visual should be visible.
    pub visible: bool,
}

static STATE: Mutex<VideoOverlayState> = Mutex::new(VideoOverlayState {
    swapchain_ptr: 0,
    target_hwnd: 0,
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
    clip: None,
    visible: false,
});

/// Updates the active video overlay target window, swapchain pointer, bounds, and clip rect.
pub fn update(
    swapchain_ptr: usize,
    target_hwnd: isize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    clip: Option<(f32, f32, f32, f32)>,
) {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    s.swapchain_ptr = swapchain_ptr;
    s.target_hwnd = target_hwnd;
    s.x = x;
    s.y = y;
    s.w = w;
    s.h = h;
    s.clip = clip;
    s.visible = swapchain_ptr != 0 && target_hwnd != 0 && w >= 16.0 && h >= 16.0;
}

/// Hides the video visual without dropping the swapchain pointer.
pub fn hide() {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).visible = false;
}

/// Hides and clears the swapchain pointer (call before destroying libmpv).
pub fn clear() {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = VideoOverlayState::default();
}

/// Reads the current desired video overlay state.
pub fn get() -> VideoOverlayState {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}
