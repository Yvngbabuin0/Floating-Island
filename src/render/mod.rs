//! Direct2D drawing: squircle geometry, the "gooey" split effect and text.
//!
//! One DirectComposition surface covers the window canvas. Each frame the
//! surface is cleared and the island is drawn from a [`Frame`]: the shape,
//! then the content, blurred and faded, clipped to the shape.

mod squircle;

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
    D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1CreateFactory, ID2D1Bitmap1, ID2D1BitmapBrush1, ID2D1Brush,
    ID2D1Device, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory1, ID2D1Geometry, ID2D1PathGeometry1,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface,
    IDCompositionTarget, IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::island::{CANVAS_HEIGHT, CANVAS_WIDTH, CORNER_SMOOTHING, Content, Frame};
use crate::widgets::artwork::{ARTWORK_SIZE, Artwork};
use squircle::Segment;

/// Below this blur radius the content is drawn without the blur effect.
const MIN_BLUR: f32 = 0.05;
/// Below this opacity the content is not drawn at all.
const MIN_OPACITY: f32 = 0.002;

const ISLAND_COLOR: D2D1_COLOR_F = rgba(0.0, 0.0, 0.0, 1.0);
const TRANSPARENT: D2D1_COLOR_F = rgba(0.0, 0.0, 0.0, 0.0);

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

const fn gray(v: f32) -> D2D1_COLOR_F {
    rgba(v, v, v, 1.0)
}

pub struct Renderer {
    factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual2,
    surface: IDCompositionSurface,
    brush: ID2D1SolidColorBrush,
    blur: ID2D1Effect,
    /// Album art of the current song.
    artwork: Option<ID2D1BitmapBrush1>,
    dpi: f32,
}

