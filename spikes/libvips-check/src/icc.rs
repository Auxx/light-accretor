//! Just enough ICC parsing to say what a profile is: version, colour space,
//! description, and the `cicp` tag (ICC v4.4) that DaVinci Resolve uses to
//! mark HDR PNGs.

pub struct Summary {
    pub version: String,
    pub class: String,
    pub colour_space: String,
    pub description: Option<String>,
    /// colour primaries, transfer characteristics, matrix, full range
    pub cicp: Option<[u8; 4]>,
    pub tags: Vec<String>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn sig(b: &[u8], at: usize) -> String {
    b.get(at..at + 4)
        .map(|s| String::from_utf8_lossy(s).trim_end().to_string())
        .unwrap_or_default()
}

pub fn parse(b: &[u8]) -> Option<Summary> {
    if b.len() < 132 || &b[36..40] != b"acsp" {
        return None;
    }
    let version = format!("{}.{}", b[8], b[9] >> 4);
    let count = be32(b, 128)? as usize;
    let mut description = None;
    let mut cicp = None;
    let mut tags = Vec::new();
    for i in 0..count.min(200) {
        let entry = 132 + i * 12;
        let name = sig(b, entry);
        let offset = be32(b, entry + 4)? as usize;
        let size = be32(b, entry + 8)? as usize;
        let Some(data) = b.get(offset..offset + size) else { continue };
        match name.as_str() {
            "desc" => description = text_tag(data),
            "cicp" if data.len() >= 12 => {
                cicp = Some([data[8], data[9], data[10], data[11]]);
            }
            _ => {}
        }
        tags.push(name);
    }
    Some(Summary {
        version,
        class: sig(b, 12),
        colour_space: sig(b, 16),
        description,
        cicp,
        tags,
    })
}

/// `desc` (ICC v2 textDescriptionType) or `mluc` (v4 multiLocalizedUnicodeType).
fn text_tag(data: &[u8]) -> Option<String> {
    match data.get(0..4)? {
        b"desc" => {
            let len = be32(data, 8)? as usize;
            let s = data.get(12..12 + len)?;
            Some(String::from_utf8_lossy(s).trim_end_matches('\0').to_string())
        }
        b"mluc" => {
            let len = be32(data, 20)? as usize;
            let off = be32(data, 24)? as usize;
            let s = data.get(off..off + len)?;
            let units: Vec<u16> = s.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&units).trim_end_matches('\0').to_string())
        }
        _ => None,
    }
}
