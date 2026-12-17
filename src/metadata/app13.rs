//! The Photoshop APP13 block of a JPEG: cut down to its IPTC-NAA resource,
//! so that a stale resolution or a Photoshop thumbnail doesn't survive
//! (REQ-META-002, REQ-META-007, D-3.2, LV-22).

const SIGNATURE: &[u8] = b"Photoshop 3.0\0";
/// The image resource id of the IPTC-NAA record (D-3.2).
const IPTC_NAA: u16 = 0x0404;

/// The Photoshop APP13 block cut down to its IPTC-NAA resource; `None`
/// when it has none. The result has the same form as `block` (with the
/// `Photoshop 3.0\0` signature if `block` has it).
pub fn iptc_only(block: &[u8]) -> Option<Vec<u8>> {
    let iptc = iptc_data(block);
    if iptc.is_empty() {
        return None;
    }
    let mut out = if block.starts_with(SIGNATURE) {
        SIGNATURE.to_vec()
    } else {
        Vec::new()
    };
    out.extend(b"8BIM");
    out.extend(IPTC_NAA.to_be_bytes());
    out.extend([0, 0]); // empty name, padded to even length
    out.extend((iptc.len() as u32).to_be_bytes());
    out.extend(&iptc);
    if iptc.len() % 2 == 1 {
        out.push(0);
    }
    Some(out)
}

/// The IPTC records of a block, as (record, dataset, value), for the tests.
pub fn iptc_records(block: &[u8]) -> Vec<(u8, u8, Vec<u8>)> {
    let iim = iptc_data(block);
    let mut records = Vec::new();
    let mut at = 0;
    while let Some(head) = iim.get(at..at + 5) {
        if head[0] != 0x1C {
            break;
        }
        let len = u16::from_be_bytes([head[3], head[4]]);
        let (start, len) = if len & 0x8000 != 0 {
            // Extended length: the low bits say how many length bytes follow.
            let n = usize::from(len & 0x7FFF);
            match iim.get(at + 5..at + 5 + n) {
                Some(b) if n <= 8 => (
                    at + 5 + n,
                    b.iter().fold(0usize, |acc, &x| (acc << 8) | usize::from(x)),
                ),
                _ => break,
            }
        } else {
            (at + 5, usize::from(len))
        };
        let Some(value) = start.checked_add(len).and_then(|end| iim.get(start..end)) else {
            break;
        };
        records.push((head[1], head[2], value.to_vec()));
        at = start + len;
    }
    records
}

/// The data of the block's IPTC-NAA resources, joined.
fn iptc_data(block: &[u8]) -> Vec<u8> {
    resources(block)
        .into_iter()
        .filter(|(id, _)| *id == IPTC_NAA)
        .flat_map(|(_, data)| data)
        .collect()
}

