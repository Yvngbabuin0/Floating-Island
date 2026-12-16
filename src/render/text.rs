//! DirectWrite text: the song's title and artist, and the times.

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{HSTRING, PCWSTR, Result, w};
use windows_numerics::Vector2;

use super::gray;

/// The interface and icon fonts of Windows 11.
const TEXT_FONT: PCWSTR = w!("Segoe UI Variable Text");
const ICON_FONT: PCWSTR = w!("Segoe Fluent Icons");

/// Room for the title and artist; longer text ends in an ellipsis.
const SONG_WIDTH: f32 = 280.0;
const TITLE_HEIGHT: f32 = 22.0;
const ARTIST_HEIGHT: f32 = 20.0;
/// Height of the title and artist together.
pub const SONG_HEIGHT: f32 = TITLE_HEIGHT + ARTIST_HEIGHT;

/// Glyphs of the Windows 11 icon font. The four speakers share their body, so
/// only the waves change from one to the next.
pub const ICON_MUTED: &str = "\u{E74F}";
pub const ICON_VOLUME_LOW: &str = "\u{E993}";
pub const ICON_VOLUME_MEDIUM: &str = "\u{E994}";
pub const ICON_VOLUME_HIGH: &str = "\u{E995}";
pub const ICON_BRIGHTNESS: &str = "\u{E706}";
pub const ICON_TIMER: &str = "\u{E823}";
pub const ICON_STOPWATCH: &str = "\u{E916}";
pub const ICON_ALARM: &str = "\u{EA8F}";
pub const ICON_MICROPHONE: &str = "\u{E720}";

/// A battery filled to the nearest tenth, with a bolt when `plugged`.
pub fn battery_icon(percent: u32, plugged: bool) -> &'static str {
    const PLAIN: [&str; 11] = [
        "\u{E850}", "\u{E851}", "\u{E852}", "\u{E853}", "\u{E854}", "\u{E855}", "\u{E856}",
        "\u{E857}", "\u{E858}", "\u{E859}", "\u{E83F}",
    ];
    const PLUGGED: [&str; 11] = [
        "\u{E85A}", "\u{E85B}", "\u{E85C}", "\u{E85D}", "\u{E85E}", "\u{E85F}", "\u{E860}",
        "\u{E861}", "\u{E862}", "\u{E83E}", "\u{EA93}",
    ];
    let icons = if plugged { PLUGGED } else { PLAIN };
    icons[((percent + 5) / 10).min(10) as usize]
}

pub struct Text {
    factory: IDWriteFactory,
    title_format: IDWriteTextFormat,
    artist_format: IDWriteTextFormat,
    elapsed_format: IDWriteTextFormat,
    remaining_format: IDWriteTextFormat,
    number_format: IDWriteTextFormat,
    icon_format: IDWriteTextFormat,
    small_icon_format: IDWriteTextFormat,
    file_format: IDWriteTextFormat,
    song: Option<(IDWriteTextLayout, IDWriteTextLayout)>,
}

