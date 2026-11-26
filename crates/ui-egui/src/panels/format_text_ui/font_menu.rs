//! Search, pinned families and recent choices shared by both document font menus.
use super::*;
use craft::font_catalog::FaceInfo;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub(crate) struct SearchIndex(BTreeMap<String, SearchFamily>);

#[derive(Default)]
struct SearchFamily {
    names: Vec<(String, String)>,
    aliases: Vec<String>,
}

impl SearchFamily {
    fn add(&mut self, face: &FaceInfo) {
        for n in &face.localized_families {
            if let Some(lang) = &n.language {
                let name = (lang.to_ascii_lowercase(), n.name.clone());
                if !self.names.contains(&name) {
                    self.names.push(name);
                }
            }
        }
        for alias in std::iter::once(&face.family)
            .chain(face.localized_families.iter().map(|n| &n.name))
            .chain(&face.legacy_family)
            .chain(&face.full_name)
            .chain(&face.postscript_name)
        {
            let alias = alias.to_lowercase();
            if !self.aliases.contains(&alias) {
                self.aliases.push(alias);
            }
        }
    }

    fn label<'a>(&'a self, family: &'a str, language: &str) -> &'a str {
        let base = language.split('-').next().unwrap_or(language);
        let region: &[&str] = match language {
            "zh-hans" => &["zh-cn", "zh-sg"],
            "zh-hant" => &["zh-tw", "zh-hk", "zh-mo"],
            _ => &[],
        };
        self.names
            .iter()
            .find(|(tag, _)| tag == language)
            .or_else(|| self.names.iter().find(|(tag, _)| region.contains(&tag.as_str())))
            .or_else(|| self.names.iter().find(|(tag, _)| tag.split('-').next() == Some(base)))
            .map_or(family, |(_, name)| name.as_str())
    }
}

impl SearchIndex {
    pub(super) fn from_installed(installed: &crate::files::InstalledFonts) -> Self {
        let eligible: HashSet<_> = installed.files.iter().map(|f| (f.path.as_path(), f.index)).collect();
        let mut families = BTreeMap::<String, SearchFamily>::new();
        for face in installed.catalog.faces().iter() {
            if face.path.as_deref().is_some_and(|p| eligible.contains(&(p, face.index))) {
                families.entry(face.family.clone()).or_default().add(face);
            }
        }
        Self(families)
    }

    fn row(&self, name: &str, lang: &str) -> Option<HostFontRow> {
        let (family, entry) = self.0.get_key_value(name)?;
        Some(HostFontRow::face(format!("installed:{family}"), entry.label(family, lang).to_owned(), None))
    }
}

type Shortcuts = Vec<(Option<Label>, Vec<HostFontRow>)>;

pub(super) fn shortcuts(index: &SearchIndex, recent: &[String], rows: &[Vec<HostFontRow>]) -> Shortcuts {
    let lang = crate::i18n::current().code();
    let chinese = ["Microsoft YaHei", "SimSun", "SimHei", "KaiTi", "FangSong"];
    let latin = ["Aptos", "Calibri", "Arial", "Times New Roman", "Courier New"];
    let names = if lang.starts_with("zh") { [&chinese, &latin] } else { [&latin, &chinese] };
    let pin = names.into_iter().flatten().filter_map(|f| index.row(f, lang)).collect();
    let history = recent
        .iter()
        .filter_map(|family| {
            rows.iter().flatten().find(|r| r.key.starts_with("std:") && r.name.as_str() == family).cloned().or_else(|| index.row(family, lang))
        })
        .map(|mut row| {
            row.key = format!("recent:{}", row.key);
            row
        })
        .collect();
    vec![
        (None, vec![HostFontRow::action("search", tl!("Search").to_owned())]),
        (Some(tl!("Pinned").to_owned().into()), pin),
        (Some(tl!("Recent").to_owned().into()), history),
    ]
}

pub(super) fn choice(change: FormatTextChange) -> FormatTextChange {
    let FormatTextChange::HostFont(key) = change else { return change };
    let key = key.strip_prefix("recent:").unwrap_or(&key);
    match key.strip_prefix("installed:") {
        Some(family) => FormatTextChange::Character(CharacterChange::Family(family.to_owned())),
        None => FormatTextChange::HostFont(key.to_owned()),
    }
}

