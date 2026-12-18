//! Embedded SVG icons, the layered gittsu brand mark, and the GPUI [`AssetSource`] serving them.
//!
//! Interface icons are single-color SVGs (primarily from [Lucide](https://lucide.dev), ISC
//! license; see `assets/icons/LICENSE-lucide.txt`). GPUI rasterizes an SVG as an alpha
//! mask and tints it with the element's `text_color`, so one file serves every theme.
//! The multi-color mascot is drawn the same way, as stacked single-color layers, so no
//! raster image is ever decoded at runtime.

use std::borrow::Cow;

use gpui::{
    App, AssetSource, Hsla, IntoElement, RenderOnce, SharedString, Svg, Window, div, prelude::*,
    px, rgb, svg,
};

macro_rules! icon_set {
    ($($(#[$doc:meta])* $variant:ident => $file:literal),* $(,)?) => {
        /// Interface icon, one per SVG file in `assets/icons`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $variant),*
        }

        impl Icon {
            /// Every icon, for asset listing and tests.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// Asset path passed to GPUI's `svg().path(...)`.
            #[must_use]
            pub const fn path(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("icons/", $file, ".svg")),*
                }
            }

            const fn bytes(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../assets/icons/", $file, ".svg"))),*
                }
            }
        }
    };
}

icon_set![
    /// Hamburger button that opens the application menu.
    Menu => "menu",
    /// Current repository section of the header.
    Monitor => "monitor",
    /// Current branch section of the header.
    GitBranch => "git-branch",
    /// Dropdown caret.
    ChevronDown => "chevron-down",
    /// In-flight work only. GPUI freezes the ring under reduced motion.
    LoaderCircle => "loader-circle",
    /// Idle refresh and fetch actions.
    RefreshCw => "refresh-cw",
    /// Publish a repository or branch.
    Upload => "upload",
    /// Modified file.
    Dot => "dot",
    /// Renamed file.
    ArrowRight => "arrow-right",
    /// Pull from the upstream.
    ArrowDown => "arrow-down",
    /// Push to the upstream.
    ArrowUp => "arrow-up",
    /// Generic sync placeholder when no repository is open.
    ArrowDownUp => "arrow-down-up",
    /// Light appearance.
    Sun => "sun",
    /// Dark appearance.
    Moon => "moon",
    /// Selected menu item / clean state.
    Check => "check",
    /// Errors and warnings.
    CircleAlert => "circle-alert",
    /// Commit identifiers.
    GitCommit => "git-commit",
    /// Open a repository folder.
    FolderOpen => "folder-open",
    /// Application settings.
    Settings => "settings",
    /// Read-only marker.
    Lock => "lock",
    /// Discard changes.
    Trash2 => "trash-2",
    /// Create (new branch) / stage.
    Plus => "plus",
    /// Unstage / indeterminate checkbox.
    Minus => "minus",
    /// Close a dialog or notice; cancel an operation.
    X => "x",
    /// Clone a repository.
    Download => "download",
    /// Success notices.
    CircleCheck => "circle-check",
    /// Undo-style discard of a single change.
    Undo2 => "undo-2",
    /// Informational notices.
    Info => "info",
    /// Filter and find fields.
    Search => "search",
    /// Pull request badge and Create Pull Request.
    GitPullRequest => "git-pull-request",
    /// Opens a page in the browser.
    ExternalLink => "external-link",
    /// Copies text to the clipboard.
    Copy => "copy",
    /// Sign in to an account.
    LogIn => "log-in",
    /// Sign out of an account.
    LogOut => "log-out",
    /// Checks still running on GitHub. Static, unlike the loader.
    CircleDashed => "circle-dashed",
];

impl Icon {
    /// Returns a GPUI SVG element for this icon at `size` logical pixels tinted `color`.
    #[must_use]
    pub fn element(self, size: f32, color: Hsla) -> Svg {
        svg()
            .path(self.path())
            .flex_shrink_0()
            .size(px(size))
            .text_color(color)
            .when(self == Self::LoaderCircle, |icon| {
                icon.with_timed_transformation(
                    gpui::TimedTransformation::rotation(
                        std::time::Duration::from_millis(960),
                        gpui::Transformation::default(),
                    )
                    .with_max_fps(30.0),
                )
            })
    }
}

