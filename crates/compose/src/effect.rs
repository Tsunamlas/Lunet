//! Minimal effect graph nodes for `CompositionEffectFactory`: the compositor only needs to be
//! told which Direct2D effect it is and what its properties are.
use windows::core::*;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;

pub enum Value {
    F32(f32),
    U32(u32),
    Matrix([f32; 6]),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct Effect {
    id: GUID,
    values: Vec<Value>,
    source: IGraphicsEffectSource,
    map: Option<IGraphicsEffectSource>,
}

impl Effect {
    /// Linear interpolation, a hard border and a displacement across the short axis.
    pub fn translate(source: IGraphicsEffectSource, y: f32) -> IGraphicsEffect {
        Effect { id: CLSID_D2D12DAffineTransform, values: vec![Value::U32(1), Value::U32(1), Value::Matrix([1., 0., 0., 1., 0., y]), Value::F32(0.)], source, map: None }.into()
    }
    pub fn layer(base: IGraphicsEffectSource, foreground: IGraphicsEffectSource, mask: bool) -> IGraphicsEffect {
        use windows::Win32::Graphics::Direct2D::Common::*;
        let mode = if mask { D2D1_COMPOSITE_MODE_SOURCE_IN } else { D2D1_COMPOSITE_MODE_SOURCE_OVER };
        Effect { id: CLSID_D2D1Composite, values: vec![Value::U32(mode.0 as u32)], source: base, map: Some(foreground) }.into()
    }
    pub fn saturation(source: IGraphicsEffectSource, amount: f32) -> IGraphicsEffect {
        Effect { id: CLSID_D2D1Saturation, values: vec![Value::F32(amount)], source, map: None }.into()
    }
    pub fn blur(source: IGraphicsEffectSource, sigma: f32) -> IGraphicsEffect {
        // Avoid reduced-resolution Gaussian samples at small radii. Keep
        // hard borders so the background never darkens near a screen edge.
        let quality = D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY.0 as u32;
        let border = Common::D2D1_BORDER_MODE_HARD.0 as u32;
        Effect { id: CLSID_D2D1GaussianBlur, values: vec![Value::F32(sigma), Value::U32(quality), Value::U32(border)], source, map: None }.into()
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
    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.values.get(i as usize) {
            Some(Value::Matrix(v)) => PropertyValue::CreateSingleArray(v)?.cast(),
            Some(Value::F32(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Value::U32(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            None => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        match index {
            0 => Ok(self.source.clone()),
            1 => self.map.clone().ok_or_else(|| E_INVALIDARG.into()),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1 + u32::from(self.map.is_some()))
    }
}
