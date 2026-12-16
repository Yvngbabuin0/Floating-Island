//! Direct2D effects for Windows.UI.Composition.
//!
//! The blur of what is behind the window can't go through a mask brush, only
//! through an effect. Windows.UI.Composition describes effects with interfaces
//! that Win2D implements in C#, so this module does it by hand, for the two
//! effects the glass style needs.

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::UI::Composition::CompositionEffectSourceParameter;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::{CLSID_D2D1AlphaMask, CLSID_D2D1ColorMatrix};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{Error, GUID, HSTRING, Interface, PCWSTR, Result, implement};

/// An input of an effect.
#[derive(Clone)]
pub enum Source {
    /// A brush, given later with `SetSourceParameter` under this name.
    Parameter(&'static str),
    Effect(Box<Effect>),
}

/// A property value, in the order of the Direct2D effect's properties.
#[derive(Clone)]
enum Property {
    Floats(Vec<f32>),
    U32(u32),
    Bool(bool),
}

/// Kept as plain data, since COM objects can't be stored in an object that
/// may be shared across threads: they are created when Windows asks.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
#[derive(Clone)]
pub struct Effect {
    id: GUID,
    sources: Vec<Source>,
    properties: Vec<Property>,
}

impl Effect {
    /// Shows `source` where `mask` is opaque.
    pub fn alpha_mask(source: Source, mask: Source) -> Self {
        Self {
            id: CLSID_D2D1AlphaMask,
            sources: vec![source, mask],
            properties: Vec::new(),
        }
    }

    /// Multiplies the opacity of `source` by `gain`, up to fully opaque.
    pub fn opacity_gain(source: Source, gain: f32) -> Self {
        // Rows are the inputs (R, G, B, A, 1) and columns the outputs.
        let mut matrix = vec![0.0f32; 20];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[15] = gain;
        Self {
            id: CLSID_D2D1ColorMatrix,
            sources: vec![source],
            properties: vec![
                Property::Floats(matrix),
                // D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED.
                Property::U32(1),
                // Clamp the output, so opacity stops at 1.
                Property::Bool(true),
            ],
        }
    }

    pub fn create(self) -> IGraphicsEffect {
        self.into()
    }
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }

    fn GetNamedPropertyMapping(
        &self,
        _: &PCWSTR,
        _: *mut u32,
        _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // No property is animated, so none needs a name.
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.properties.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let value = match self.properties.get(index as usize) {
            Some(Property::Floats(values)) => PropertyValue::CreateSingleArray(values)?,
            Some(Property::U32(value)) => PropertyValue::CreateUInt32(*value)?,
            Some(Property::Bool(value)) => PropertyValue::CreateBoolean(*value)?,
            None => return Err(E_INVALIDARG.into()),
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        match self.sources.get(index as usize) {
            Some(Source::Parameter(name)) => {
                CompositionEffectSourceParameter::Create(&HSTRING::from(*name))?.cast()
            }
            Some(Source::Effect(effect)) => (**effect).clone().create().cast(),
            None => Err(Error::from(E_INVALIDARG)),
        }
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}
