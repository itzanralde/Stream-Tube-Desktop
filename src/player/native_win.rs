//! DirectComposition video swapchain overlay coordinator for zero-copy
//! libmpv (`vo=gpu`, `gpu-context=d3d11`, `d3d11-output-mode=composition`) output.

#[cfg(windows)]
type CompState = (usize, isize, i32, i32, i32, i32, Option<(i32, i32, i32, i32)>);

#[cfg(windows)]
static LAST_RECT: parking_lot::Mutex<Option<CompState>> = parking_lot::Mutex::new(None);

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
    let clip_i = clip.map(|(a, b, c, d)| (a.round() as i32, b.round() as i32, c.round() as i32, d.round() as i32));
    let key: CompState = (
        swapchain_ptr,
        parent_hwnd,
        x.round() as i32,
        y.round() as i32,
        w.round() as i32,
        h.round() as i32,
        clip_i,
    );
    {
        let mut last = LAST_RECT.lock();
        if *last == Some(key) {
            return;
        }
        *last = Some(key);
    }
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
    *LAST_RECT.lock() = None;
    gpui_kit::dcomp_video::hide();
}

#[cfg(not(windows))]
pub fn hide() {}

#[cfg(windows)]
pub fn clear() {
    *LAST_RECT.lock() = None;
    gpui_kit::dcomp_video::clear();
}

#[cfg(not(windows))]
pub fn clear() {}