impl Renderer {
    pub fn new(hwnd: HWND, dpi: u32) -> Result<Self> {
        let d3d = create_d3d_device()?;
        let dxgi: IDXGIDevice = d3d.cast()?;

        // SAFETY: plain factory and device creation; every argument is a
        // valid interface or constant, and errors are returned as `Result`.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = factory.CreateDevice(&dxgi)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let dcomp: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2d_device)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual: IDCompositionVisual2 = dcomp.CreateVisual()?;
            target.SetRoot(&visual)?;

            let brush = dc.CreateSolidColorBrush(&ISLAND_COLOR, None)?;
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;

            let dpi = dpi as f32;
            let surface = create_surface(&dcomp, dpi)?;
            visual.SetContent(&surface)?;
            dcomp.Commit()?;

            Ok(Self {
                factory,
                _d2d_device: d2d_device,
                dc,
                dcomp,
                _target: target,
                _visual: visual,
                surface,
                brush,
                blur,
                artwork: None,
                dpi,
            })
        }
    }

    /// Recreates the surface for a new DPI.
    pub fn set_dpi(&mut self, dpi: u32) -> Result<()> {
        self.dpi = dpi as f32;
        self.surface = create_surface(&self.dcomp, self.dpi)?;
        // SAFETY: the visual and surface belong to this DirectComposition device.
        unsafe {
            self._visual.SetContent(&self.surface)?;
            self.dcomp.Commit()
        }
    }

    /// Uploads the album art to draw from now on; `None` shows a music note.
    pub fn set_artwork(&mut self, artwork: Option<&Artwork>) -> Result<()> {
        self.artwork = None;
        let Some(artwork) = artwork else {
            return Ok(());
        };
        let size = D2D_SIZE_U {
            width: ARTWORK_SIZE,
            height: ARTWORK_SIZE,
        };
        // 96 DPI: one bitmap pixel is one unit for the brush transform.
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        let brush = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
        };
        // SAFETY: `pixels` holds ARTWORK_SIZE rows of ARTWORK_SIZE * 4 bytes,
        // which Direct2D copies.
        unsafe {
            let bitmap = self.dc.CreateBitmap(
                size,
                Some(artwork.pixels.as_ptr().cast()),
                ARTWORK_SIZE * 4,
                &props,
            )?;
            self.artwork = Some(self.dc.CreateBitmapBrush(&bitmap, Some(&brush), None)?);
        }
        Ok(())
    }

    pub fn draw(&mut self, frame: &Frame) -> Result<()> {
        let mut offset = POINT::default();
        // SAFETY: BeginDraw/EndDraw are paired on every path below, and the
        // bitmap wrapping the surface is released before EndDraw.
        unsafe {
            let surface: IDXGISurface = self.surface.BeginDraw(None, &mut offset)?;
            let result = self.draw_to(&surface, offset, frame);
            let end = self.surface.EndDraw();
            result?;
            end?;
            self.dcomp.Commit()
        }
    }

    fn draw_to(&self, surface: &IDXGISurface, offset: POINT, frame: &Frame) -> Result<()> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: the bitmap wraps the surface DirectComposition handed us for
        // this frame; it is only used between the context's BeginDraw/EndDraw.
        unsafe {
            let bitmap: ID2D1Bitmap1 =
                self.dc.CreateBitmapFromDxgiSurface(surface, Some(&props))?;
            self.dc.SetDpi(self.dpi, self.dpi);
            self.dc.SetTarget(&bitmap);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&TRANSPARENT));

            let px_to_dip = 96.0 / self.dpi;
            let base =
                Matrix3x2::translation(offset.x as f32 * px_to_dip, offset.y as f32 * px_to_dip);
            let center = Vector2::new(frame.center_x, frame.top + frame.height / 2.0);
            let island = Matrix3x2::scale_around(frame.scale, frame.scale, center) * base;

            let shape = self.island_geometry(frame)?;
            self.dc.SetTransform(&island);
            self.brush.SetColor(&ISLAND_COLOR);
            self.dc.FillGeometry(&shape, &self.brush, None);

            if frame.content != Content::None && frame.content_opacity > MIN_OPACITY {
                self.draw_content(frame, &shape, island, center, &bitmap)?;
            }

            self.dc.SetTransform(&Matrix3x2::identity());
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            end
        }
    }

    /// Draws the content into a command list, then composites it blurred,
    /// faded and clipped to the island shape.
    fn draw_content(
        &self,
        frame: &Frame,
        shape: &ID2D1PathGeometry1,
        island: Matrix3x2,
        center: Vector2,
        target: &ID2D1Bitmap1,
    ) -> Result<()> {
        // SAFETY: the context is between BeginDraw and EndDraw; the target is
        // switched to the command list and restored before returning.
        unsafe {
            let list = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&list);
            self.dc.SetTransform(&Matrix3x2::identity());
            self.content_shapes(frame);
            list.Close()?;
            self.dc.SetTarget(target);

            let mask: ID2D1Geometry = shape.cast()?;
            let layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F {
                    left: f32::MIN,
                    top: f32::MIN,
                    right: f32::MAX,
                    bottom: f32::MAX,
                },
                geometricMask: ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: frame.content_opacity,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.SetTransform(&island);
            self.dc.PushLayer(&layer, None);
            drop(ManuallyDrop::into_inner(layer.geometricMask));

            let content =
                Matrix3x2::scale_around(frame.content_scale, frame.content_scale, center) * island;
            self.dc.SetTransform(&content);
            if frame.content_blur > MIN_BLUR {
                self.blur.SetInput(0, &list, true);
                self.blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &frame.content_blur.to_le_bytes(),
                )?;
                let output = self.blur.GetOutput()?;
                self.dc.DrawImage(
                    &output,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                self.blur.SetInput(0, None, false);
            } else {
                self.dc.DrawImage(
                    &list,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            self.dc.PopLayer();
            Ok(())
        }
    }

    /// The content, anchored to the island's current edges. The expanded view
    /// is still the M1 placeholder.
    fn content_shapes(&self, frame: &Frame) {
        let left = frame.center_x - frame.width / 2.0;
        let right = frame.center_x + frame.width / 2.0;
        let top = frame.top;
        match frame.content {
            Content::None => {}
            Content::Compact => {
                let mid = top + frame.height / 2.0;
                self.album_art(left + 9.0, mid - 12.0, 24.0, 6.0);
                for (i, h) in frame.wave.iter().enumerate() {
                    let x = right - 18.0 - (frame.wave.len() - 1 - i) as f32 * 5.5;
                    self.rounded(
                        x - 1.5,
                        mid - h / 2.0,
                        3.0,
                        *h,
                        1.5,
                        rgba(0.3, 0.85, 0.45, 1.0),
                    );
                }
            }
            Content::Expanded => {
                self.rounded(left + 20.0, top + 20.0, 64.0, 64.0, 14.0, gray(0.25));
                self.rounded(left + 100.0, top + 30.0, 160.0, 12.0, 6.0, gray(0.34));
                self.rounded(left + 100.0, top + 52.0, 100.0, 10.0, 5.0, gray(0.22));
                let bar_w = frame.width - 40.0;
                self.rounded(left + 20.0, top + 106.0, bar_w, 4.0, 2.0, gray(0.22));
                self.rounded(left + 20.0, top + 106.0, bar_w * 0.4, 4.0, 2.0, gray(0.85));
                let cy = top + 146.0;
                self.ellipse(frame.center_x - 52.0, cy, 11.0, gray(0.34));
                self.ellipse(frame.center_x, cy, 15.0, gray(0.85));
                self.ellipse(frame.center_x + 52.0, cy, 11.0, gray(0.34));
            }
        }
    }

    /// The song's artwork in a rounded square, or a music note without one.
    fn album_art(&self, x: f32, y: f32, size: f32, radius: f32) {
        let Some(artwork) = &self.artwork else {
            self.rounded(x, y, size, size, radius, gray(0.2));
            // Two heads, two stems and a beam, in 24ths of the size.
            let u = size / 24.0;
            let ink = gray(0.75);
            self.ellipse(x + 8.5 * u, y + 16.5 * u, 2.5 * u, ink);
            self.ellipse(x + 15.5 * u, y + 15.0 * u, 2.5 * u, ink);
            self.rounded(x + 9.5 * u, y + 7.0 * u, 1.5 * u, 9.5 * u, 0.5 * u, ink);
            self.rounded(x + 16.5 * u, y + 7.0 * u, 1.5 * u, 8.0 * u, 0.5 * u, ink);
            self.rounded(x + 9.5 * u, y + 6.0 * u, 8.5 * u, 3.0 * u, 0.5 * u, ink);
            return;
        };
        let scale = size / ARTWORK_SIZE as f32;
        // SAFETY: called while recording into the command list, with a brush
        // created by the same device context.
        unsafe {
            artwork.SetTransform(&(Matrix3x2::scale(scale, scale) * Matrix3x2::translation(x, y)));
            self.fill_rounded(x, y, size, size, radius, artwork);
        }
    }

    fn ellipse(&self, x: f32, y: f32, r: f32, color: D2D1_COLOR_F) {
        // SAFETY: called while recording into the command list.
        unsafe {
            self.brush.SetColor(&color);
            self.dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(x, y),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }

    fn rounded(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: D2D1_COLOR_F) {
        // SAFETY: called while recording into the command list.
        unsafe {
            self.brush.SetColor(&color);
        }
        self.fill_rounded(x, y, w, h, r, &self.brush);
    }

    fn fill_rounded(&self, x: f32, y: f32, w: f32, h: f32, r: f32, brush: &ID2D1Brush) {
        // SAFETY: called while recording into the command list.
        unsafe {
            self.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    },
                    radiusX: r,
                    radiusY: r,
                },
                brush,
            );
        }
    }

    fn island_geometry(&self, frame: &Frame) -> Result<ID2D1PathGeometry1> {
        let (start, segments) = squircle::outline(
            frame.center_x - frame.width / 2.0,
            frame.top,
            frame.width,
            frame.height,
            frame.radius,
            CORNER_SMOOTHING,
        );
        let v = |p: squircle::Point| Vector2::new(p.x, p.y);
        // SAFETY: the sink is used only between Open and Close of this geometry.
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(v(start), D2D1_FIGURE_BEGIN_FILLED);
            for segment in segments {
                match segment {
                    Segment::Line(p) => sink.AddLine(v(p)),
                    Segment::Cubic(p1, p2, p3) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: v(p1),
                        point2: v(p2),
                        point3: v(p3),
                    }),
                    Segment::Arc(p, r) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(p),
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    }),
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(path)
        }
    }
}

fn create_d3d_device() -> Result<ID3D11Device> {
    let attempt = |driver: D3D_DRIVER_TYPE| -> Result<ID3D11Device> {
        let mut device = None;
        // SAFETY: out-pointer is a valid local; no adapter or software module.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
        }
        device.ok_or_else(windows::core::Error::empty)
    };
    // Fall back to the software rasterizer if there is no usable GPU.
    attempt(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| attempt(D3D_DRIVER_TYPE_WARP))
}

fn create_surface(dcomp: &IDCompositionDesktopDevice, dpi: f32) -> Result<IDCompositionSurface> {
    let (w, h) = canvas_pixels(dpi);
    // SAFETY: valid size and format for a premultiplied BGRA surface.
    unsafe {
        dcomp.CreateSurface(
            w,
            h,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )
    }
}

/// Size of the canvas in physical pixels for a DPI.
pub fn canvas_pixels(dpi: f32) -> (u32, u32) {
    let scale = dpi / 96.0;
    (
        (CANVAS_WIDTH * scale).ceil() as u32,
        (CANVAS_HEIGHT * scale).ceil() as u32,
    )
}