/// One single-color layer of the gittsu shuriken brand mark, bottom to top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkLayer {
    /// Sky-blue outer blade bevels.
    Bevel,
    /// Charcoal shuriken body with center cutout.
    Blade,
}

impl MarkLayer {
    /// Every layer in paint order (bottom first).
    pub const ALL: [Self; 2] = [Self::Bevel, Self::Blade];

    /// Asset path passed to GPUI's `svg().path(...)`.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Bevel => "brand/mark-bevel.svg",
            Self::Blade => "brand/mark-blade.svg",
        }
    }

    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Bevel => include_bytes!("../assets/brand/mark-bevel.svg"),
            Self::Blade => include_bytes!("../assets/brand/mark-blade.svg"),
        }
    }

    /// Fixed brand color of this layer (`0xRRGGBB`). The mark keeps its own colors in
    /// every theme, as an app icon does.
    #[must_use]
    pub const fn rgb(self) -> u32 {
        match self {
            Self::Bevel => 0x003B_B4DB,
            Self::Blade => 0x0015_1514,
        }
    }
}

/// GPUI asset source serving the embedded icons (`icons/*.svg`) and mark layers (`brand/*.svg`).
///
/// Register it once with `Application::with_assets(Assets)`; everything is compiled into
/// the executable, so loading never touches the filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct Assets;

impl Assets {
    fn find(path: &str) -> Option<&'static [u8]> {
        Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| icon.bytes())
            .or_else(|| {
                MarkLayer::ALL
                    .iter()
                    .find(|layer| layer.path() == path)
                    .map(|layer| layer.bytes())
            })
    }
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::find(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .chain(MarkLayer::ALL.iter().map(|layer| layer.path()))
            .filter(|asset| asset.starts_with(path))
            .map(SharedString::new_static)
            .collect())
    }
}

/// gittsu shuriken brand mark, drawn from stacked vector layers.
#[derive(IntoElement)]
pub struct GittsuMark {
    size: f32,
}

impl GittsuMark {
    /// Default rendered size in logical pixels.
    pub const DEFAULT_SIZE: f32 = 24.0;

    /// Creates a brand mark at [`Self::DEFAULT_SIZE`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            size: Self::DEFAULT_SIZE,
        }
    }

    /// Sets the rendered square size in logical pixels.
    #[must_use]
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl Default for GittsuMark {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for GittsuMark {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let size = px(self.size);
        div()
            .relative()
            .flex_shrink_0()
            .size(size)
            .children(MarkLayer::ALL.iter().map(move |layer| {
                svg()
                    .path(layer.path())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(size)
                    .text_color(rgb(layer.rgb()))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_single_color_mask_svg(bytes: &[u8]) -> bool {
        let text = String::from_utf8_lossy(bytes);
        text.starts_with("<svg") && text.contains("viewBox") && !text.contains("currentColor")
    }

    #[test]
    fn every_icon_and_mark_layer_is_embedded_and_served() {
        for icon in Icon::ALL {
            let loaded = Assets.load(icon.path()).ok().flatten();
            assert!(loaded.is_some(), "{} must be served", icon.path());
            assert!(loaded.is_some_and(|b| is_single_color_mask_svg(&b)));
        }
        for layer in MarkLayer::ALL {
            let loaded = Assets.load(layer.path()).ok().flatten();
            assert!(loaded.is_some_and(|b| is_single_color_mask_svg(&b)));
        }
        assert!(Assets.load("icons/missing.svg").ok().flatten().is_none());
    }

    #[test]
    fn listing_filters_by_prefix() {
        let icons = Assets.list("icons/").unwrap_or_default();
        let brand = Assets.list("brand/").unwrap_or_default();
        assert_eq!(icons.len(), Icon::ALL.len());
        assert_eq!(brand.len(), MarkLayer::ALL.len());
    }
}
