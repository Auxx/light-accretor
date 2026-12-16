//! A reader for the JPEG XL header, up to the tone mapping fields of the
//! image metadata, for the intensity target libvips doesn't expose (LV-11).

/// The intensity target in nits from a JPEG XL file's header, or `None`
/// when it has no tone mapping fields. (Stub until Task 1 lands.)
pub fn intensity_target(_bytes: &[u8]) -> crate::Result<Option<f64>> {
    todo!()
}
