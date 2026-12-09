//! Minimal launch splash screen (silent mode only).
//!
//! The splash is drawn with plain GDI in the personal dark theme from the
//! `v1grom` design system: square corners, no shadows, 1 px border, a single
//! accent-coloured progress line at the bottom.
//!
//! The window is created without a caption, kept out of the taskbar
//! (`WS_EX_TOOLWINDOW`), shown without stealing focus and closed when the
//! launched process reports a visible window, the user hides it, or the
//! startup timeout elapses.
//!
//! All methods are meant to be called from the thread that created the
//! window. Message pumping during waiting is done by [`Splash::pump`].

#![allow(unsafe_op_in_unsafe_fn)]

use std::path::Path;
use std::time::Instant;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect,
    LineTo, MoveToEx, Polygon, SelectObject, SetBkMode, SetTextColor, UpdateWindow,
    CLEARTYPE_QUALITY, DEFAULT_CHARSET, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, GetStockObject, GetTextFaceW, HBRUSH, HBITMAP, HDC, HFONT, NULL_PEN, PAINTSTRUCT,
    PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx,
    GetClientRect, GetSystemMetrics, GetWindowLongPtrW, IsWindow, KillTimer, LoadCursorW,
    LoadImageW, MsgWaitForMultipleObjects, PeekMessageW, PostQuitMessage, RegisterClassW,
    SendMessageW, SetTimer, SetWindowLongPtrW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, DI_NORMAL, GWLP_USERDATA, HICON, HTCAPTION, IDC_ARROW, IMAGE_ICON,
    LR_LOADFROMFILE, MSG, PM_REMOVE, QS_ALLINPUT, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNA, WM_CLOSE,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::ui::wide;

// Messages and keys that live in optional windows-sys features.
const WM_MOUSELEAVE: u32 = 0x02A3;
const VK_ESCAPE: usize = 0x1B;
const HOVER_DEFAULT: u32 = 0xFFFF_FFFF;

// Personal (dark) tokens from the v1grom design system.
const C_BG: u32 = 0x121316;
const C_SURFACE: u32 = 0x191B1F;
const C_BORDER: u32 = 0x2E323A;
const C_TEXT: u32 = 0xF2F2F0;
const C_TEXT2: u32 = 0x9A9DA3;
const C_TEXT3: u32 = 0x6B6E75;
const C_ACCENT: u32 = 0xE90765;
const C_DANGER: u32 = 0xDB3C24;

const CLASS_NAME: &str = "pusk_splash";

const TIMER_ANIM: usize = 1;
const ANIM_MS: u32 = 15;
/// Indeterminate progress cycle (ms) and bar width (fraction of window width).
const ANIM_CYCLE_MS: f64 = 1800.0;
const ANIM_BAR_RATIO: f64 = 0.24;

/// Window state, owned by the window and freed in [`Splash::drop`].
struct State {
    app: String,
    version: String,
    status: String,
    hicon: HICON,
    font_title: HFONT,
    font_meta: HFONT,
    font_status: HFONT,
    scale: f32,
    /// `Some((pos, total))` — determinate progress, `None` — running line.
    progress: Option<(u64, u64)>,
    hide_hover: bool,
    dismissed: bool,
    start: Instant,
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
            }
            for font in [self.font_title, self.font_meta, self.font_status] {
                if !font.is_null() {
                    DeleteObject(font as _);
                }
            }
        }
    }
}

/// A splash window. Dropping it closes the window and frees all GDI objects.
pub struct Splash {
    hwnd: HWND,
    state: *mut State,
}

