//! Icons: gpui-kit's default bundle, plus the few extra Lucide icons Feather
//! uses (embedding the whole Lucide catalog would add ~7 MB to the binary).
//! Lucide is under the ISC license, see assets/icons/LICENSE-LUCIDE.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

const EXTRA: &[(&str, &[u8])] =
    &[("icons/git-branch.svg", include_bytes!("../assets/icons/git-branch.svg"))];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = EXTRA.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(EXTRA.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| (*p).into()));
        Ok(paths)
    }
}
