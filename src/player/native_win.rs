//! DirectComposition video swapchain overlay coordinator for zero-copy
//! libmpv (`vo=gpu`, `gpu-context=d3d11`, `d3d11-output-mode=composition`) output.

#[cfg(windows)]
pub fn update_composition(
    swapchain_ptr: usize,
    parent_hwnd: isize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    clip: Option<(f32, f32, f32, f32)>,
) {
    gpui_kit::dcomp_video::update(swapchain_ptr, parent_hwnd, x, y, w, h, clip);
}

#[cfg(not(windows))]
pub fn update_composition(
    _swapchain_ptr: usize,
    _parent_hwnd: isize,
    _x: f32,
    _y: f32,
    _w: f32,
    _h: f32,
    _clip: Option<(f32, f32, f32, f32)>,
) {
}

#[cfg(windows)]
pub fn hide() {
    gpui_kit::dcomp_video::hide();
}

#[cfg(not(windows))]
pub fn hide() {}

#[cfg(windows)]
pub fn clear() {
    gpui_kit::dcomp_video::clear();
}

#[cfg(not(windows))]
pub fn clear() {}
