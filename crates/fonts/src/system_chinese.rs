//! A Windows document uses the installed Microsoft YaHei Regular face when its
//! embedding flags permit editing. The application never ships this program.
use std::sync::Arc;

pub struct SystemChinese {
    pub bytes: Arc<[u8]>,
    pub name: String,
}

#[cfg(target_os = "windows")]
pub fn system_chinese() -> Option<&'static SystemChinese> {
    use std::{io::Read, path::PathBuf, sync::OnceLock};
    static FONT: OnceLock<Option<SystemChinese>> = OnceLock::new();
    FONT.get_or_init(|| {
        // The packaged face already supplies the same shaping and outline path used on
        // other native platforms. Consult the licensed system program only without it.
        if crate::ShapedScript::Chinese.font().is_some() {
            return None;
        }
        let path = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts/msyh.ttc");
        let file = std::fs::File::open(path).ok()?;
        let max = crate::embedding::MAX_DOCUMENT_FONT_BYTES as u64;
        if file.metadata().ok()?.len() > max {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(max + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > max {
            return None;
        }
        let (family, name) = crate::embedding::document_face_names(&bytes, 0).ok()?;
        if family != "Microsoft YaHei" {
            return None;
        }
        let font = skrifa::FontRef::from_index(&bytes, 0).ok()?;
        use skrifa::raw::TableProvider;
        if !matches!(font.os2().ok()?.fs_type() & !0x0100, 0 | 8) {
            return None;
        }
        let program = crate::collection::standalone(&bytes, 0).ok()?;
        Some(SystemChinese { bytes: Arc::from(program.as_ref()), name })
    })
    .as_ref()
}

#[cfg(not(target_os = "windows"))]
pub fn system_chinese() -> Option<&'static SystemChinese> {
    None
}