/// The image resource blocks of a block, as (id, data). A damaged block
/// gives the resources before the damage.
fn resources(block: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut at = if block.starts_with(SIGNATURE) {
        SIGNATURE.len()
    } else {
        0
    };
    let mut found = Vec::new();
    while let Some(head) = block.get(at..at + 7) {
        if &head[..4] != b"8BIM" {
            break;
        }
        let id = u16::from_be_bytes([head[4], head[5]]);
        // A Pascal string, padded so that its length byte and text are even.
        let name = (1 + usize::from(head[6])).next_multiple_of(2);
        let size_at = at + 6 + name;
        let Some(size) = block.get(size_at..size_at + 4) else {
            break;
        };
        let size = u32::from_be_bytes([size[0], size[1], size[2], size[3]]) as usize;
        let data_at = size_at + 4;
        let Some(data) = data_at
            .checked_add(size)
            .and_then(|end| block.get(data_at..end))
        else {
            break;
        };
        found.push((id, data.to_vec()));
        at = data_at + size.next_multiple_of(2);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNATURE: &[u8] = b"Photoshop 3.0\0";

    /// S6's APP13 payload as libvips has it in `iptc-data`.
    fn s6_block() -> Vec<u8> {
        crate::init().expect("libvips starts");
        let file = crate::check::samples_dir().join("lr/sample-sdr.jpg");
        let image =
            rs_vips::VipsImage::new_from_file(file.to_str().expect("utf-8 path")).expect("opens");
        crate::vips::blob(&image, "iptc-data").expect("S6 has an APP13 block")
    }

    fn resource(id: u16, data: &[u8]) -> Vec<u8> {
        let mut out = b"8BIM".to_vec();
        out.extend(id.to_be_bytes());
        out.extend([0, 0]); // empty Pascal name, padded to even length
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn dataset(record: u8, number: u8, value: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1C, record, number];
        out.extend((value.len() as u16).to_be_bytes());
        out.extend(value);
        out
    }

    /// An IPTC-NAA resource with keywords (2:25) and a by-line (2:80).
    fn iptc_resource() -> Vec<u8> {
        let mut iim = dataset(2, 25, b"sunset");
        iim.extend(dataset(2, 25, b"sea"));
        iim.extend(dataset(2, 80, b"A. Photographer"));
        resource(0x0404, &iim)
    }

    fn ids(block: &[u8]) -> Vec<u16> {
        resources(block).into_iter().map(|(id, _)| id).collect()
    }

    fn expected_records() -> Vec<(u8, u8, Vec<u8>)> {
        vec![
            (2, 25, b"sunset".to_vec()),
            (2, 25, b"sea".to_vec()),
            (2, 80, b"A. Photographer".to_vec()),
        ]
    }

    #[test]
    fn ac_meta_002_s6_block_has_resolution_and_thumbnail_but_no_iptc() {
        let block = s6_block();
        assert!(block.starts_with(SIGNATURE), "libvips keeps the signature");
        let found = ids(&block);
        assert!(found.contains(&1005), "{found:?}");
        assert!(found.contains(&1036), "{found:?}");
        assert!(!found.contains(&0x0404), "{found:?}");
        assert_eq!(iptc_only(&block), None);
    }

    #[test]
    fn ac_meta_002_2_filter_drops_resolution_and_thumbnail_keeps_iptc() {
        let mut block = s6_block();
        block.extend(iptc_resource());
        let filtered = iptc_only(&block).expect("has IPTC");
        let found = ids(&filtered);
        for dropped in [1005, 1033, 1036] {
            assert!(!found.contains(&dropped), "{dropped} in {found:?}");
        }
        assert_eq!(found, vec![0x0404]);
        assert_eq!(iptc_records(&filtered), expected_records());
        // The same form as libvips' field, so it can be set back on it.
        assert_eq!(
            filtered.starts_with(SIGNATURE),
            block.starts_with(SIGNATURE)
        );
    }

    #[test]
    fn app13_filter_with_and_without_signature() {
        let mut body = resource(1005, &[0; 16]);
        body.extend(resource(1033, &[1, 2, 3]));
        body.extend(iptc_resource());
        body.extend(resource(1036, &[9; 5]));

        let bare = iptc_only(&body).expect("has IPTC");
        assert!(!bare.starts_with(SIGNATURE));
        assert_eq!(ids(&bare), vec![0x0404]);
        assert_eq!(iptc_records(&bare), expected_records());

        let mut signed = SIGNATURE.to_vec();
        signed.extend(&body);
        let kept = iptc_only(&signed).expect("has IPTC");
        assert!(kept.starts_with(SIGNATURE));
        assert_eq!(ids(&kept), vec![0x0404]);
        assert_eq!(iptc_records(&kept), expected_records());
    }

    #[test]
    fn app13_resource_names_and_odd_sizes_are_skipped_correctly() {
        // A named resource with odd data size before the IPTC resource.
        let mut named = b"8BIM".to_vec();
        named.extend(1005u16.to_be_bytes());
        named.extend([3, b'a', b'b', b'c']); // Pascal name, 1 + 3 = even
        named.extend(3u32.to_be_bytes());
        named.extend([1, 2, 3, 0]);
        named.extend(iptc_resource());
        assert_eq!(ids(&named), vec![1005, 0x0404]);
        assert_eq!(
            iptc_records(&iptc_only(&named).expect("has IPTC")),
            expected_records()
        );
    }

    #[test]
    fn app13_extended_length_dataset() {
        let long = vec![b'x'; 40_000];
        let mut iim = vec![0x1C, 2, 120];
        iim.extend(0x8004u16.to_be_bytes()); // high bit: 4 length bytes follow
        iim.extend((long.len() as u32).to_be_bytes());
        iim.extend(&long);
        let block = resource(0x0404, &iim);
        assert_eq!(iptc_records(&block), vec![(2, 120, long)]);
    }

    #[test]
    fn app13_damaged_block_does_not_panic() {
        let block = iptc_resource();
        for len in 0..block.len() {
            let _ = iptc_only(&block[..len]);
            let _ = iptc_records(&block[..len]);
        }
        assert_eq!(iptc_only(&block[..10]), None);
        assert_eq!(iptc_only(&[]), None);
    }
}