impl Splash {
    /// Create and show the splash. Returns `None` if the window cannot be
    /// created (the caller then simply continues without a splash).
    pub fn new(app: &str, version: &str, status: &str, icon: Option<&Path>) -> Option<Splash> {
        unsafe {
            let scale = dpi_scale();
            let hinstance = GetModuleHandleW(std::ptr::null());
            let cursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);

            let class = wide(CLASS_NAME);
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: cursor,
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            // 0 means "class already registered" on repeated launches in the
            // same process; that is fine.
            RegisterClassW(&wc);

            let hicon = icon
                .map(|path| {
                    let path = wide(&path.display().to_string());
                    LoadImageW(
                        std::ptr::null_mut(),
                        path.as_ptr(),
                        IMAGE_ICON,
                        (32.0 * scale) as i32,
                        (32.0 * scale) as i32,
                        LR_LOADFROMFILE,
                    ) as HICON
                })
                .unwrap_or(std::ptr::null_mut());

            let state = Box::new(State {
                app: app.to_string(),
                version: version.to_string(),
                status: status.to_string(),
                hicon,
                font_title: pick_font(
                    scale,
                    18,
                    600,
                    &[
                        "JetBrains Mono",
                        "JetBrainsMono NerdFont",
                        "Cascadia Mono",
                        "Consolas",
                    ],
                ),
                font_meta: pick_font(
                    scale,
                    11,
                    400,
                    &[
                        "JetBrains Mono",
                        "JetBrainsMono NerdFont",
                        "Cascadia Mono",
                        "Consolas",
                    ],
                ),
                font_status: create_font("Fira Sans", 14, 400, scale),
                scale,
                progress: None,
                hide_hover: false,
                dismissed: false,
                start: Instant::now(),
            });
            let state = Box::into_raw(state);

            let width = (420.0 * scale) as i32;
            let height = (132.0 * scale) as i32;
            let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
            let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;

            let title = wide(app);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );

            if hwnd.is_null() {
                drop(Box::from_raw(state));
                return None;
            }

            // The design system is square-cornered, including Windows 11.
            let preference: i32 = DWMWCP_DONOTROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &preference as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            SetTimer(hwnd, TIMER_ANIM, ANIM_MS, None);
            ShowWindow(hwnd, SW_SHOWNA);
            UpdateWindow(hwnd);

