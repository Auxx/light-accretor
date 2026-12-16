//! HDR conversions (REQ-HDR): the knee curve of tone mapping, the light
//! levels of HDR results, the source's peak brightness, and gain map JPEGs.

pub mod gainmap;
pub mod light;
pub mod make_gainmap;
pub mod peak;
pub mod tonemap;
