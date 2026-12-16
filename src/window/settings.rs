//! The settings window: every option of the config file, drawn with
//! Direct2D in the island's dark style.
//!
//! It edits a copy of the config. Saving writes the file and restarts the
//! island, since most options only take effect when it starts. The window
//! runs on the island's thread; it only exists while open.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_UNKNOWN, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    IDC_ARROW, LoadCursorW, LoadIconW, PostQuitMessage, RegisterClassExW, SPI_GETWORKAREA, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow,
    SetWindowPos, ShowWindow, SystemParametersInfoW, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SIZE,
    WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::core::{BOOL, PCWSTR, Result, w};
use windows_numerics::Vector2;

use super::WM_MOUSELEAVE;
use crate::config::{self, Config, Preset, Style};
use crate::island::Widget;

const CLASS: PCWSTR = w!("FloatingIslandSettings");
const FONT: PCWSTR = w!("Segoe UI Variable Text");

/// The client area, in DIPs: two columns of rows, and the buttons.
const WIDTH: f32 = 760.0;
const MARGIN: f32 = 24.0;
const COLUMN: f32 = (WIDTH - 3.0 * MARGIN) / 2.0;
const ROW: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
const HEADER: f32 = 36.0;
const BUTTONS: f32 = 64.0;

/// How much a click on − or + changes a number.
const OFFSET_STEP: f32 = 5.0;
const DELAY_STEP: i32 = 50;
const MAX_OFFSET: f32 = 2000.0;
const MAX_DELAY: i32 = 3000;

const BACKGROUND: D2D1_COLOR_F = gray(0.125);
const CARD: D2D1_COLOR_F = gray(0.17);
const CONTROL: D2D1_COLOR_F = gray(0.24);
const HOVER: D2D1_COLOR_F = gray(0.3);
const TEXT: D2D1_COLOR_F = gray(0.95);
const DIM: D2D1_COLOR_F = gray(0.6);
const ACCENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.3,
    g: 0.76,
    b: 1.0,
    a: 1.0,
};

const fn gray(v: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: v,
        g: v,
        b: v,
        a: 1.0,
    }
}

/// The features, in the order shown, with their labels.
const FEATURES: [&str; 7] = [
    "Hide during games and fullscreen apps",
    "Music",
    "Volume",
    "Brightness",
    "Battery",
    "Microphone in use",
    "Hide the Windows volume popup",
];

fn feature_on(config: &Config, index: usize) -> bool {
    *feature(&mut config.clone(), index)
}

fn feature(config: &mut Config, index: usize) -> &mut bool {
    let features = &mut config.features;
    match index {
        0 => &mut features.gaming_mode,
        1 => &mut features.media,
        2 => &mut features.volume,
        3 => &mut features.brightness,
        4 => &mut features.battery,
        5 => &mut features.microphone,
        _ => &mut features.hide_windows_popup,
    }
}

/// Something that reacts to a click.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    Style(Style),
    Expand(Preset),
    Collapse(Preset),
    OffsetX(f32),
    OffsetY(f32),
    Delay(i32),
    /// A piece of the expanded view, by its place in the list shown.
    Widget(usize),
    MoveUp(usize),
    HidePlayer,
    Feature(usize),
    Save,
    Cancel,
}