            Some(Splash { hwnd, state })
        }
    }

    /// Replace the status line (the small text under the app name).
    pub fn set_status(&self, text: &str) {
        unsafe {
            (*self.state).status.clear();
            (*self.state).status.push_str(text);
            self.invalidate();
        }
    }

    /// Switch to determined progress: `pos` of `total` files.
    pub fn set_progress(&self, pos: u64, total: u64) {
        unsafe {
            (*self.state).progress = if total == 0 {
                None
            } else {
                Some((pos.min(total), total))
            };
            self.invalidate();
        }
    }

    /// Switch back to the indeterminate running line.
    pub fn set_indeterminate(&self) {
        unsafe {
            (*self.state).progress = None;
            self.invalidate();
        }
    }

    /// Process pending window messages, waiting up to `ms` milliseconds.
    pub fn pump(&self, ms: u32) {
        unsafe {
            if is_window_alive(self.hwnd) == 0 {
                return;
            }
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, ms, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    /// Repaint the window.
    pub fn invalidate(&self) {
        unsafe {
            if is_window_alive(self.hwnd) != 0 {
                InvalidateRect(self.hwnd, std::ptr::null(), 0);
            }
        }
    }

    /// `true` if the user hid the splash (Esc or the minus button).
    pub fn dismissed(&self) -> bool {
        unsafe { (*self.state).dismissed }
    }

    /// Seconds since the splash was created.
    pub fn elapsed_secs(&self) -> u64 {
        unsafe { (*self.state).start.elapsed().as_secs() }
    }
}

impl Drop for Splash {
    fn drop(&mut self) {
        unsafe {
            if is_window_alive(self.hwnd) != 0 {
                KillTimer(self.hwnd, TIMER_ANIM);
                DestroyWindow(self.hwnd);
            }
            if !self.state.is_null() {
                drop(Box::from_raw(self.state));
                self.state = std::ptr::null_mut();
            }
        }
    }
}

unsafe fn is_window_alive(hwnd: HWND) -> BOOL {
    IsWindow(hwnd)
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if !state.is_null() {
                paint(hwnd, &*state);
            }
            0
        }
        WM_TIMER => {
            if !state.is_null() {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bar_h = ((2.0 * (*state).scale).round() as i32).max(1);
                let strip = RECT {
                    left: 0,
                    top: rc.bottom - 2 * bar_h,
                    right: rc.right,
                    bottom: rc.bottom,
                };
                InvalidateRect(hwnd, &strip, 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_pos(lparam);
            let over_hide = !state.is_null() && hit_hide(hwnd, &*state, x, y);
            if !over_hide {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
            }
            0
        }
        WM_LBUTTONUP => {
            if !state.is_null() {
                let (x, y) = mouse_pos(lparam);
                if hit_hide(hwnd, &*state, x, y) {
                    (*state).dismissed = true;
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !state.is_null() {
                let (x, y) = mouse_pos(lparam);
                let over = hit_hide(hwnd, &*state, x, y);
                if over != (*state).hide_hover {
                    (*state).hide_hover = over;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                let mut track: TRACKMOUSEEVENT = std::mem::zeroed();
                track.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                track.dwFlags = TME_LEAVE;
                track.hwndTrack = hwnd;
                track.dwHoverTime = HOVER_DEFAULT;
                TrackMouseEvent(&mut track);
            }
            0
        }
        WM_MOUSELEAVE => {
            if !state.is_null() && (*state).hide_hover {
                (*state).hide_hover = false;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                if !state.is_null() {
                    (*state).dismissed = true;
                }
                DestroyWindow(hwnd);
            }
            0
        }
        WM_CLOSE => {
            if !state.is_null() {
                (*state).dismissed = true;
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Draw the whole window into an off-screen bitmap and blit it in one go.
unsafe fn paint(hwnd: HWND, state: &State) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);

    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);

    let mem = CreateCompatibleDC(hdc);
    let bitmap: HBITMAP = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, bitmap as _);

    // Background and 1 px border.
    fill(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, C_BG);
    frame(mem, w, h, C_BORDER);

    let s = state.scale;
    let px = |v: f32| (v * s).round() as i32;

    // App icon (or a neutral placeholder box).
    let icon_x = px(20.0);
    let icon_y = px(16.0);
    let icon_size = px(32.0);
    if state.hicon.is_null() {
        let box_rc = RECT {
            left: icon_x,
            top: icon_y,
            right: icon_x + icon_size,
            bottom: icon_y + icon_size,
        };
        fill(mem, &box_rc, C_SURFACE);
        outline(mem, &box_rc, C_BORDER);
        draw_brand_mark(mem, icon_x, icon_y, s);
    } else {
        DrawIconEx(
            mem,
            icon_x,
            icon_y,
            state.hicon,
            icon_size,
            icon_size,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        );
    }

    let text_left = px(64.0);
    let text_right = w - px(56.0);

    // App name.
    SetBkMode(mem, TRANSPARENT as i32);
    SetTextColor(mem, rgb(C_TEXT));
    SelectObject(mem, state.font_title as _);
    let mut title_rc = RECT {
        left: text_left,
        top: px(10.0),
        right: text_right,
        bottom: px(34.0),
    };
    draw_text(mem, &state.app, &mut title_rc);

    // Version.
    SetTextColor(mem, rgb(C_TEXT3));
    SelectObject(mem, state.font_meta as _);
    let mut version_rc = RECT {
        left: text_left,
        top: px(33.0),
        right: text_right,
        bottom: px(47.0),
    };
    draw_text(mem, &format!("v{}", state.version), &mut version_rc);

    // Status line.
    SetTextColor(mem, rgb(C_TEXT2));
    SelectObject(mem, state.font_status as _);
    let mut status_rc = RECT {
        left: px(20.0),
        top: px(80.0),
        right: w - px(20.0),
        bottom: px(102.0),
    };
    draw_text(mem, &state.status, &mut status_rc);

    // Hide button: a minus sign, red fill on hover. Clicking it only hides
    // the splash — the application keeps loading in the background.
    let hide = hide_rect(hwnd, state);
    if state.hide_hover {
        fill(mem, &hide, C_DANGER);
    }
    let glyph = if state.hide_hover { C_TEXT } else { C_TEXT3 };
    let pen = CreatePen(PS_SOLID, (2.0 * s).round().max(1.0) as i32, rgb(glyph));
    let old_pen = SelectObject(mem, pen as _);
    let pad = px(10.0);
    let mid_y = (hide.top + hide.bottom) / 2;
    MoveToEx(mem, hide.left + pad, mid_y, std::ptr::null_mut());
    LineTo(mem, hide.right - pad, mid_y);
    SelectObject(mem, old_pen);
    DeleteObject(pen as _);

    // Progress: one 2 px line at the very bottom.
    let bar_h = px(2.0).max(1);
    let track = RECT {
        left: 0,
        top: h - bar_h,
        right: w,
        bottom: h,
    };
    fill(mem, &track, C_BORDER);
    let fill_rect = match state.progress {
        Some((pos, total)) if total > 0 => {
            let width = ((w as f64) * (pos as f64 / total as f64)).round() as i32;
            RECT {
                left: 0,
                top: h - bar_h,
                right: width,
                bottom: h,
            }
        }
        _ => {
            // Indeterminate: a 24 % wide bar sliding across in 1.8 s.
            let elapsed = state.start.elapsed().as_millis() as f64;
            let phase = (elapsed % ANIM_CYCLE_MS) / ANIM_CYCLE_MS;
            let bar_w = (w as f64 * ANIM_BAR_RATIO) as i32;
            let travel = w + bar_w;
            let x = (phase * travel as f64) as i32 - bar_w;
            RECT {
                left: x.max(0),
                top: h - bar_h,
                right: (x + bar_w).min(w),
                bottom: h,
            }
        }
    };
    if fill_rect.right > fill_rect.left {
        fill(mem, &fill_rect, C_ACCENT);
    }

    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);

    SelectObject(mem, old);
    DeleteObject(bitmap as _);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

/// Draw the v1grom brand mark (VI) as a fallback app icon.
///
/// The shape is a polygon on a 32×32 grid: a filled "V" (with the vertical
/// stroke of "1"/"I" merged into it) and a separate vertical bar.
unsafe fn draw_brand_mark(hdc: HDC, x: i32, y: i32, scale: f32) {
    let point = |px: f32, py: f32| POINT {
        x: x + (px * scale).round() as i32,
        y: y + (py * scale).round() as i32,
    };
    let points = [
        point(2.0, 2.0),
        point(9.0, 2.0),
        point(14.0, 13.667),
        point(14.0, 2.0),
        point(20.0, 2.0),
        point(20.0, 30.0),
        point(14.0, 30.0),
    ];

    let brush: HBRUSH = CreateSolidBrush(rgb(C_ACCENT));
    let old_brush = SelectObject(hdc, brush as _);
    let old_pen = SelectObject(
        hdc,
        GetStockObject(NULL_PEN) as _,
    );
    Polygon(hdc, points.as_ptr(), points.len() as i32);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    DeleteObject(brush as _);

    fill(
        hdc,
        &RECT {
            left: point(24.0, 2.0).x,
            top: point(0.0, 2.0).y,
            right: point(30.0, 0.0).x,
            bottom: point(0.0, 30.0).y,
        },
        C_ACCENT,
    );
}

/// Draw a single-line, vertically centred, ellipsised text.
unsafe fn draw_text(hdc: HDC, text: &str, rc: &mut RECT) {
    let text = wide(text);
    DrawTextW(
        hdc,
        text.as_ptr(),
        -1,
        rc,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

/// Fill a rectangle with a solid colour.
unsafe fn fill(hdc: HDC, rc: &RECT, color: u32) {
    let brush: HBRUSH = CreateSolidBrush(rgb(color));
    FillRect(hdc, rc, brush);
    DeleteObject(brush as _);
}

/// Draw a 1 px inner frame.
unsafe fn frame(hdc: HDC, w: i32, h: i32, color: u32) {
    outline(
        hdc,
        &RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        },
        color,
    );
}

/// Draw a 1 px outline around an arbitrary rectangle.
unsafe fn outline(hdc: HDC, rc: &RECT, color: u32) {
    fill(
        hdc,
        &RECT {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.top + 1,
        },
        color,
    );
    fill(
        hdc,
        &RECT {
            left: rc.left,
            top: rc.bottom - 1,
            right: rc.right,
            bottom: rc.bottom,
        },
        color,
    );
    fill(
        hdc,
        &RECT {
            left: rc.left,
            top: rc.top,
            right: rc.left + 1,
            bottom: rc.bottom,
        },
        color,
    );
    fill(
        hdc,
        &RECT {
            left: rc.right - 1,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        color,
    );
}

/// `RGB` packing for a `0xRRGGBB` token.
fn rgb(hex: u32) -> u32 {
    ((hex & 0xFF) << 16) | (hex & 0x0000_FF00) | ((hex >> 16) & 0xFF)
}

unsafe fn mouse_pos(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam as i32 & 0xFFFF) as i16 as i32,
        ((lparam >> 16) & 0xFFFF) as i16 as i32,
    )
}

unsafe fn hide_rect(hwnd: HWND, state: &State) -> RECT {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let s = state.scale;
    RECT {
        left: rc.right - (33.0 * s) as i32,
        top: (1.0 * s) as i32,
        right: rc.right - (1.0 * s) as i32,
        bottom: (33.0 * s) as i32,
    }
}

unsafe fn hit_hide(hwnd: HWND, state: &State, x: i32, y: i32) -> bool {
    let rc = hide_rect(hwnd, state);
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

unsafe fn create_font(face: &str, size_px: u32, weight: u32, scale: f32) -> HFONT {
    let face = wide(face);
    CreateFontW(
        -((size_px as f32 * scale).round() as i32),
        0,
        0,
        0,
        weight as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        windows_sys::Win32::Graphics::Gdi::OUT_DEFAULT_PRECIS as u32,
        windows_sys::Win32::Graphics::Gdi::CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        windows_sys::Win32::Graphics::Gdi::DEFAULT_PITCH as u32,
        face.as_ptr(),
    )
}

/// Create the first font from `candidates` that GDI actually resolves.
///
/// `JetBrains Mono` may be installed under a variant family name (for example
/// the Nerd Font build), so the resolved face is compared instead of trusting
/// `CreateFontW`, which silently substitutes missing families.
unsafe fn pick_font(scale: f32, size_px: u32, weight: u32, candidates: &[&str]) -> HFONT {
    for face in candidates {
        let font = create_font(face, size_px, weight, scale);
        if font.is_null() {
            continue;
        }
        if font_face_matches(font, face) {
            return font;
        }
        DeleteObject(font as _);
    }
    create_font("Segoe UI", size_px, weight, scale)
}

unsafe fn font_face_matches(font: HFONT, expected: &str) -> bool {
    let dc = CreateCompatibleDC(std::ptr::null_mut());
    if dc.is_null() {
        return false;
    }
    let old = SelectObject(dc, font as _);
    let mut buffer = [0u16; 64];
    let len = GetTextFaceW(dc, buffer.len() as i32, buffer.as_mut_ptr());
    SelectObject(dc, old);
    DeleteDC(dc);
    if len <= 0 {
        return false;
    }
    let len = (len as usize - 1).min(buffer.len() - 1);
    String::from_utf16_lossy(&buffer[..len]).eq_ignore_ascii_case(expected)
}

unsafe fn dpi_scale() -> f32 {
    let dpi = GetDpiForSystem();
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}
