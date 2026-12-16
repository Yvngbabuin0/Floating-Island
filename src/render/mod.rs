//! Direct2D drawing: squircle geometry, the "gooey" split effect and text.
//!
//! A Windows.UI.Composition surface covers the window canvas. Each frame the
//! island is drawn on it from a [`Frame`]: its shape, then the content,
//! blurred and faded, clipped to the shape. In the glass style the shape is
//! a translucent tint, and under the surface Windows draws a blur of what is
//! behind the window, cut out with the surface's own shape.

mod effect;
mod squircle;

use effect::{Effect, Source};
mod text;

use std::cell::OnceCell;
use std::mem::ManuallyDrop;

use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
    D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1ColorMatrix, CLSID_D2D1GaussianBlur, CLSID_D2D1Opacity, D2D1_ANTIALIAS_MODE_ALIASED,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND,
    D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT, D2D1_COLORMATRIX_PROP_COLOR_MATRIX,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_OPACITY_PROP_OPACITY,
    D2D1_PROPERTY_TYPE_BOOL, D2D1_PROPERTY_TYPE_FLOAT, D2D1_PROPERTY_TYPE_MATRIX_5X4,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap1, ID2D1BitmapBrush1,
    ID2D1Brush, ID2D1CommandList, ID2D1Device, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory1,
    ID2D1Geometry, ID2D1PathGeometry1, ID2D1SolidColorBrush, ID2D1StrokeStyle1,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{BOOL, Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::island::swap::Look;
use crate::island::{
    Bubble, Button, CANVAS_HEIGHT, CANVAS_WIDTH, CORNER_SMOOTHING, Content, Frame, ShelfRow,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;

use crate::widgets::Level;
use crate::widgets::artwork::{ARTWORK_SIZE, Artwork};
use crate::widgets::media::Controls;
use squircle::Segment;
use text::Text;

/// Below this blur radius the content is drawn without the blur effect.
const MIN_BLUR: f32 = 0.05;
/// Below this blur radius the two bubbles are drawn as plain shapes.
///
/// It can't be under `1 / (2 * GOO_THRESHOLD * sqrt(2 pi))`, about 0.499: the
/// threshold would then give some opacity to empty pixels, and a faint
/// rectangle would show around the island.
const MIN_GOO: f32 = 0.5;
/// Opacity where the liquid's edge is. Under 0.5 the neck lasts longer, but
/// the shapes swell a little.
const GOO_THRESHOLD: f32 = 0.4;
/// Below this opacity the content is not drawn at all.
const MIN_OPACITY: f32 = 0.002;

/// The shape in the solid style.
const ISLAND_COLOR: D2D1_COLOR_F = rgba(0.0, 0.0, 0.0, 1.0);
/// The shape in the glass style: a tint over the blur, dark enough for white
/// text.
const GLASS_TINT: D2D1_COLOR_F = rgba(0.0, 0.0, 0.0, 0.5);
const GREEN: D2D1_COLOR_F = rgba(0.3, 0.85, 0.45, 1.0);
const ORANGE: D2D1_COLOR_F = rgba(1.0, 0.62, 0.04, 1.0);
const RED: D2D1_COLOR_F = rgba(1.0, 0.32, 0.28, 1.0);
const TRANSPARENT: D2D1_COLOR_F = rgba(0.0, 0.0, 0.0, 0.0);

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

const fn gray(v: f32) -> D2D1_COLOR_F {
    rgba(v, v, v, 1.0)
}

/// What the content shows, besides the song set with [`Renderer::set_text`]
/// and [`Renderer::set_artwork`].
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub playing: bool,
    /// Elapsed and total seconds.
    pub progress: Option<(f32, f32)>,
    pub controls: Controls,
    pub hovered: Option<Button>,
    pub pressed: Option<Button>,
    pub level: Option<Level>,
    /// An app records, shown as a dot.
    pub microphone: bool,
    /// The shelf's file under the pointer.
    pub shelf_hovered: Option<usize>,
    /// Files are being dragged over the island.
    pub shelf_drop: bool,
}

/// A file on the shelf, ready to draw.
struct Tile {
    name: IDWriteTextLayout,
    icon: Option<ID2D1Bitmap1>,
}

pub struct Renderer {
    factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    hwnd: HWND,
    target: Option<DesktopWindowTarget>,
    /// The island: its shape, and on it the artwork, text, buttons and
    /// levels.
    canvas: CompositionDrawingSurface,
    /// The blur of what is behind, cut out with the canvas' shape.
    glass: SpriteVisual,
    visuals: [SpriteVisual; 2],
    /// The color of the shape: opaque, or the glass tint.
    fill: D2D1_COLOR_F,
    brush: ID2D1SolidColorBrush,
    blur: ID2D1Effect,
    /// Blurs for the artwork and the text while the song changes. Each needs
    /// its own effect because all are used in the same frame.
    artwork_blur: ID2D1Effect,
    text_blur: ID2D1Effect,
    /// The liquid between the two bubbles: a blur followed by a threshold.
    goo_blur: ID2D1Effect,
    goo_threshold: ID2D1Effect,
    /// Fades the liquid to the glass tint.
    goo_tint: ID2D1Effect,
    round_ends: ID2D1StrokeStyle1,
    /// Album art of the current song.
    artwork: Option<ID2D1BitmapBrush1>,
    text: Text,
    /// The files on the shelf.
    shelf: Vec<Tile>,
    /// What a [`Level::Microphone`] says, such as "Microphone · Discord".
    notice: String,
    dpi: f32,
}

impl Renderer {
    pub fn new(hwnd: HWND, dpi: u32, glass: bool) -> Result<Self> {
        let d3d = create_d3d_device()?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        dispatcher_queue()?;

        // SAFETY: plain factory and device creation; every argument is a
        // valid interface or constant, and errors are returned as `Result`.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = factory.CreateDevice(&dxgi)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let compositor = Compositor::new()?;
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, true)?;
            let graphics = compositor
                .cast::<ICompositorInterop>()?
                .CreateGraphicsDevice(&d2d_device)?;
            let (width, height) = canvas_pixels(dpi as f32);
            let size = SizeInt32 {
                Width: width as i32,
                Height: height as i32,
            };
            let canvas = graphics.CreateDrawingSurface2(
                size,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                DirectXAlphaMode::Premultiplied,
            )?;
            let canvas_brush = compositor.CreateSurfaceBrushWithSurface(&canvas)?;
            canvas_brush.SetStretch(CompositionStretch::None)?;

            // The tint is translucent, so the mask makes it opaque.
            let shape = Effect::opacity_gain(Source::Parameter("canvas"), 1.0 / GLASS_TINT.a);
            let masked = Effect::alpha_mask(
                Source::Parameter("backdrop"),
                Source::Effect(Box::new(shape)),
            );
            let glass_brush = compositor
                .CreateEffectFactory(&masked.create())?
                .CreateBrush()?;
            glass_brush
                .SetSourceParameter(&"backdrop".into(), &compositor.CreateHostBackdropBrush()?)?;
            glass_brush.SetSourceParameter(&"canvas".into(), &canvas_brush)?;
            let visuals = [
                compositor.CreateSpriteVisual()?,
                compositor.CreateSpriteVisual()?,
            ];
            visuals[0].SetBrush(&glass_brush)?;
            visuals[1].SetBrush(&canvas_brush)?;
            let root: ContainerVisual = compositor.CreateContainerVisual()?;
            for visual in &visuals {
                root.Children()?.InsertAtTop(visual)?;
            }
            target.SetRoot(&root)?;

            let brush = dc.CreateSolidColorBrush(&ISLAND_COLOR, None)?;
            // ClearType needs an opaque background, which a layer doesn't have.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            let artwork_blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            let text_blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;

            let goo_blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            let goo_threshold = dc.CreateEffect(&CLSID_D2D1ColorMatrix)?;
            goo_threshold.SetInput(0, &goo_blur.GetOutput()?, true);
            goo_threshold.SetValue(
                D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT.0 as u32,
                D2D1_PROPERTY_TYPE_BOOL,
                &1i32.to_le_bytes(),
            )?;
            let goo_tint = dc.CreateEffect(&CLSID_D2D1Opacity)?;
            goo_tint.SetInput(0, &goo_threshold.GetOutput()?, true);
            goo_tint.SetValue(
                D2D1_OPACITY_PROP_OPACITY.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &GLASS_TINT.a.to_le_bytes(),
            )?;
            let round_ends = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                },
                None,
            )?;

            let mut renderer = Self {
                factory,
                _d2d_device: d2d_device,
                dc,
                hwnd,
                target: Some(target),
                canvas,
                glass: visuals[0].clone(),
                visuals,
                fill: ISLAND_COLOR,
                brush,
                blur,
                artwork_blur,
                text_blur,
                goo_blur,
                goo_threshold,
                goo_tint,
                round_ends,
                artwork: None,
                text: Text::new()?,
                notice: String::new(),
                shelf: Vec::new(),
                dpi: dpi as f32,
            };
            renderer.size_visuals()?;
            renderer.set_glass(glass)?;
            renderer.set_text(None)?;
            Ok(renderer)
        }
    }

    /// Lets go of the window. Only one renderer can be attached to it, so this
    /// has to happen before creating a replacement.
    pub fn detach(&mut self) {
        self.target = None;
    }

    /// Resizes the surfaces for a new DPI.
    pub fn set_dpi(&mut self, dpi: u32) -> Result<()> {
        self.dpi = dpi as f32;
        let (width, height) = canvas_pixels(self.dpi);
        let size = SizeInt32 {
            Width: width as i32,
            Height: height as i32,
        };
        self.canvas.Resize(size)?;
        self.size_visuals()
    }

    fn size_visuals(&self) -> Result<()> {
        let (width, height) = canvas_pixels(self.dpi);
        for visual in &self.visuals {
            visual.SetSize(windows_numerics::Vector2::new(width as f32, height as f32))?;
        }
        Ok(())
    }

    /// Switches between the solid style and glass.
    pub fn set_glass(&mut self, on: bool) -> Result<()> {
        let attribute = BOOL::from(on);
        // SAFETY: sets one BOOL attribute on our own window.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const attribute).cast(),
                size_of::<BOOL>() as u32,
            )?;
        }
        self.fill = if on { GLASS_TINT } else { ISLAND_COLOR };
        self.glass.SetIsVisible(on)
    }

    /// The title and artist to draw from now on.
    /// What the next [`Level::Microphone`] says.
    pub fn set_notice(&mut self, notice: String) {
        self.notice = notice;
    }

    pub fn set_text(&mut self, song: Option<(&str, &str)>) -> Result<()> {
        let (title, artist) = song.unwrap_or(("Nothing playing", ""));
        self.text.set_song(title, artist)
    }

    /// Uploads the album art to draw from now on; `None` shows a music note.
    pub fn set_artwork(&mut self, artwork: Option<&Artwork>) -> Result<()> {
        self.artwork = None;
        let Some(artwork) = artwork else {
            return Ok(());
        };
        let brush = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
        };
        let bitmap = self.bitmap(artwork)?;
        // SAFETY: plain brush creation over our own bitmap.
        self.artwork = Some(unsafe { self.dc.CreateBitmapBrush(&bitmap, Some(&brush), None)? });
        Ok(())
    }

    /// The files to show on the shelf, with their names and icons.
    pub fn set_shelf(&mut self, files: &[(String, Option<&Artwork>)]) -> Result<()> {
        let width = ShelfRow::TILE_WIDTH - 4.0;
        self.shelf = files
            .iter()
            .map(|(name, icon)| {
                Ok(Tile {
                    name: self.text.file_name(name, width)?,
                    icon: icon.map(|icon| self.bitmap(icon)).transpose()?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(())
    }

    /// Uploads square pixels of [`ARTWORK_SIZE`].
    fn bitmap(&self, artwork: &Artwork) -> Result<ID2D1Bitmap1> {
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
        // SAFETY: `pixels` holds ARTWORK_SIZE rows of ARTWORK_SIZE * 4 bytes,
        // which Direct2D copies.
        unsafe {
            self.dc.CreateBitmap(
                size,
                Some(artwork.pixels.as_ptr().cast()),
                ARTWORK_SIZE * 4,
                &props,
            )
        }
    }

    pub fn draw(&mut self, frame: &Frame, media: &View) -> Result<()> {
        let shape = self.island_geometry(frame)?;
        self.paint(&self.canvas, |island, _, bitmap| {
            self.paint_shape(frame, &shape, island, bitmap)?;
            self.paint_content(frame, media, &shape, island, bitmap)
        })
    }

    /// Clears a surface and draws on it. `body` gets the transform of the
    /// canvas' top left corner.
    fn paint(
        &self,
        surface: &CompositionDrawingSurface,
        body: impl FnOnce(Matrix3x2, Vector2, &ID2D1Bitmap1) -> Result<()>,
    ) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: BeginDraw/EndDraw are paired on every path below, and the
        // bitmap wrapping the surface is released before EndDraw.
        unsafe {
            let dxgi: IDXGISurface = interop.BeginDraw(None, &mut offset)?;
            let result = self.paint_to(&dxgi, offset, body);
            let end = interop.EndDraw();
            result?;
            end
        }
    }

    fn paint_to(
        &self,
        surface: &IDXGISurface,
        offset: POINT,
        body: impl FnOnce(Matrix3x2, Vector2, &ID2D1Bitmap1) -> Result<()>,
    ) -> Result<()> {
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
        // SAFETY: the bitmap wraps the surface Windows handed us for this
        // frame; it is only used between the context's BeginDraw/EndDraw.
        unsafe {
            let bitmap: ID2D1Bitmap1 =
                self.dc.CreateBitmapFromDxgiSurface(surface, Some(&props))?;
            self.dc.SetDpi(self.dpi, self.dpi);
            self.dc.SetTarget(&bitmap);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            // The surface Windows hands out may hold other surfaces too: only
            // the canvas at `offset` is ours.
            let px_to_dip = 96.0 / self.dpi;
            let base =
                Matrix3x2::translation(offset.x as f32 * px_to_dip, offset.y as f32 * px_to_dip);
            let ours = D2D_RECT_F {
                left: offset.x as f32 * px_to_dip,
                top: offset.y as f32 * px_to_dip,
                right: offset.x as f32 * px_to_dip + CANVAS_WIDTH,
                bottom: offset.y as f32 * px_to_dip + CANVAS_HEIGHT,
            };
            self.dc
                .PushAxisAlignedClip(&ours, D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.Clear(Some(&TRANSPARENT));
            let result = body(base, Vector2::default(), &bitmap);

            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.PopAxisAlignedClip();
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            // Effects recorded in a command list still need their input when
            // the list is drawn, so this frame's lists are only let go here.
            for effect in [
                &self.blur,
                &self.artwork_blur,
                &self.text_blur,
                &self.goo_blur,
            ] {
                effect.SetInput(0, None, false);
            }
            result?;
            end
        }
    }

    /// The island's shape, and the bubble joined to it.
    fn paint_shape(
        &self,
        frame: &Frame,
        shape: &ID2D1PathGeometry1,
        base: Matrix3x2,
        bitmap: &ID2D1Bitmap1,
    ) -> Result<()> {
        let (island, _) = island_transform(frame, base);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            match frame.bubble {
                Some(bubble) if bubble.goo > MIN_GOO => {
                    self.draw_liquid(shape, &bubble, &island, bitmap)?;
                }
                bubble => {
                    self.dc.SetTransform(&island);
                    // Where the bubble overlaps the island, two tints would
                    // add up: both are drawn opaque, then faded together.
                    let layer = bubble.is_some() && self.fill.a < 1.0;
                    if layer {
                        self.dc.PushLayer(
                            &D2D1_LAYER_PARAMETERS1 {
                                contentBounds: D2D_RECT_F {
                                    left: f32::MIN,
                                    top: f32::MIN,
                                    right: f32::MAX,
                                    bottom: f32::MAX,
                                },
                                maskTransform: Matrix3x2::identity(),
                                opacity: self.fill.a,
                                ..Default::default()
                            },
                            None,
                        );
                    }
                    let fill = if layer { ISLAND_COLOR } else { self.fill };
                    self.brush.SetColor(&fill);
                    self.dc.FillGeometry(shape, &self.brush, None);
                    if let Some(bubble) = bubble {
                        self.bubble_shape(&bubble, fill);
                    }
                    if layer {
                        self.dc.PopLayer();
                    }
                }
            }
        }
        Ok(())
    }

    /// Everything drawn on the shape.
    fn paint_content(
        &self,
        frame: &Frame,
        media: &View,
        shape: &ID2D1PathGeometry1,
        base: Matrix3x2,
        bitmap: &ID2D1Bitmap1,
    ) -> Result<()> {
        let (island, center) = island_transform(frame, base);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            if content_at_rest(frame) {
                self.dc.SetTransform(&island);
                self.song_artwork(frame);
                self.song_text(frame);
                self.content_shapes(frame, media)?;
            } else if frame.content != Content::None && frame.content_opacity > MIN_OPACITY {
                self.draw_content(frame, media, shape, island, center, bitmap)?;
            }
            if let (Some(bubble), Some(level)) = (frame.bubble, media.level) {
                self.dc.SetTransform(&island);
                self.bubble_content(&bubble, &level, frame.level)?;
            }
            self.dc.SetTransform(&island);
            self.microphone_dot(frame, media);
        }
        Ok(())
    }

    /// Draws the main pill and the bubble joined like liquid: both are blurred
    /// together, and a threshold on the opacity brings the sharp edge back.
    /// Where the two blurs overlap, the opacity adds up and forms a neck.
    fn draw_liquid(
        &self,
        shape: &ID2D1PathGeometry1,
        bubble: &Bubble,
        island: &Matrix3x2,
        target: &ID2D1Bitmap1,
    ) -> Result<()> {
        // SAFETY: the context is between BeginDraw and EndDraw; the target is
        // switched to the command list and restored before returning. The
        // property values match their declared types.
        unsafe {
            let list = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&list);
            self.dc.SetTransform(&Matrix3x2::identity());
            // Opaque, for the threshold; the tint comes after.
            self.brush.SetColor(&ISLAND_COLOR);
            self.dc.FillGeometry(shape, &self.brush, None);
            self.bubble_shape(bubble, ISLAND_COLOR);
            list.Close()?;
            self.dc.SetTarget(target);

            self.goo_blur.SetInput(0, &list, true);
            self.goo_blur.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &bubble.goo.to_le_bytes(),
            )?;
            // The blurred edge rises by 1 / (goo * sqrt(2 pi)) per DIP. This
            // gain makes it rise in one pixel, like an antialiased edge.
            let gain = bubble.goo * std::f32::consts::TAU.sqrt() * self.dpi / 96.0;
            // Rows are the inputs (R, G, B, A, 1) and columns the outputs
            // (R, G, B, A). The island is black, so only the alpha matters.
            let mut matrix = [0.0f32; 20];
            matrix[3 * 4 + 3] = gain;
            matrix[4 * 4 + 3] = 0.5 - gain * GOO_THRESHOLD;
            let bytes: Vec<u8> = matrix.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.goo_threshold.SetValue(
                D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                D2D1_PROPERTY_TYPE_MATRIX_5X4,
                &bytes,
            )?;
            self.dc.SetTransform(island);
            let liquid = if self.fill.a < 1.0 {
                &self.goo_tint
            } else {
                &self.goo_threshold
            };
            self.dc.DrawImage(
                &liquid.GetOutput()?,
                None,
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            Ok(())
        }
    }

    fn bubble_shape(&self, bubble: &Bubble, fill: D2D1_COLOR_F) {
        let color = D2D1_COLOR_F {
            a: bubble.opacity * fill.a,
            ..fill
        };
        self.ellipse(bubble.center_x, bubble.center_y, bubble.radius, color);
    }

    /// The level's icon inside a ring that fills up clockwise from the top.
    fn bubble_content(&self, bubble: &Bubble, level: &Level, position: f32) -> Result<()> {
        const WIDTH: f32 = 2.5;
        if bubble.content_opacity <= MIN_OPACITY {
            return Ok(());
        }
        let fade = |color| D2D1_COLOR_F {
            a: bubble.content_opacity,
            ..color
        };
        let (icon, ink) = level_look(level);
        let (x, y) = (bubble.center_x, bubble.center_y);
        self.text
            .draw_centered_icon(&self.dc, &self.brush, icon, fade(ink), x, y);

        let radius = bubble.radius - 4.5;
        let circle = D2D1_ELLIPSE {
            point: Vector2::new(x, y),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: the sink is used only between Open and Close; the context is
        // drawing.
        unsafe {
            self.brush.SetColor(&fade(gray(0.22)));
            self.dc.DrawEllipse(&circle, &self.brush, WIDTH, None);
            self.brush.SetColor(&fade(ink));
            if position >= 0.999 {
                self.dc.DrawEllipse(&circle, &self.brush, WIDTH, None);
            } else if position > 0.001 {
                let (sin, cos) = (std::f32::consts::TAU * position).sin_cos();
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(Vector2::new(x, y - radius), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2::new(x + radius * sin, y - radius * cos),
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if position > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.dc
                    .DrawGeometry(&path, &self.brush, WIDTH, &self.round_ends);
            }
        }
        Ok(())
    }

    /// Draws the content into a command list, then composites it blurred,
    /// faded and clipped to the island shape.
    fn draw_content(
        &self,
        frame: &Frame,
        media: &View,
        shape: &ID2D1PathGeometry1,
        island: Matrix3x2,
        center: Vector2,
        target: &ID2D1Bitmap1,
    ) -> Result<()> {
        // SAFETY: the context is between BeginDraw and EndDraw; the target is
        // switched to the command list and restored before returning.
        unsafe {
            self.dc.SetTransform(&Matrix3x2::identity());
            // Lists can't be recorded inside another one, so the pieces that
            // are changing go first.
            let artwork = self.record_changing(&frame.artwork, || self.song_artwork(frame))?;
            let text = self.record_changing(&frame.text, || self.song_text(frame))?;

            let list = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&list);
            match &artwork {
                Some(list) => {
                    let (x, y, size, _) = artwork_place(frame);
                    let pivot = Vector2::new(x + size / 2.0, y + size / 2.0);
                    self.draw_changing(list, &frame.artwork, &self.artwork_blur, pivot)?;
                }
                None => self.song_artwork(frame),
            }
            match &text {
                Some(list) => {
                    let (x, y) = text_place(frame);
                    let pivot = Vector2::new(x, y + text::SONG_HEIGHT / 2.0);
                    self.draw_changing(list, &frame.text, &self.text_blur, pivot)?;
                }
                None => self.song_text(frame),
            }
            self.content_shapes(frame, media)?;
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
            let result = self.draw_blurred(&list, frame.content_blur, &self.blur);
            self.dc.PopLayer();
            result
        }
    }

    /// Records a piece on its own while it is fading, so it can be drawn with
    /// its own opacity, scale and blur. `None` when it can be drawn directly.
    fn record_changing(
        &self,
        look: &Look,
        draw: impl FnOnce(),
    ) -> Result<Option<ID2D1CommandList>> {
        if *look == Look::REST {
            return Ok(None);
        }
        // SAFETY: the context is drawing; the caller sets the next target.
        unsafe {
            let list = self.dc.CreateCommandList()?;
            self.dc.SetTarget(&list);
            draw();
            list.Close()?;
            Ok(Some(list))
        }
    }

    /// Draws a piece recorded by [`Self::record_changing`], scaled around
    /// `pivot`.
    fn draw_changing(
        &self,
        list: &ID2D1CommandList,
        look: &Look,
        blur: &ID2D1Effect,
        pivot: Vector2,
    ) -> Result<()> {
        if look.opacity <= MIN_OPACITY {
            return Ok(());
        }
        let layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F {
                left: f32::MIN,
                top: f32::MIN,
                right: f32::MAX,
                bottom: f32::MAX,
            },
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: look.opacity,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        // SAFETY: recorded into the content's command list; the layer is
        // popped and the transform restored.
        unsafe {
            self.dc.PushLayer(&layer, None);
            self.dc
                .SetTransform(&Matrix3x2::scale_around(look.scale, look.scale, pivot));
            let result = self.draw_blurred(list, look.blur, blur);
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.PopLayer();
            result
        }
    }

    /// Draws a command list, through `effect` if there is any blur.
    fn draw_blurred(&self, list: &ID2D1CommandList, blur: f32, effect: &ID2D1Effect) -> Result<()> {
        // SAFETY: the context is drawing and the list is closed.
        unsafe {
            if blur <= MIN_BLUR {
                self.dc.DrawImage(
                    list,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                return Ok(());
            }
            effect.SetInput(0, list, true);
            effect.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &blur.to_le_bytes(),
            )?;
            self.dc.DrawImage(
                &effect.GetOutput()?,
                None,
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            Ok(())
        }
    }

    fn song_artwork(&self, frame: &Frame) {
        let shown = match frame.content {
            Content::Compact => true,
            Content::Expanded => frame.layout.player.is_some(),
            _ => false,
        };
        if shown {
            let (x, y, size, radius) = artwork_place(frame);
            self.album_art(x, y, size, radius);
        }
    }

    fn song_text(&self, frame: &Frame) {
        if frame.content == Content::Expanded && frame.layout.player.is_some() {
            let (x, y) = text_place(frame);
            self.text.draw_song(&self.dc, &self.brush, x, y);
        }
    }

    /// The rest of the content, anchored to the island's current edges.
    fn content_shapes(&self, frame: &Frame, media: &View) -> Result<()> {
        let left = frame.center_x - frame.width / 2.0;
        let right = frame.center_x + frame.width / 2.0;
        let top = frame.top;
        match frame.content {
            Content::None => {}
            Content::Compact => {
                let mid = top + frame.height / 2.0;
                for (i, h) in frame.wave.iter().enumerate() {
                    let x = right - 18.0 - (frame.wave.len() - 1 - i) as f32 * 5.5;
                    self.rounded(x - 1.5, mid - h / 2.0, 3.0, *h, 1.5, GREEN);
                }
            }
            Content::Level => {
                let mid = top + frame.height / 2.0;
                self.level(media.level, frame.level, left + 14.0, right - 16.0, mid);
            }
            Content::Expanded => {
                if let Some(player) = frame.layout.player {
                    let y = top + player + 108.0;
                    self.progress(media, left + 20.0, right - 20.0, y);
                    for button in Button::ALL {
                        self.button(button, frame, media)?;
                    }
                }
                self.shelf_row(frame, media);
            }
        }
        Ok(())
    }

    /// The files on the shelf, under the player; while files are dragged
    /// over, also a place to drop them.
    fn shelf_row(&self, frame: &Frame, media: &View) {
        let left = frame.center_x - frame.width / 2.0;
        let right = frame.center_x + frame.width / 2.0;
        if let Some(y) = frame.layout.separator {
            let y = frame.top + y;
            self.rounded(left + 20.0, y, right - left - 40.0, 1.0, 0.5, gray(0.2));
        }
        let Some(top) = ShelfRow::top(frame) else {
            return;
        };
        if self.shelf.is_empty() && !media.shelf_drop {
            return;
        }
        if media.shelf_drop {
            self.rounded(
                left + 14.0,
                top + 4.0,
                right - left - 28.0,
                62.0,
                14.0,
                gray(0.13),
            );
            if self.shelf.is_empty() {
                self.text.draw_label(
                    &self.dc,
                    &self.brush,
                    "Drop files to keep them here",
                    gray(0.6),
                    left + 112.0,
                    top + 35.0,
                );
            }
        }
        for (index, tile) in self.shelf.iter().enumerate() {
            let x = ShelfRow::tile_left(frame, index);
            if media.shelf_hovered == Some(index) {
                self.rounded(
                    x + 2.0,
                    top + 4.0,
                    ShelfRow::TILE_WIDTH - 4.0,
                    62.0,
                    12.0,
                    gray(0.18),
                );
            }
            if let Some(icon) = &tile.icon {
                let rect = D2D_RECT_F {
                    left: x + 12.0,
                    top: top + 10.0,
                    right: x + 48.0,
                    bottom: top + 46.0,
                };
                // SAFETY: called while drawing.
                unsafe {
                    self.dc.DrawBitmap(
                        icon,
                        Some(&rect),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
            }
            self.text.draw_layout(
                &self.dc,
                &self.brush,
                &tile.name,
                gray(0.85),
                x + 2.0,
                top + 48.0,
            );
        }
    }

    /// An orange dot at the right of the main pill while an app records.
    fn microphone_dot(&self, frame: &Frame, media: &View) {
        if !media.microphone {
            return;
        }
        let right = frame.center_x + frame.width / 2.0;
        let (x, y) = if frame.content == Content::Expanded {
            (right - 24.0, frame.top + 20.0)
        } else {
            (right - 9.0, frame.top + frame.height / 2.0)
        };
        self.ellipse(x, y, 3.0, ORANGE);
    }

    /// Icon, bar and percentage, centered on `y`. `position` is the animated
    /// position of the bar.
    fn level(&self, level: Option<Level>, position: f32, left: f32, right: f32, y: f32) {
        const HEIGHT: f32 = 6.0;
        let Some(level) = level else {
            return;
        };
        let (icon, ink) = level_look(&level);
        self.text
            .draw_icon(&self.dc, &self.brush, icon, ink, left, y);
        let label = match level {
            Level::Timer(reading) if reading.done => Some("Time's up"),
            Level::Microphone => Some(self.notice.as_str()),
            _ => None,
        };
        if let Some(label) = label {
            self.text
                .draw_label(&self.dc, &self.brush, label, ink, left + 32.0, y);
            return;
        }
        let label = level.label();
        self.text
            .draw_number(&self.dc, &self.brush, &label, ink, right, y);

        // Room for the number: a percentage, or a clock.
        let room = match level {
            Level::Timer(reading) if reading.seconds >= 3600 => 56.0,
            Level::Timer(_) => 42.0,
            _ => 34.0,
        };
        let bar = left + 30.0;
        let width = right - room - bar;
        let top = y - HEIGHT / 2.0;
        self.rounded(bar, top, width, HEIGHT, HEIGHT / 2.0, gray(0.22));
        let filled = width * position;
        if filled >= 0.5 {
            // Rounded ends need at least a full circle.
            let filled = filled.max(HEIGHT);
            self.rounded(bar, top, filled, HEIGHT, HEIGHT / 2.0, ink);
        }
    }

    /// Elapsed time, bar and remaining time, centered on `y`.
    fn progress(&self, media: &View, left: f32, right: f32, y: f32) {
        const LABEL: f32 = 46.0;
        const HEIGHT: f32 = 5.0;
        let top = y - HEIGHT / 2.0;
        let bar = left + LABEL;
        let width = right - LABEL - bar;
        self.rounded(bar, top, width, HEIGHT, HEIGHT / 2.0, gray(0.22));
        let Some((elapsed, total)) = media.progress else {
            return;
        };
        // Rounded ends need at least a full circle.
        let filled = (width * (elapsed / total).clamp(0.0, 1.0)).max(HEIGHT);
        self.rounded(bar, top, filled, HEIGHT, HEIGHT / 2.0, gray(0.85));
        self.text
            .draw_times(&self.dc, &self.brush, (elapsed, total), (left, right), y);
    }

    fn button(&self, button: Button, frame: &Frame, media: &View) -> Result<()> {
        let (x, y) = button.center(frame);
        let enabled = match button {
            Button::Previous => media.controls.previous,
            Button::PlayPause => media.controls.play_pause,
            Button::Next => media.controls.next,
        };
        if enabled && media.pressed == Some(button) {
            self.ellipse(x, y, Button::RADIUS, gray(0.28));
        } else if enabled && media.hovered == Some(button) {
            self.ellipse(x, y, Button::RADIUS, gray(0.16));
        }
        let ink = gray(if enabled { 1.0 } else { 0.3 });
        match button {
            Button::PlayPause if media.playing => {
                self.rounded(x - 7.5, y - 9.5, 5.0, 19.0, 1.5, ink);
                self.rounded(x + 2.5, y - 9.5, 5.0, 19.0, 1.5, ink);
                Ok(())
            }
            // A triangle looks centered when shifted towards its point.
            Button::PlayPause => self.triangle(x - 6.0, x + 10.5, y, 10.0, ink),
            Button::Previous => {
                self.triangle(x, x - 11.5, y, 7.0, ink)?;
                self.triangle(x + 11.0, x - 0.5, y, 7.0, ink)
            }
            Button::Next => {
                self.triangle(x, x + 11.5, y, 7.0, ink)?;
                self.triangle(x - 11.0, x + 0.5, y, 7.0, ink)
            }
        }
    }

    /// A triangle from a vertical base at `base` to a point at `tip`.
    fn triangle(&self, base: f32, tip: f32, y: f32, half: f32, color: D2D1_COLOR_F) -> Result<()> {
        // SAFETY: the sink is used only between Open and Close; the fill is
        // recorded into the command list.
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(Vector2::new(base, y - half), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(tip, y));
            sink.AddLine(Vector2::new(base, y + half));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            self.brush.SetColor(&color);
            self.dc.FillGeometry(&path, &self.brush, None);
        }
        Ok(())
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

/// Whether the content can be drawn straight onto the island: nothing fades,
/// scales or blurs, and the shape is big enough to need no clipping.
fn content_at_rest(frame: &Frame) -> bool {
    let fits = match frame.content {
        Content::None => false,
        Content::Compact | Content::Level => frame.height <= 60.0,
        Content::Expanded => frame.height >= 170.0 && frame.width >= 380.0,
    };
    fits && frame.content_opacity >= 1.0
        && frame.content_scale == 1.0
        && frame.content_blur <= MIN_BLUR
        && frame.artwork == Look::REST
        && frame.text == Look::REST
}

/// Icon and color of a level.
fn level_look(level: &Level) -> (&'static str, D2D1_COLOR_F) {
    let white = gray(1.0);
    match level {
        Level::Volume(volume) if volume.is_silent() => (text::ICON_MUTED, gray(0.55)),
        Level::Volume(volume) => match volume.percent() {
            0..=33 => (text::ICON_VOLUME_LOW, white),
            34..=66 => (text::ICON_VOLUME_MEDIUM, white),
            _ => (text::ICON_VOLUME_HIGH, white),
        },
        Level::Brightness(_) => (text::ICON_BRIGHTNESS, white),
        Level::Battery(battery) => {
            let icon = text::battery_icon(battery.percent, battery.plugged);
            let ink = match battery {
                _ if battery.plugged => GREEN,
                _ if battery.is_low() => RED,
                _ => white,
            };
            (icon, ink)
        }
        Level::Timer(reading) if reading.done => (text::ICON_ALARM, ORANGE),
        Level::Timer(reading) if reading.stopwatch => (text::ICON_STOPWATCH, white),
        Level::Timer(_) => (text::ICON_TIMER, ORANGE),
        Level::Microphone => (text::ICON_MICROPHONE, ORANGE),
    }
}

/// Left, top, side and corner radius of the artwork.
fn artwork_place(frame: &Frame) -> (f32, f32, f32, f32) {
    let left = frame.center_x - frame.width / 2.0;
    if frame.content == Content::Expanded {
        let player = frame.layout.player.unwrap_or(0.0);
        (left + 20.0, frame.top + player + 20.0, 64.0, 14.0)
    } else {
        (left + 9.0, frame.top + frame.height / 2.0 - 12.0, 24.0, 6.0)
    }
}

/// Top left corner of the title and artist in the expanded view.
fn text_place(frame: &Frame) -> (f32, f32) {
    let left = frame.center_x - frame.width / 2.0;
    let player = frame.layout.player.unwrap_or(0.0);
    (left + 100.0, frame.top + player + 31.0)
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

/// The island's transform on a surface whose drawing starts at `base`, and
/// the center it scales around.
fn island_transform(frame: &Frame, base: Matrix3x2) -> (Matrix3x2, Vector2) {
    let center = Vector2::new(frame.center_x, frame.top + frame.height / 2.0);
    let island = Matrix3x2::scale_around(frame.scale, frame.scale, center) * base;
    (island, center)
}

thread_local! {
    /// Windows.UI.Composition needs a dispatcher queue on the thread that
    /// uses it. There can only be one, and it has to outlive every renderer.
    static QUEUE: OnceCell<DispatcherQueueController> = const { OnceCell::new() };
}

fn dispatcher_queue() -> Result<()> {
    QUEUE.with(|queue| {
        if queue.get().is_none() {
            let options = DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                // `main` already made this thread a COM apartment.
                apartmentType: DQTAT_COM_NONE,
            };
            // SAFETY: plain call with a filled-in struct.
            let controller = unsafe { CreateDispatcherQueueController(options)? };
            let _ = queue.set(controller);
        }
        Ok(())
    })
}

/// Size of the canvas in physical pixels for a DPI.
pub fn canvas_pixels(dpi: f32) -> (u32, u32) {
    let scale = dpi / 96.0;
    (
        (CANVAS_WIDTH * scale).ceil() as u32,
        (CANVAS_HEIGHT * scale).ceil() as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_leaves_empty_pixels_empty() {
        // The steepness at 100% scale, the lowest there is.
        let gain = MIN_GOO * std::f32::consts::TAU.sqrt();
        assert!(0.5 - gain * GOO_THRESHOLD <= 0.0);
    }
}
