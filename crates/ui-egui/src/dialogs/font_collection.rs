//! Choose an editable face when Load font opens a TrueType or OpenType collection.
use super::PdfCraftApp;
use crate::files::{FilePurpose, PickTarget};
use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogId, DialogResult};
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind};
use craft::ui::runtime::env::Label;
use skrifa::{FontRef, MetadataProvider, string::StringId};

pub(crate) struct PendingFont {
    dialog: DialogId,
    target: Option<PickTarget>,
    purpose: FilePurpose,
    file: (String, Vec<u8>),
}

impl PdfCraftApp {
    pub(crate) fn choose_collection_face(&mut self, ctx: &egui::Context, purpose: FilePurpose, name: String, bytes: Vec<u8>) {
        let mut options = Vec::new();
        let lang = crate::i18n::current().code().split('-').next().unwrap_or("en");
        for index in 0..pdfcraft_fonts::collection::face_count(&bytes) {
            if let Ok((_, fallback)) = pdfcraft_fonts::embedding::document_face_names(&bytes, index) {
                let label = FontRef::from_index(&bytes, index)
                    .ok()
                    .and_then(|font| {
                        font.localized_strings(StringId::FULL_NAME)
                            .find(|s| s.language().and_then(|l| l.split('-').next()) == Some(lang))
                            .map(|s| s.to_string())
                    })
                    .unwrap_or(fallback);
                options.push((index.to_string(), Label::from(label)));
            }
        }
        let Some((first, _)) = options.first() else {
            self.notify_tr("This collection contains no font face available for editable embedding.");
            return;
        };
        let first = first.clone();
        let mut fields = DialogFields::new();
        fields.set("face", first.clone());
        let param = Param::new("face", tl!("Font style"), ParamKind::choice(options, Some(first)));
        let dialog = HostedParamDialog::new(ctx, "document-font-collection", fields, move |fields| {
            ParamDialog::new("document-font-collection", tl!("Choose a font face"), vec![param.clone()]).values(Bind::bound(fields))
        });
        let target = self.pick_target(self.active_ids().map(|(_, id)| id));
        self.font_collection = Some(PendingFont { dialog: self.dialogs.open(dialog), target, purpose, file: (name, bytes) });
    }

    pub(crate) fn font_collection_pass(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.font_collection else { return };
        let Some(result) = self.dialogs.take_by_id::<HostedParamDialog>(pending.dialog) else { return };
        let Some(open) = self.font_collection.take() else { return };
        let DialogResult::Ok(result) = result else { return };
        let Some(index) = result.fields.text("face").and_then(|s| s.parse::<u32>().ok()) else { return };
        if !self.still_pick_target(open.target) {
            return;
        }
        let purpose = match open.purpose {
            FilePurpose::TextFont { page, .. } => FilePurpose::TextFont { page, index: Some(index) },
            FilePurpose::AddedTextFont { target, .. } => FilePurpose::AddedTextFont { target, index: Some(index) },
            _ => return,
        };
        self.use_files(ctx, purpose, vec![open.file]);
    }
}