/// What is drawn, from top to bottom.
enum Element {
    Header(&'static str, f32, f32),
    /// A card with a label on its left.
    Row(String, D2D_RECT_F),
    Toggle(Control, bool, D2D_RECT_F),
    /// One choice of a segmented control.
    Choice(Control, &'static str, bool, D2D_RECT_F),
    /// A small square button with a symbol.
    Small(Control, &'static str, bool, D2D_RECT_F),
    /// Text right-aligned in a rectangle.
    Value(String, D2D_RECT_F),
    Button(Control, &'static str, bool, D2D_RECT_F),
}

impl Element {
    fn control(&self) -> Option<(Control, D2D_RECT_F)> {
        match self {
            Element::Toggle(control, _, rect)
            | Element::Choice(control, _, _, rect)
            | Element::Button(control, _, _, rect) => Some((*control, *rect)),
            Element::Small(control, _, enabled, rect) if *enabled => Some((*control, *rect)),
            _ => None,
        }
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

struct Settings {
    hwnd: HWND,
    factory: ID2D1Factory,
    target: Option<(ID2D1HwndRenderTarget, ID2D1SolidColorBrush)>,
    label: IDWriteTextFormat,
    header: IDWriteTextFormat,
    centered: IDWriteTextFormat,
    /// The config as it was, and as edited.
    saved: Config,
    config: Config,
    /// Every piece of the expanded view, in the order shown; the config only
    /// lists those turned on.
    widgets: Vec<Widget>,
    hovered: Option<Control>,
    pressed: Option<Control>,
    tracking: bool,
}

thread_local! {
    static WINDOW: RefCell<Option<Settings>> = const { RefCell::new(None) };
}

/// Opens the settings window, or brings it to the front if it is open.
pub fn open(config: &Config) {
    let open = WINDOW.with(|window| window.borrow().as_ref().map(|settings| settings.hwnd));
    if let Some(hwnd) = open {
        // SAFETY: our own window.
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Err(error) = create(config) {
        eprintln!("[settings] could not open: {error}");
    }
}

fn create(config: &Config) -> Result<()> {
    let mut widgets = config.expanded.widgets.clone();
    widgets.dedup();
    widgets.extend(
        Widget::ALL
            .iter()
            .filter(|w| !config.expanded.widgets.contains(w)),
    );
    // SAFETY: plain factory creation.
    let (factory, dwrite) = unsafe {
        (
            D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
            DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)?,
        )
    };
    let format = |size, weight, alignment| text_format(&dwrite, size, weight, alignment);
    let mut settings = Settings {
        hwnd: HWND::default(),
        factory,
        target: None,
        label: format(
            14.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        header: format(
            13.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        centered: format(
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        saved: config.clone(),
        config: config.clone(),
        widgets,
        hovered: None,
        pressed: None,
        tracking: false,
    };
    let height = settings.height();
    // SAFETY: registers our class (harmless if it already is) and creates a
    // window with it; the window is destroyed when closed.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The executable's icon.
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("Floating Island settings"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let dark = BOOL::from(true);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        );
        settings.hwnd = hwnd;
        WINDOW.with(|window| *window.borrow_mut() = Some(settings));
        place(hwnd, height, GetDpiForWindow(hwnd).max(GetDpiForSystem()));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Sizes the window for its content at `dpi`, centered in the work area.
fn place(hwnd: HWND, height: f32, dpi: u32) {
    let scale = dpi as f32 / 96.0;
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: (WIDTH * scale).ceil() as i32,
        bottom: (height * scale).ceil() as i32,
    };
    let mut work = RECT::default();
    // SAFETY: plain queries and a move of our own window.
    unsafe {
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE::default(), dpi);
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + ((work.bottom - work.top - h) / 2).max(0);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn text_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    alignment: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat> {
    // SAFETY: plain object creation and setters.
    unsafe {
        let format = dwrite.CreateTextFormat(
            FONT,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        format.SetTextAlignment(alignment)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(format)
    }
}

impl Settings {
    /// Everything to draw, with the rectangles that react to the pointer.
    fn elements(&self) -> Vec<Element> {
        let mut elements = Vec::new();
        let config = &self.config;
        let mut column = Column::new(MARGIN, &mut elements);

        column.header("Appearance");
        let style = column.row("Style");
        column.choices(
            style,
            &[
                ("Solid", Control::Style(Style::Solid)),
                ("Glass", Control::Style(Style::Glass)),
            ],
            |c| c == Control::Style(config.appearance.style),
        );

        column.header("Animation");
        for (label, current, control) in [
            (
                "Expand",
                config.animation.expand,
                Control::Expand as fn(Preset) -> Control,
            ),
            (
                "Collapse",
                config.animation.collapse,
                Control::Collapse as fn(Preset) -> Control,
            ),
        ] {
            let row = column.row(label);
            let choices: Vec<_> = Preset::ALL
                .iter()
                .map(|p| (preset_label(*p), control(*p)))
                .collect();
            column.choices(row, &choices, |c| c == control(current));
        }

        column.header("Position");
        let x = config.position.offset_x;
        let row = column.row("Horizontal offset");
        column.stepper(
            row,
            format!("{x:.0}"),
            Control::OffsetX(-OFFSET_STEP),
            Control::OffsetX(OFFSET_STEP),
        );
        let y = config.position.offset_y;
        let row = column.row("Vertical offset");
        column.stepper(
            row,
            format!("{y:.0}"),
            Control::OffsetY(-OFFSET_STEP),
            Control::OffsetY(OFFSET_STEP),
        );

        column.header("Behavior");
        let delay = config.behavior.collapse_delay_ms;
        let row = column.row("Wait before shrinking");
        column.stepper(
            row,
            format!("{delay} ms"),
            Control::Delay(-DELAY_STEP),
            Control::Delay(DELAY_STEP),
        );

        let mut column = Column::new(2.0 * MARGIN + COLUMN, &mut elements);
        column.header("Expanded view, top to bottom");
        for (index, widget) in self.widgets.iter().enumerate() {
            let label = match widget {
                Widget::Player => "Player",
                Widget::Shelf => "File shelf",
            };
            let row = column.row(label);
            let on = config.expanded.widgets.contains(widget);
            let toggle = column.toggle(row, Control::Widget(index), on);
            let up = rect(toggle.left - 44.0, row.top + 6.0, 28.0, 28.0);
            column
                .elements
                .push(Element::Small(Control::MoveUp(index), "↑", index > 0, up));
        }
        let row = column.row("Hide the player when nothing plays");
        column.toggle(row, Control::HidePlayer, config.expanded.hide_idle_player);

        column.header("Features");
        for (index, label) in FEATURES.iter().enumerate() {
            let row = column.row(label);
            let on = feature_on(config, index);
            column.toggle(row, Control::Feature(index), on);
        }

        let bottom = self.height() - BUTTONS + 16.0;
        let save = rect(WIDTH - MARGIN - 150.0, bottom, 150.0, 34.0);
        let cancel = rect(save.left - 12.0 - 100.0, bottom, 100.0, 34.0);
        elements.push(Element::Button(Control::Cancel, "Cancel", false, cancel));
        elements.push(Element::Button(
            Control::Save,
            "Save and restart",
            true,
            save,
        ));
        elements
    }

    /// The client area's height, in DIPs.
    fn height(&self) -> f32 {
        let left = 5.0 * HEADER + 6.0 * (ROW + ROW_GAP);
        let right =
            2.0 * HEADER + (self.widgets.len() + 1 + FEATURES.len()) as f32 * (ROW + ROW_GAP);
        MARGIN + left.max(right) + BUTTONS
    }

    /// Applies a click. Returns whether the window should close.
    fn click(&mut self, control: Control) -> bool {
        let config = &mut self.config;
        match control {
            Control::Style(style) => config.appearance.style = style,
            Control::Expand(preset) => config.animation.expand = preset,
            Control::Collapse(preset) => config.animation.collapse = preset,
            Control::OffsetX(step) => {
                config.position.offset_x =
                    (config.position.offset_x + step).clamp(-MAX_OFFSET, MAX_OFFSET);
            }
            Control::OffsetY(step) => {
                config.position.offset_y =
                    (config.position.offset_y + step).clamp(-MAX_OFFSET, MAX_OFFSET);
            }
            Control::Delay(step) => {
                let delay = config.behavior.collapse_delay_ms as i32 + step;
                config.behavior.collapse_delay_ms = delay.clamp(0, MAX_DELAY) as u32;
            }
            Control::Widget(index) => {
                let widget = self.widgets[index];
                let on = !config.expanded.widgets.contains(&widget);
                config.expanded.widgets = self
                    .widgets
                    .iter()
                    .filter(|w| {
                        if **w == widget {
                            on
                        } else {
                            config.expanded.widgets.contains(w)
                        }
                    })
                    .copied()
                    .collect();
            }
            Control::MoveUp(index) => {
                self.widgets.swap(index, index - 1);
                let enabled = config.expanded.widgets.clone();
                config.expanded.widgets = self
                    .widgets
                    .iter()
                    .filter(|w| enabled.contains(w))
                    .copied()
                    .collect();
            }
            Control::HidePlayer => config.expanded.hide_idle_player ^= true,
            Control::Feature(index) => *feature(config, index) ^= true,
            Control::Save => return self.save(),
            Control::Cancel => return true,
        }
        false
    }

    /// Writes the config and restarts the island, if anything changed.
    /// Returns whether the window should close.
    fn save(&self) -> bool {
        if self.config == self.saved {
            return true;
        }
        match config::save(&self.config) {
            Ok(()) => {
                eprintln!("[settings] saved; restarting");
                crate::restart();
                // SAFETY: ends the island's message loop.
                unsafe { PostQuitMessage(0) };
                true
            }
            Err(error) => {
                eprintln!("[settings] could not save: {error}");
                false
            }
        }
    }

    fn control_at(&self, lparam: LPARAM) -> Option<Control> {
        // SAFETY: plain query on our own window.
        let scale = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
        let x = f32::from(lparam.0 as i16) / scale;
        let y = f32::from((lparam.0 >> 16) as i16) / scale;
        self.elements()
            .iter()
            .filter_map(Element::control)
            .find_map(|(control, r)| {
                (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(control)
            })
    }

    fn invalidate(&self) {
        // SAFETY: our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn paint(&mut self) -> Result<()> {
        // SAFETY: plain Direct2D calls on our own render target, which is
        // recreated when the device is lost.
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd).max(96) as f32;
            if self.target.is_none() {
                let mut client = RECT::default();
                let _ =
                    windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd, &mut client);
                let target = self.factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            alphaMode: D2D1_ALPHA_MODE_UNKNOWN,
                            ..Default::default()
                        },
                        dpiX: dpi,
                        dpiY: dpi,
                        ..Default::default()
                    },
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd: self.hwnd,
                        pixelSize: D2D_SIZE_U {
                            width: client.right as u32,
                            height: client.bottom as u32,
                        },
                        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                    },
                )?;
                let brush = target.CreateSolidColorBrush(&TEXT, None)?;
                self.target = Some((target, brush));
            }
            let Some((target, brush)) = &self.target else {
                return Ok(());
            };
            target.SetDpi(dpi, dpi);
            target.BeginDraw();
            target.Clear(Some(&BACKGROUND));
            for element in self.elements() {
                self.draw(target, brush, &element);
            }
            if target.EndDraw(None, None).is_err() {
                // Lost: made again at the next paint.
                self.target = None;
                self.invalidate();
            }
        }
        Ok(())
    }

    fn draw(
        &self,
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        element: &Element,
    ) {
        let fill = |r: D2D_RECT_F, radius: f32, color: &D2D1_COLOR_F| {
            // SAFETY: called while drawing.
            unsafe {
                brush.SetColor(color);
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    brush,
                );
            }
        };
        let text = |s: &str, format: &IDWriteTextFormat, r: D2D_RECT_F, color: &D2D1_COLOR_F| {
            let wide: Vec<u16> = s.encode_utf16().collect();
            // SAFETY: called while drawing.
            unsafe {
                brush.SetColor(color);
                target.DrawText(
                    &wide,
                    format,
                    &r,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        };
        let hovered = |control: &Control| self.hovered == Some(*control);
        match element {
            Element::Header(label, x, y) => text(
                label,
                &self.header,
                rect(*x + 2.0, *y, COLUMN, HEADER - 6.0),
                &DIM,
            ),
            Element::Row(label, r) => {
                fill(*r, 6.0, &CARD);
                let inner = rect(r.left + 14.0, r.top, COLUMN - 28.0, ROW);
                text(label, &self.label, inner, &TEXT);
            }
            Element::Toggle(control, on, r) => {
                let track = if *on {
                    ACCENT
                } else if hovered(control) {
                    HOVER
                } else {
                    CONTROL
                };
                fill(*r, 10.0, &track);
                let knob = if *on { r.right - 10.0 } else { r.left + 10.0 };
                let color = if *on { gray(0.08) } else { gray(0.75) };
                // SAFETY: called while drawing.
                unsafe {
                    brush.SetColor(&color);
                    target.FillEllipse(
                        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                            point: Vector2::new(knob, (r.top + r.bottom) / 2.0),
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        brush,
                    );
                }
            }
            Element::Choice(control, label, selected, r) => {
                let color = if *selected {
                    gray(0.36)
                } else if hovered(control) {
                    HOVER
                } else {
                    CONTROL
                };
                fill(*r, 5.0, &color);
                let ink = if *selected { TEXT } else { DIM };
                text(label, &self.centered, *r, &ink);
            }
            Element::Small(control, symbol, enabled, r) => {
                let color = if *enabled && hovered(control) {
                    HOVER
                } else {
                    CONTROL
                };
                fill(*r, 5.0, &color);
                let ink = if *enabled { TEXT } else { gray(0.35) };
                text(symbol, &self.centered, *r, &ink);
            }
            Element::Value(value, r) => text(value, &self.centered, *r, &TEXT),
            Element::Button(control, label, primary, r) => {
                let color = match (*primary, hovered(control)) {
                    (true, false) => ACCENT,
                    (true, true) => D2D1_COLOR_F { a: 0.85, ..ACCENT },
                    (false, false) => CONTROL,
                    (false, true) => HOVER,
                };
                fill(*r, 6.0, &color);
                let ink = if *primary { gray(0.05) } else { TEXT };
                text(label, &self.centered, *r, &ink);
            }
        }
    }
}

/// Lays out one column, top to bottom.
struct Column<'a> {
    x: f32,
    y: f32,
    elements: &'a mut Vec<Element>,
}

impl<'a> Column<'a> {
    fn new(x: f32, elements: &'a mut Vec<Element>) -> Self {
        Self {
            x,
            y: MARGIN,
            elements,
        }
    }

    fn header(&mut self, label: &'static str) {
        self.elements.push(Element::Header(label, self.x, self.y));
        self.y += HEADER;
    }

    fn row(&mut self, label: &str) -> D2D_RECT_F {
        let r = rect(self.x, self.y, COLUMN, ROW);
        self.elements.push(Element::Row(label.to_string(), r));
        self.y += ROW + ROW_GAP;
        r
    }

    /// A segmented control at the right of a row.
    fn choices(
        &mut self,
        row: D2D_RECT_F,
        choices: &[(&'static str, Control)],
        selected: impl Fn(Control) -> bool,
    ) {
        const WIDTH: f32 = 72.0;
        let mut x = row.right - 8.0 - WIDTH * choices.len() as f32;
        for (label, control) in choices {
            let r = rect(x + 1.0, row.top + 6.0, WIDTH - 2.0, 28.0);
            self.elements
                .push(Element::Choice(*control, label, selected(*control), r));
            x += WIDTH;
        }
    }

    /// A switch at the right of a row; returns where it is.
    fn toggle(&mut self, row: D2D_RECT_F, control: Control, on: bool) -> D2D_RECT_F {
        let r = rect(row.right - 14.0 - 40.0, row.top + 10.0, 40.0, 20.0);
        self.elements.push(Element::Toggle(control, on, r));
        r
    }

    /// − value + at the right of a row.
    fn stepper(&mut self, row: D2D_RECT_F, value: String, less: Control, more: Control) {
        let plus = rect(row.right - 8.0 - 28.0, row.top + 6.0, 28.0, 28.0);
        let value_rect = rect(plus.left - 76.0, row.top, 76.0, ROW);
        let minus = rect(value_rect.left - 28.0, row.top + 6.0, 28.0, 28.0);
        self.elements.push(Element::Small(less, "−", true, minus));
        self.elements.push(Element::Value(value, value_rect));
        self.elements.push(Element::Small(more, "+", true, plus));
    }
}

fn preset_label(preset: Preset) -> &'static str {
    match preset {
        Preset::Smooth => "Smooth",
        Preset::Snappy => "Snappy",
        Preset::Bouncy => "Bouncy",
    }
}

/// Closes the window when asked to. Called without the window borrowed: its
/// state goes as it closes.
fn close_if(hwnd: HWND, close: Option<bool>) -> Option<()> {
    if close == Some(true) {
        // SAFETY: our own window.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    Some(())
}

fn with_settings<R>(f: impl FnOnce(&mut Settings) -> R) -> Option<R> {
    WINDOW.with(|window| window.try_borrow_mut().ok()?.as_mut().map(f))
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            // SAFETY: paired BeginPaint/EndPaint on our own window.
            unsafe {
                BeginPaint(hwnd, &mut paint);
                with_settings(|settings| {
                    if let Err(error) = settings.paint() {
                        eprintln!("[settings] {error}");
                    }
                });
                let _ = EndPaint(hwnd, &paint);
            }
            Some(())
        }
        WM_SIZE => with_settings(|settings| {
            if let Some((target, _)) = &settings.target {
                let size = D2D_SIZE_U {
                    width: (lparam.0 & 0xFFFF) as u32,
                    height: ((lparam.0 >> 16) & 0xFFFF) as u32,
                };
                // SAFETY: resizes our own render target.
                let _ = unsafe { target.Resize(&size) };
            }
        }),
        WM_DPICHANGED => with_settings(|settings| {
            settings.target = None;
            place(hwnd, settings.height(), (wparam.0 & 0xFFFF) as u32);
            settings.invalidate();
        }),
        WM_MOUSEMOVE => with_settings(|settings| {
            if !settings.tracking {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: a valid struct for our own window.
                settings.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
            }
            let hovered = settings.control_at(lparam);
            if hovered != settings.hovered {
                settings.hovered = hovered;
                settings.invalidate();
            }
        }),
        WM_MOUSELEAVE => with_settings(|settings| {
            settings.tracking = false;
            settings.hovered = None;
            settings.pressed = None;
            settings.invalidate();
        }),
        WM_LBUTTONDOWN => with_settings(|settings| settings.pressed = settings.control_at(lparam)),
        WM_LBUTTONUP => {
            let close = with_settings(|settings| {
                let pressed = settings.pressed.take();
                let clicked =
                    pressed.filter(|control| settings.control_at(lparam) == Some(*control));
                let close = clicked.is_some_and(|control| settings.click(control));
                settings.invalidate();
                close
            });
            close_if(hwnd, close)
        }
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => close_if(hwnd, Some(true)),
        WM_KEYDOWN if wparam.0 == usize::from(VK_RETURN.0) => {
            let close = with_settings(|settings| settings.save());
            close_if(hwnd, close)
        }
        WM_CLOSE => close_if(hwnd, Some(true)),
        WM_DESTROY => {
            WINDOW.with(|window| {
                if let Ok(mut window) = window.try_borrow_mut() {
                    *window = None;
                }
            });
            None
        }
        _ => None,
    };
    match handled {
        Some(()) if msg != WM_DESTROY => LRESULT(0),
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