/// Keep the optional search box scoped to the document and the text being formatted.
/// Clicking a result sends exactly the event the main list would have sent.
pub(super) fn apply_search(
    ui: &mut egui::Ui,
    scope: egui::Id,
    index: &SearchIndex,
    rows: &[Vec<HostFontRow>],
    favorites: &mut Vec<String>,
    edits: &mut Vec<EditEvent<FormatTextChange>>,
) {
    let opened = committed(edits).iter().any(|change| matches!(change,FormatTextChange::HostFont(k) if k=="search"));
    let id = scope.with("font-search");
    let mut query = if opened {
        String::new()
    } else if let Some(q) = ui.data_mut(|d| d.get_temp::<String>(id)) {
        q
    } else {
        return;
    };
    let mut open = true;
    let mut pick = None;
    egui::Window::new(format!("{} · {}", tl!("Search"), tl!("Fonts"))).id(id.with("window")).open(&mut open).collapsible(false).show(
        ui.ctx(),
        |ui| {
            let input = ui.add(egui::TextEdit::singleline(&mut query).hint_text(tl!("Search")).desired_width(f32::INFINITY));
            if opened {
                input.request_focus();
            }
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let needle = query.trim().to_lowercase();
            let lang = crate::i18n::current().code();
            let local = rows
                .iter()
                .flatten()
                .filter(|r| (r.key.starts_with("res:") || r.key.starts_with("std:")) && r.name.as_str().to_lowercase().contains(&needle))
                .map(|r| (r.key.clone(), r.name.as_str()));
            let installed = index
                .0
                .iter()
                .filter(|(_, entry)| entry.aliases.iter().any(|s| s.contains(&needle)))
                .map(|(f, entry)| (format!("installed:{f}"), entry.label(f, lang)));
            let mut results: Vec<_> = local.chain(installed).collect();
            results.sort_by_key(|(key, _)| match key.strip_prefix("installed:") {
                None => 0,
                Some(family) if favorites.iter().any(|f| f == family) => 1,
                Some(_) => 2,
            });
            if results.is_empty() {
                ui.label(tl!("No results"));
            }
            egui::ScrollArea::vertical().max_height(280.0).show_rows(
                ui,
                ui.text_style_height(&egui::TextStyle::Button),
                results.len(),
                |ui, range| {
                    for i in range {
                        let (key, name) = &results[i];
                        ui.push_id(key, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(family) = key.strip_prefix("installed:") {
                                    let starred = favorites.iter().any(|f| f == family);
                                    let label = format!("{} {name}", tl!("Favorite"));
                                    let star = ui.small_button(if starred { "★" } else { "☆" }).on_hover_text(&label);
                                    star.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), starred, &label));
                                    if star.clicked() {
                                        if starred {
                                            favorites.retain(|f| f != family);
                                        } else {
                                            favorites.push(family.to_owned());
                                        }
                                    }
                                }
                                if ui.selectable_label(false, *name).clicked() {
                                    pick = Some(key.clone());
                                }
                            })
                        });
                    }
                },
            );
            if enter && pick.is_none() {
                pick = results.first().map(|(key, _)| key.clone());
            }
        },
    );
    if let Some(key) = pick {
        edits.push(EditEvent::set(craft::behavior::Mixed::Mixed, FormatTextChange::HostFont(key), tl!("Fonts").into(), None));
        open = false;
    }
    if open && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.insert_temp(id, query));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_commits_the_canonical_family_for_a_chinese_query() {
        let entry = SearchFamily {
            names: vec![("en".into(), "Example Sans".into()), ("zh-tw".into(), "測試字體".into()), ("zh-cn".into(), "测试字体".into())],
            aliases: vec!["example sans".into(), "测试字体".into()],
        };
        assert_eq!(entry.label("Example Sans", "zh-hans"), "测试字体");
        assert_eq!(entry.label("Example Sans", "zh-hant"), "測試字體");
        let index = SearchIndex(BTreeMap::from([("Example Sans".into(), entry)]));
        let mut edits = vec![EditEvent::set(craft::behavior::Mixed::Mixed, FormatTextChange::HostFont("search".into()), "Search".into(), None)];
        let ctx = egui::Context::default();
        let scope = egui::Id::unique("test-fonts");
        let pass = |events, edits: &mut Vec<_>| {
            let _ = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| apply_search(ui, scope, &index, &[], &mut Vec::new(), edits));
        };
        pass(vec![], &mut edits);
        edits.clear();
        pass(vec![egui::Event::Text("测试".into())], &mut edits);
        pass(
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }],
            &mut edits,
        );
        assert!(committed(&edits).iter().any(|e| matches!(e,FormatTextChange::HostFont(s) if s=="installed:Example Sans")));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn system_collection_supplies_its_own_chinese_family_names() {
        let Some(win) = std::env::var_os("WINDIR") else { return };
        let path = std::path::PathBuf::from(win).join("Fonts/simsun.ttc");
        if !path.is_file() {
            return;
        }
        let installed = crate::files::InstalledFonts::new(pdfcraft_engine::text_fonts::discover(&[path]));
        let index = SearchIndex::from_installed(&installed);
        assert_eq!(index.row("SimSun", "zh-hans").unwrap().name.as_str(), "宋体");
        assert_eq!(index.row("SimSun", "en").unwrap().name.as_str(), "SimSun");
    }
}