impl Text {
    pub fn new() -> Result<Self> {
        // SAFETY: plain factory creation.
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let elapsed_format = format(&factory, TEXT_FONT, 11.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let remaining_format = format(&factory, TEXT_FONT, 11.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let number_format = format(&factory, TEXT_FONT, 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let small_icon_format = format(&factory, ICON_FONT, 14.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let file_format = format(&factory, TEXT_FONT, 11.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        // SAFETY: plain setters on our own formats.
        unsafe {
            elapsed_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            remaining_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            small_icon_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            file_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            number_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        }
        Ok(Self {
            title_format: format(&factory, TEXT_FONT, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            artist_format: format(&factory, TEXT_FONT, 13.0, DWRITE_FONT_WEIGHT_NORMAL)?,
            elapsed_format,
            remaining_format,
            number_format,
            small_icon_format,
            file_format,
            icon_format: format(&factory, ICON_FONT, 16.0, DWRITE_FONT_WEIGHT_NORMAL)?,
            factory,
            song: None,
        })
    }

    pub fn set_song(&mut self, title: &str, artist: &str) -> Result<()> {
        self.song = Some((
            self.layout(title, &self.title_format, TITLE_HEIGHT)?,
            self.layout(artist, &self.artist_format, ARTIST_HEIGHT)?,
        ));
        Ok(())
    }

    fn layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        // SAFETY: the factory copies the string.
        unsafe {
            self.factory
                .CreateTextLayout(&HSTRING::from(text), format, SONG_WIDTH, height)
        }
    }

    /// Title and artist with their top left corner at (`x`, `y`).
    pub fn draw_song(&self, dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, x: f32, y: f32) {
        let Some((title, artist)) = &self.song else {
            return;
        };
        for (layout, y, color) in [(title, y, gray(1.0)), (artist, y + TITLE_HEIGHT, gray(0.6))] {
            // SAFETY: called while recording into the command list.
            unsafe {
                brush.SetColor(&color);
                dc.DrawTextLayout(
                    Vector2::new(x, y),
                    layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
        }
    }

    /// Elapsed time at the left and remaining time at the right, centered
    /// vertically on `y`.
    pub fn draw_times(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        (elapsed, total): (f32, f32),
        (left, right): (f32, f32),
        y: f32,
    ) {
        let (elapsed, remaining) = times(elapsed, total);
        let color = gray(0.6);
        line(
            dc,
            brush,
            &elapsed,
            &self.elapsed_format,
            color,
            (left, right),
            y,
        );
        line(
            dc,
            brush,
            &remaining,
            &self.remaining_format,
            color,
            (left, right),
            y,
        );
    }

    /// An icon with its left edge at `x`, centered vertically on `y`.
    pub fn draw_icon(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        icon: &str,
        color: D2D1_COLOR_F,
        x: f32,
        y: f32,
    ) {
        line(dc, brush, icon, &self.icon_format, color, (x, x + 24.0), y);
    }

    /// An icon centered on a point.
    pub fn draw_centered_icon(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        icon: &str,
        color: D2D1_COLOR_F,
        x: f32,
        y: f32,
    ) {
        let format = &self.small_icon_format;
        line(dc, brush, icon, format, color, (x - 12.0, x + 12.0), y);
    }

    /// A number that ends at `right`, centered vertically on `y`.
    pub fn draw_number(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        number: &str,
        color: D2D1_COLOR_F,
        right: f32,
        y: f32,
    ) {
        line(
            dc,
            brush,
            number,
            &self.number_format,
            color,
            (right - 60.0, right),
            y,
        );
    }

    /// A file's name, centered in `width` and cut with an ellipsis.
    pub fn file_name(&self, name: &str, width: f32) -> Result<IDWriteTextLayout> {
        // SAFETY: the factory copies the string.
        unsafe {
            self.factory
                .CreateTextLayout(&HSTRING::from(name), &self.file_format, width, 16.0)
        }
    }

    /// A layout with its top left corner at (`x`, `y`).
    pub fn draw_layout(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        layout: &IDWriteTextLayout,
        color: D2D1_COLOR_F,
        x: f32,
        y: f32,
    ) {
        // SAFETY: called while drawing.
        unsafe {
            brush.SetColor(&color);
            dc.DrawTextLayout(
                Vector2::new(x, y),
                layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    /// A short line of text from `left`, centered vertically on `y`.
    pub fn draw_label(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        label: &str,
        color: D2D1_COLOR_F,
        left: f32,
        y: f32,
    ) {
        line(
            dc,
            brush,
            label,
            &self.title_format,
            color,
            (left, left + SONG_WIDTH),
            y,
        );
    }
}

/// Draws one line of text between `left` and `right`, centered vertically on
/// `y`. The format decides the alignment.
fn line(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    text: &str,
    format: &IDWriteTextFormat,
    color: D2D1_COLOR_F,
    (left, right): (f32, f32),
    y: f32,
) {
    let rect = D2D_RECT_F {
        left,
        top: y - 10.0,
        right,
        bottom: y + 10.0,
    };
    // SAFETY: called while recording into the command list.
    unsafe {
        brush.SetColor(&color);
        dc.DrawText(
            &HSTRING::from(text),
            format,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// One line of text, cut with an ellipsis.
fn format(
    factory: &IDWriteFactory,
    font: PCWSTR,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> Result<IDWriteTextFormat> {
    // SAFETY: plain object creation with valid arguments.
    unsafe {
        let format = factory.CreateTextFormat(
            font,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;
        Ok(format)
    }
}

/// Elapsed and remaining time. Both are whole seconds that add up to the
/// total, so they change at the same moment.
fn times(elapsed: f32, total: f32) -> (String, String) {
    let total = total.max(0.0) as u32;
    let elapsed = (elapsed.max(0.0) as u32).min(total);
    (clock(elapsed), format!("-{}", clock(total - elapsed)))
}

fn clock(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_add_up_to_the_total() {
        let check = |elapsed, total, left: &str, right: &str| {
            assert_eq!(times(elapsed, total), (left.into(), right.into()));
        };
        check(0.0, 215.4, "0:00", "-3:35");
        check(65.9, 215.4, "1:05", "-2:30");
        check(999.0, 215.4, "3:35", "-0:00");
        check(3725.0, 7325.0, "1:02:05", "-1:00:00");
    }
}
