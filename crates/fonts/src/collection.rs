//! Read a selected TTC/OTC face as a standalone sfnt for PDF embedding.
use super::embedding::MAX_DOCUMENT_FONT_BYTES;
use skrifa::{FontRef, raw::CollectionRef};
use std::borrow::Cow;

/// The scan bounds processing of collections with many faces sharing the same tables.
pub const MAX_COLLECTION_FACES: u32 = 32;

pub fn face_count(bytes: &[u8]) -> u32 {
    if bytes.starts_with(b"ttcf") { CollectionRef::new(bytes).map_or(0, |c| c.len().min(MAX_COLLECTION_FACES)) } else { 1 }
}

/// Copy the selected directory and its referenced tables, preserving the complete glyph
/// program. Table offsets in a collection are relative to the whole file.
pub fn standalone(bytes: &[u8], index: u32) -> Result<Cow<'_, [u8]>, String> {
    if bytes.len() > MAX_DOCUMENT_FONT_BYTES {
        return Err("the selected font exceeds 32 MiB".into());
    }
    if !bytes.starts_with(b"ttcf") && index == 0 {
        return Ok(Cow::Borrowed(bytes));
    }
    if index >= face_count(bytes) {
        return Err(format!("font face index {index} is outside the supported range"));
    }
    let font = FontRef::from_index(bytes, index).map_err(|e| e.to_string())?;
    let dir = font.table_directory();
    // A signature on the collection does not authenticate the rebuilt directory.
    let mut records: Vec<_> = dir.table_records().iter().filter(|r| &r.tag().to_be_bytes() != b"DSIG").collect();
    records.sort_by_key(|r| r.tag());
    if records.is_empty() || records.len() > 256 || records.windows(2).any(|r| r[0].tag() == r[1].tag()) {
        return Err("invalid font table directory".into());
    }
    let count = records.len() as u16;
    let selector = count.ilog2() as u16;
    let search = 16u16 << selector;
    let mut out = Vec::new();
    out.extend(dir.sfnt_version().to_be_bytes());
    for value in [count, search, selector, 16 * count - search] {
        out.extend(value.to_be_bytes());
    }
    out.resize(12 + 16 * records.len(), 0);
    let mut adjustment = None;
    for (i, rec) in records.iter().enumerate() {
        let data = font.table_data(rec.tag()).ok_or("invalid font table offset")?;
        let data = data.as_bytes();
        let start = out.len();
        let padded = data.len().next_multiple_of(4);
        if padded > MAX_DOCUMENT_FONT_BYTES - start {
            return Err("the extracted font exceeds 32 MiB".into());
        }
        out.extend_from_slice(data);
        out.resize(start + padded, 0);
        let tag = rec.tag().to_be_bytes();
        if &tag == b"head" {
            if data.len() < 12 {
                return Err("invalid font head table".into());
            }
            out[start + 8..start + 12].fill(0);
            adjustment = Some(start + 8);
        }
        let sum = checksum(&out[start..]);
        let entry = 12 + 16 * i;
        out[entry..entry + 4].copy_from_slice(&tag);
        for (field, value) in out[entry + 4..entry + 16].chunks_exact_mut(4).zip([sum, start as u32, data.len() as u32]) {
            field.copy_from_slice(&value.to_be_bytes());
        }
    }
    let at = adjustment.ok_or("missing font head table")?;
    let sum = 0xb1b0afba_u32.wrapping_sub(checksum(&out));
    out[at..at + 4].copy_from_slice(&sum.to_be_bytes());
    Ok(Cow::Owned(out))
}

fn checksum(padded: &[u8]) -> u32 {
    padded.as_chunks::<4>().0.iter().fold(0_u32, |sum, word| sum.wrapping_add(u32::from_be_bytes(*word)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::names;

    #[test]
    fn selecting_a_collection_face_preserves_its_program_and_identity() {
        let regular = include_bytes!("../../../assets/fonts/Inter-Regular.ttf").as_slice();
        let medium = include_bytes!("../../../assets/fonts/Inter-Medium.ttf").as_slice();
        let mut collection = b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02".to_vec();
        collection.resize(20, 0);
        for (index, source) in [regular, medium].into_iter().enumerate() {
            let offset = collection.len();
            collection[12 + 4 * index..16 + 4 * index].copy_from_slice(&(offset as u32).to_be_bytes());
            collection.extend_from_slice(source);
            let count = u16::from_be_bytes([source[4], source[5]]) as usize;
            for record in collection[offset + 12..offset + 12 + 16 * count].chunks_exact_mut(16) {
                let table = u32::from_be_bytes(record[8..12].try_into().unwrap());
                record[8..12].copy_from_slice(&(table + offset as u32).to_be_bytes());
            }
            collection.resize(collection.len().next_multiple_of(4), 0);
        }
        assert_eq!(face_count(&collection), 2);
        for (index, source) in [regular, medium].into_iter().enumerate() {
            let bytes = standalone(&collection, index as u32).unwrap();
            assert_eq!(names(&bytes).unwrap(), names(source).unwrap());
            let original = FontRef::new(source).unwrap();
            let rebuilt = FontRef::new(&bytes).unwrap();
            for record in original.table_directory().table_records() {
                let tag = record.tag();
                if !matches!(&tag.to_be_bytes(), b"head" | b"DSIG") {
                    assert_eq!(original.table_data(tag).unwrap().as_bytes(), rebuilt.table_data(tag).unwrap().as_bytes());
                }
            }
            assert_eq!(checksum(&bytes), 0xb1b0afba);
        }
        assert!(standalone(&collection, 2).is_err());
        assert!(standalone(&collection[..20], 1).is_err());
    }
}
