use super::*;
use pdfcraft_content::{Op, serialize_ops};
use pdfcraft_fonts::pdf::Metrics;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;

/// A resource's existing codes come first, even for Chinese characters in a subset.
pub(super) fn missing_chinese(text: &str, metrics: &Metrics) -> HashSet<char> {
    let mut chars: HashSet<char> = text.chars().filter(|&c| pdfcraft_fonts::chinese_character(c)).collect();
    chars.retain(|c| metrics.encode(c.encode_utf8(&mut [0; 4])).is_none());
    chars
}

pub(super) fn draw_mixed(
    doc: &mut Document,
    t: &AddedText,
    taken: &Dict,
    resource: &str,
    metrics: &Metrics,
    missing: &HashSet<char>,
    mut out: Vec<u8>,
) -> Result<DrawnItem, EditError> {
    let mut clusters = BTreeMap::new();
    for &ch in missing {
        let mut buffer = [0; 4];
        let s = ch.encode_utf8(&mut buffer);
        clusters.insert(ch, pdfcraft_fonts::shape_chinese(s, false).map_err(|e| chinese_error(e, s))?);
    }
    let mut fonts = Dict::new();
    let fallback = DocumentFonts::new(doc, clusters.values().flatten(), shaped_glyph, taken, &mut fonts, "PCArCJK")?;
    let source_codes = |s: &str| {
        metrics.encode(s).ok_or_else(|| {
            let ch = s.chars().find(|c| metrics.encode(c.encode_utf8(&mut [0; 4])).is_none()).unwrap_or('?');
            EditError::Invalid(format!("the selected font /{resource} cannot show U+{:04X}", u32::from(ch)))
        })
    };
    let source_width = |codes: &[u8]| metrics.codes(codes).iter().map(|(c, _)| metrics.width(*c) * t.size).sum::<f64>();
    let measure = |s: &str| {
        let mut width = t.char_spacing * s.chars().count() as f64;
        for (use_fallback, span) in crate::text::source_fallback_runs(s, Some(missing)) {
            width += if use_fallback {
                span.chars().flat_map(|c| &clusters[&c]).map(|c| c.advance * t.size).sum()
            } else {
                source_width(&source_codes(span)?)
            };
        }
        Ok(width)
    };
    let lines = wrap_measured(t, measure)?;
    let mut rect = norm(t.rect);
    rect[1] = rect[3] - lines.len().max(1) as f64 * t.size * 1.2;
    let paragraphs: Vec<_> = lines.iter().map(|(_, p)| *p).collect();
    let select = serialize_ops(&[Op::new("Tf", vec![Object::name(resource), Object::Real(t.size)])]);
    let _ = writeln!(out, "BT {} {} Tc", t.fill_op(), n(t.char_spacing));
    for (i, (line, _)) in lines.iter().enumerate() {
        let (mut pen, tw) = placed(t, rect, &paragraphs, i, measure(line)?, line.matches(' ').count(), false);
        let y = rect[3] - (i as f64 * 1.2 + 0.95) * t.size;
        let logical: String = line.encode_utf16().map(|u| format!("{u:04X}")).collect();
        let _ = writeln!(out, "/Span <</ActualText <FEFF{logical}>>> BDC");
        for (use_fallback, span) in crate::text::source_fallback_runs(line, Some(missing)) {
            if use_fallback {
                let mut current = None;
                for c in span.chars() {
                    pen = fallback.show(&mut out, &clusters[&c], pen, y, t.size, t.char_spacing, tw, &mut current);
                }
            } else {
                let codes = source_codes(span)?;
                out.extend_from_slice(&select);
                let _ = write!(out, "1 0 0 1 {} {} Tm {} Tw ", n(pen), n(y), n(tw));
                out.extend(literal(&codes));
                out.extend_from_slice(b" Tj\n");
                pen += source_width(&codes) + t.char_spacing * span.chars().count() as f64 + tw * span.matches(' ').count() as f64;
            }
        }
        out.extend_from_slice(b"EMC\n");
    }
    out.extend_from_slice(b"ET\nQ\n");
    let mut resources = Dict::new();
    resources.set(b"Font".to_vec(), Object::Dict(fonts));
    Ok(DrawnItem { stream: out, resources, custom_rect: Some(rect) })
}
