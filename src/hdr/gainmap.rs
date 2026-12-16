//! Gain map application (REQ-HDR-005, ISO 21496-1): the metadata of a gain
//! map JPEG, the weight for a display headroom and the gain map applied to
//! the base image.

use rs_vips::VipsImage;

use crate::Result;

/// A gain map's metadata (ISO 21496-1), per channel where it has three.
#[derive(Clone, Debug, PartialEq)]
pub struct GainMapMeta {
    pub min_content_boost: [f64; 3],
    pub max_content_boost: [f64; 3],
    pub gamma: [f64; 3],
    pub offset_sdr: [f64; 3],
    pub offset_hdr: [f64; 3],
    pub hdr_capacity_min: f64,
    pub hdr_capacity_max: f64,
    pub use_base_colour_space: bool,
}

impl GainMapMeta {
    /// Reads the `gainmap-*` fields of a `uhdrload`ed image.
    pub fn read(image: &VipsImage) -> Result<GainMapMeta> {
        let _ = image;
        todo!("REQ-HDR-005: read the gain map metadata")
    }
}

/// The ISO 21496-1 weight for a display headroom (× SDR white).
pub fn weight(meta: &GainMapMeta, headroom: f64) -> f64 {
    let _ = (meta, headroom);
    todo!("REQ-HDR-005: the ISO 21496-1 weight")
}

/// Applies a gain map (1 or 3 bands, any size, upsampled bilinearly) to
/// the base image's linear RGB pixels, at a weight.
///
/// `base` and the returned pixels are linear light in the base image's own
/// colour primaries (1.0 = SDR white), interleaved RGB; the caller converts
/// to and from them. A 1-band map uses channel 0's gain and metadata for
/// all three channels.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    base: &[f32],
    width: usize,
    height: usize,
    map: &[u8],
    map_width: usize,
    map_height: usize,
    bands: usize,
    meta: &GainMapMeta,
    weight: f64,
) -> Vec<f32> {
    let _ = (
        base, width, height, map, map_width, map_height, bands, meta, weight,
    );
    todo!("REQ-HDR-005: apply the gain map")
}
