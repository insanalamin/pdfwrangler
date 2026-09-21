#[derive(Debug, Clone, PartialEq)]
pub enum ColorSpace {
    DeviceGray,
    DeviceRgb,
    DeviceCmyk,
    /// A colour space the interpreter does not model (e.g. an ICCBased/named
    /// space selected via `/CS0 cs`). Retained so painting operations degrade
    /// gracefully instead of aborting text extraction.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderingIntent {
    RelativeColorimetric,
    AbsoluteColorimetric,
    Perceptual,
    Saturation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorParams {
    pub intent: RenderingIntent,
    pub black_point_compensation: bool,
    pub overprint: bool,
    pub overprint_mode: u8,
}

impl Default for ColorParams {
    fn default() -> Self {
        Self {
            intent: RenderingIntent::RelativeColorimetric,
            black_point_compensation: false,
            overprint: false,
            overprint_mode: 0,
        }
    }
}
