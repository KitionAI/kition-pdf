//! Kition PDF patch: the index of glyphs (`loca`) of a TrueType font a program cut to the glyphs it uses,
//! when it is one that readers following the format to the letter find no glyphs by, and others do.

use std::collections::BTreeSet;

/// The font `data` with its glyph index written anew, when
///
/// - its header (`head`) names neither of the two formats of the index: its length tells which it is; or
/// - an entry is less than the one before it, which is where that glyph would end: the glyphs a program
///   left out were given 0, or their data is in another order. Such a glyph ends where the next one of
///   the data begins.
///
/// `None` when neither is so, or the font is not one this can be told of.
pub(crate) fn repaired(data: &[u8]) -> Option<Vec<u8>> {
    if !matches!(data.get(..4)?, [0, 1, 0, 0] | b"true") {
        return None;
    }
    let table = |tag: &[u8; 4]| {
        let records = data.get(12..)?.chunks_exact(16).take(usize::from(u16_at(data, 4)?));
        let at = 12 + 16 * records.into_iter().position(|record| record.starts_with(tag))?;
        let (offset, len) = (u32_at(data, at + 8)? as usize, u32_at(data, at + 12)? as usize);
        Some((at, offset, data.get(offset..offset.checked_add(len)?)?))
    };
    let (_, head, header) = table(b"head")?;
    let (loca_record, _, loca) = table(b"loca")?;
    let (glyf_record, _, glyf) = table(b"glyf")?;
    let entries = usize::from(u16_at(table(b"maxp")?.2, 4)?) + 1;

    let format = u16_at(header, FORMAT)?;
    let long = match format {
        0 => false,
        1 => true,
        _ if loca.len() >= entries * 4 => true,
        _ if loca.len() >= entries * 2 => false,
        _ => return None,
    };
    let offsets: Vec<usize> = if long {
        loca.chunks_exact(4).map(|entry| u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]) as usize).take(entries).collect()
    } else {
        loca.chunks_exact(2).map(|entry| usize::from(u16::from_be_bytes([entry[0], entry[1]])) * 2).take(entries).collect()
    };
    let in_order = offsets.is_sorted();
    if (in_order && format <= 1) || offsets.len() != entries {
        return None;
    }

    let mut out = data.to_vec();
    out.get_mut(head + FORMAT..head + FORMAT + 2)?.copy_from_slice(&1_u16.to_be_bytes());
    let mut glyphs = Vec::new();
    let mut index: Vec<u32> = Vec::with_capacity(entries);
    if in_order {
        index.extend(offsets.iter().map(|offset| *offset as u32));
    } else {
        let begins: BTreeSet<usize> = offsets.iter().copied().collect();
        for entry in offsets.windows(2) {
            index.push(u32::try_from(glyphs.len()).ok()?);
            let (begin, next) = (entry[0], entry[1]);
            if begin == next || begin >= glyf.len() {
                continue;
            }
            let end = begins.range(begin + 1..).next().map_or(glyf.len(), |end| *end).min(glyf.len());
            glyphs.extend_from_slice(&glyf[begin..end]);
            glyphs.resize(glyphs.len().next_multiple_of(4), 0);
            // More than this no font has whose glyphs are each there once.
            if glyphs.len() > glyf.len() * 4 + 4 * entries {
                return None;
            }
        }
        index.push(u32::try_from(glyphs.len()).ok()?);
        append(&mut out, glyf_record, &glyphs)?;
    }
    let index: Vec<u8> = index.iter().flat_map(|offset| offset.to_be_bytes()).collect();
    append(&mut out, loca_record, &index)?;
    Some(out)
}

/// Where `head` says which format the index has: 0 for 16-bit halves of the offsets, 1 for 32-bit ones.
const FORMAT: usize = 50;

/// Puts `table` at the end of `font` and its place into the record at `record`.
fn append(font: &mut Vec<u8>, record: usize, table: &[u8]) -> Option<()> {
    font.resize(font.len().next_multiple_of(4), 0);
    let (offset, len) = (u32::try_from(font.len()).ok()?, u32::try_from(table.len()).ok()?);
    let place = font.get_mut(record + 8..record + 16)?;
    place[..4].copy_from_slice(&offset.to_be_bytes());
    place[4..].copy_from_slice(&len.to_be_bytes());
    font.extend_from_slice(table);
    Some(())
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
