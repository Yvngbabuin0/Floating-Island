//! Direct2D's alpha mask as a composition effect.
//!
//! The blur of what is behind the window can't go through a mask brush, only
//! through an effect. Windows.UI.Composition describes effects with interfaces
//! that Win2D implements in C#, so this one does it by hand.

use windows::Foundation::IPropertyValue;
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::UI::Composition::CompositionEffectSourceParameter;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::CLSID_D2D1AlphaMask;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{Error, GUID, HSTRING, Interface, PCWSTR, Result, implement};

/// The names to give the brushes with `SetSourceParameter`.
pub const SOURCE: &str = "source";
pub const MASK: &str = "mask";

/// Shows `SOURCE` where `MASK` is opaque.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct AlphaMask;

/// In the order of the Direct2D effect's inputs. Kept as names, since COM
/// objects can't be stored in an object that may be shared across threads.
const SOURCES: [&str; 2] = [SOURCE, MASK];

impl AlphaMask {
    pub fn create() -> IGraphicsEffect {
        AlphaMask.into()
    }
}

impl IGraphicsEffect_Impl for AlphaMask_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::from("AlphaMask"))
    }

    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for AlphaMask_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for AlphaMask_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1AlphaMask)
    }

    fn GetNamedPropertyMapping(
        &self,
        _: &PCWSTR,
        _: *mut u32,
        _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // It has no properties.
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetProperty(&self, _: u32) -> Result<IPropertyValue> {
        Err(E_INVALIDARG.into())
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        let name = SOURCES
            .get(index as usize)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        CompositionEffectSourceParameter::Create(&HSTRING::from(*name))?.cast()
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(SOURCES.len() as u32)
    }
}
