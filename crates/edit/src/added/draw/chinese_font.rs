//! System character outlines stay inside their original TrueType program. Other
//! shaped scripts keep using the existing outline font writer.
use super::*;
use pdfcraft_fonts::ShapedCluster;
use std::collections::HashMap;
use std::io::Write;

pub(super) struct DocumentFonts {
    outlines: ShapedFonts,
    system: Option<(String, HashMap<(u32, String), usize>)>,
}

impl DocumentFonts {
    pub(super) fn new<'a>(
        doc: &mut Document,
        clusters: impl Iterator<Item = &'a ShapedCluster>,
        outline: impl Fn(ShapedScript, u32) -> Result<GlyphOutline, GlyphError>,
        taken: &Dict,
        fonts: &mut Dict,
        prefix: &str,
    ) -> Result<Self, EditError> {
        let system_face = pdfcraft_fonts::system_chinese;
        let (system, other): (Vec<_>, Vec<_>) = clusters.partition(|c| c.script == ShapedScript::Chinese && system_face().is_some());
        let outlines = ShapedFonts::new(other, outline, taken, fonts, prefix, &mut |o| Object::Ref(doc.add(o))).map_err(|(e, c)| match c.script {
            ShapedScript::Arabic => arabic_error(e, &c.text),
            ShapedScript::Hebrew => hebrew_error(e, &c.text),
            ShapedScript::Chinese => chinese_error(e, &c.text),
            ShapedScript::Thai => thai_error(e, &c.text),
            ShapedScript::Latin => EditError::Invalid(pdfcraft_fonts::shaped_text::latin_message(e, &c.text)),
        })?;
        let system = if let Some(face) = system.first().and_then(|_| system_face()) {
            let mut codes = HashMap::new();
            let mut mapping = Vec::new();
            for cluster in system {
                for (i, (gid, _)) in cluster.glyphs.iter().enumerate() {
                    let text = if i == 0 { cluster.text.clone() } else { String::new() };
                    codes.entry((*gid, text.clone())).or_insert_with(|| {
                        mapping.push((text, (*gid).into()));
                        mapping.len()
                    });
                }
            }
            let mut available = taken.clone();
            let resource =
                pdfcraft_fonts::embedding::embed_mapping(doc, &mut available, &face.bytes, &face.name, &mapping).map_err(EditError::Invalid)?;
            let font = available.get(resource.as_bytes()).cloned().ok_or_else(|| EditError::Invalid("missing embedded Chinese font".into()))?;
            let name = (0usize..)
                .map(|i| format!("PCArSystem{i}"))
                .find(|s| !taken.contains(s.as_bytes()) && !fonts.contains(s.as_bytes()))
                .unwrap_or_default();
            fonts.set(name.as_bytes().to_vec(), font);
            Some((name, codes))
        } else {
            None
        };
        Ok(Self { outlines, system })
    }

    pub(super) fn show(
        &self,
        out: &mut Vec<u8>,
        clusters: &[ShapedCluster],
        mut pen: f64,
        y: f64,
        size: f64,
        spacing: f64,
        word_spacing: f64,
        current: &mut Option<usize>,
    ) -> f64 {
        for c in clusters {
            if let Some((name, codes)) = self.system.as_ref().filter(|_| c.script == ShapedScript::Chinese) {
                let _ = writeln!(out, "/{name} {} Tf", n(size));
                for (i, (gid, offset)) in c.glyphs.iter().enumerate() {
                    let key = (*gid, if i == 0 { c.text.clone() } else { String::new() });
                    let cid = codes[&key];
                    let _ = writeln!(out, "1 0 0 1 {} {} Tm <{cid:04X}> Tj", n(pen + offset[0] * size), n(y + offset[1] * size));
                }
                *current = None;
                pen += c.advance * size + spacing + if c.text == " " { word_spacing } else { 0.0 };
            } else {
                pen = self.outlines.show(out, std::slice::from_ref(c), pen, y, size, spacing, word_spacing, current);
            }
        }
        pen
    }
}
