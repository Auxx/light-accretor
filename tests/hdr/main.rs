//! The HDR conversions (REQ-HDR-001 to 007): HDR results with their light
//! levels, tone mapping, and gain map JPEGs.

#[path = "../common/mod.rs"]
mod common;

mod gain_map_sources;
mod making_gain_maps;
mod reference;
mod results;
mod tone_mapping;
