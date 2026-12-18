//! Semantic design tokens for colors, spacing, typography, and control geometry.
//!
//! Implements gittsu's calm visual system: warm charcoal surfaces in dark mode, warm
//! parchment surfaces in light mode (never pure `#FFFFFF`), low-contrast warm hairlines,
//! a single restrained gittsu sky-blue accent (`#3BB4DB`), and exactly one monospaced
//! font family shared by every component and the diff viewer.

use gpui::{Hsla, Pixels, px, rgb, rgba};

/// Supported theme appearances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    /// Warm charcoal dark appearance (default).
    #[default]
    Dark,
    /// Warm parchment light appearance (never pure `#FFFFFF`).
    Light,
}

impl ThemeMode {
    /// Returns the opposite theme mode for interactive theme switching.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Returns a concise human-readable label for the theme mode.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// The user's appearance choice: follow the operating system or force a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemePreference {
    /// Follow the operating system's light/dark appearance (default).
    #[default]
    System,
    /// Always use the light appearance.
    Light,
    /// Always use the dark appearance.
    Dark,
}

impl ThemePreference {
    /// All preferences in menu order.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Resolves the preference to a concrete mode given the system appearance.
    #[must_use]
    pub const fn resolve(self, system_is_dark: bool) -> ThemeMode {
        match self {
            Self::System => {
                if system_is_dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                }
            }
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
        }
    }

    /// Menu label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// Stable identifier for persistence and element ids.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Parses [`Self::key`].
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preference| preference.key() == key)
    }
}

/// Centralized semantic color tokens for gittsu surfaces, text, controls, and diffs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeColors {
    /// Base application canvas behind panes.
    pub background: Hsla,
    /// Primary surface for sidebars and main content panels.
    pub surface: Hsla,
    /// Elevated surface for toolbars, headers, popovers, and input frames.
    pub surface_elevated: Hsla,
    /// Subtle hover background for interactive rows and controls.
    pub surface_hover: Hsla,
    /// Accent-tinted active selection background for list rows and tabs.
    pub surface_selected: Hsla,
    /// Primary structural `1px` border dividing panes and outlining controls.
    pub border: Hsla,
    /// Low-contrast hairline border separating list rows and headers.
    pub border_subtle: Hsla,
    /// High-contrast primary foreground text.
    pub text_primary: Hsla,
    /// Secondary warm stone foreground text for parent paths and metadata.
    pub text_secondary: Hsla,
    /// Muted foreground text for placeholders, line numbers, and disabled states.
    pub text_muted: Hsla,
    /// Primary gittsu sky-blue (`#3BB4DB`) accent fill for key actions and active indicators.
    pub accent: Hsla,
    /// Hover state of [`Self::accent`].
    pub accent_hover: Hsla,
    /// Pressed state of [`Self::accent`].
    pub accent_pressed: Hsla,
    /// Contrast-safe text/icon color rendered on top of [`Self::accent`] fills.
    pub accent_foreground: Hsla,
    /// Accent-colored text on regular surfaces (links, hashes, progress labels).
    ///
    /// Separate from [`Self::accent`] because the bright fill color is too light to meet
    /// text contrast on the light parchment surfaces.
    pub accent_text: Hsla,
    /// Foreground text color rendered on solid [`crate::StatusBadge`] containers
    /// (white in dark mode, black in light mode).
    pub badge_foreground: Hsla,
    /// Solid fill for muted [`crate::StatusBadge`] containers.
    pub badge_muted_background: Hsla,
    /// High-visibility keyboard focus-visible ring color.
    pub focus_ring: Hsla,
    /// Muted sage semantic color for added / clean / read-only states.
    pub success: Hsla,
    /// Warm ochre semantic color for modified / untracked states.
    pub warning: Hsla,
    /// Muted brick semantic color for deleted / conflicted / error states.
    pub danger: Hsla,
    /// Subtle background tint for added unified diff lines.
    pub diff_added_background: Hsla,
    /// Foreground color for added unified diff lines and `+` indicators.
    pub diff_added_foreground: Hsla,
    /// Subtle background tint for removed unified diff lines.
    pub diff_removed_background: Hsla,
    /// Foreground color for removed unified diff lines and `-` indicators.
    pub diff_removed_foreground: Hsla,
    /// Warm neutral background tint for unified diff hunk header rows.
    pub diff_hunk_background: Hsla,
    /// Foreground color for old/new diff line numbers.
    pub diff_line_number: Hsla,
    /// Reserved words, markup tags and preprocessor directives in diffs.
    pub syntax_keyword: Hsla,
    /// Type names, variables with a sigil and data keys in diffs.
    pub syntax_type: Hsla,
    /// String and character literals in diffs.
    pub syntax_string: Hsla,
    /// Numbers and language constants in diffs.
    pub syntax_number: Hsla,
    /// Comments in diffs.
    pub syntax_comment: Hsla,
    /// Called functions and macros in diffs.
    pub syntax_function: Hsla,
    /// Background of a find match in a diff; its text uses `text_primary`. The current
    /// match uses `accent` with `accent_foreground` instead.
    pub find_match: Hsla,
    /// Translucent text-selection highlight in inputs.
    pub selection: Hsla,
    /// Scrim drawn behind modal dialogs.
    pub overlay: Hsla,
    /// Fixed swimlane palette for the commit history network graph (lane 0 is the primary accent).
    pub graph_lanes: [Hsla; 6],
}

/// Consistent 4px-grid spacing scale (`4, 8, 12, 16, 20, 24, 32`).
pub struct Spacing;

impl Spacing {
    /// 4 logical pixels.
    pub const XS: f32 = 4.0;
    /// 8 logical pixels.
    pub const SM: f32 = 8.0;
    /// 12 logical pixels.
    pub const MD: f32 = 12.0;
    /// 16 logical pixels.
    pub const LG: f32 = 16.0;
    /// 20 logical pixels.
    pub const XL: f32 = 20.0;
    /// 24 logical pixels.
    pub const XXL: f32 = 24.0;
    /// 32 logical pixels.
    pub const XXXL: f32 = 32.0;

    /// Converts a spacing step into GPUI [`Pixels`].
    #[must_use]
    pub fn px(value: f32) -> Pixels {
        px(value)
    }
}

/// Shared typographic scale and the single application font family.
///
/// gittsu renders every component *and* the diff viewer with one monospaced family so
/// labels, paths, hashes, and code share the same rhythm and diff columns stay aligned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Typography {
    /// The one font family used for all text. Set once on the window root and inherited.
    pub font_family: &'static str,
    /// Application brand title size.
    pub app_title: f32,
    /// Section and panel heading size.
    pub section_heading: f32,
    /// Primary body text size.
    pub body: f32,
    /// Secondary label and metadata size.
    pub secondary: f32,
    /// Compact badge and caption size.
    pub caption: f32,
    /// Button and toolbar control label size.
    pub button: f32,
    /// Monospaced code diff content size.
    pub code: f32,
    /// Monospaced diff line number gutter size.
    pub diff_line_number: f32,
}

impl Typography {
    /// Returns the default desktop typographic scale using [`Self::DEFAULT_FONT_FAMILY`].
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            font_family: Self::DEFAULT_FONT_FAMILY,
            app_title: 13.0,
            section_heading: 12.0,
            body: 12.0,
            secondary: 11.0,
            caption: 10.0,
            button: 11.0,
            code: 12.0,
            diff_line_number: 11.0,
        }
    }

    /// Preferred monospaced font families on Windows, best first.
    ///
    /// The last entry ships with every supported Windows version and is the safe default.
    pub const FONT_FAMILY_CANDIDATES: &'static [&'static str] = &["Cascadia Mono", "Consolas"];

    /// Always-available fallback family (the last of [`Self::FONT_FAMILY_CANDIDATES`]).
    pub const DEFAULT_FONT_FAMILY: &'static str = "Consolas";

    /// Picks the first [`Self::FONT_FAMILY_CANDIDATES`] entry present in `installed`.
    ///
    /// GPUI silently substitutes a proportional system font for missing families, which
    /// would break diff column alignment, so the family is resolved once at startup
    /// against the installed font list. Falls back to [`Self::DEFAULT_FONT_FAMILY`].
    #[must_use]
    pub fn resolve_font_family<S: AsRef<str>>(installed: &[S]) -> &'static str {
        Self::FONT_FAMILY_CANDIDATES
            .iter()
            .copied()
            .find(|candidate| {
                installed
                    .iter()
                    .any(|name| name.as_ref().eq_ignore_ascii_case(candidate))
            })
            .unwrap_or(Self::DEFAULT_FONT_FAMILY)
    }
}

/// Shared layout geometry constants for consistent control alignment.
pub struct ControlMetrics;

impl ControlMetrics {
    /// Height of the top application toolbar (two-line repository/branch/sync sections).
    pub const TOOLBAR_HEIGHT: f32 = 46.0;
    /// Height reserved for repository and operation status.
    pub const STATUS_BAR_HEIGHT: f32 = 24.0;
    /// Width of the branch and sync sections in the toolbar.
    pub const TOOLBAR_SECTION_WIDTH: f32 = 210.0;
    /// Default width of the left Changes/History sidebar (the user can drag to resize).
    pub const SIDEBAR_WIDTH: f32 = 310.0;
    /// Narrowest the sidebar can be dragged.
    pub const SIDEBAR_MIN_WIDTH: f32 = 220.0;
    /// Widest the sidebar can be dragged.
    pub const SIDEBAR_MAX_WIDTH: f32 = 640.0;
    /// Width always left for the diff / detail pane when resizing the sidebar.
    pub const MAIN_PANE_MIN_WIDTH: f32 = 360.0;
    /// Standard interactive button and control height.
    pub const CONTROL_HEIGHT: f32 = 28.0;
    /// Height of compact inline buttons (diff hunk actions).
    pub const COMPACT_CONTROL_HEIGHT: f32 = 18.0;
    /// Fixed row height for virtualized file list entries.
    pub const FILE_ROW_HEIGHT: f32 = 34.0;
    /// Fixed row height for virtualized commit list entries.
    pub const COMMIT_ROW_HEIGHT: f32 = 24.0;
    /// Fixed row height for virtualized unified diff lines and hunk banners.
    pub const DIFF_ROW_HEIGHT: f32 = 22.0;
    /// Corner radius for standard controls.
    pub const RADIUS_SM: f32 = 4.0;
    /// Corner radius for panels and popovers.
    pub const RADIUS_MD: f32 = 6.0;
}

/// Root theme container combining appearance mode, semantic colors, and typography.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Active theme mode.
    pub mode: ThemeMode,
    /// Semantic color tokens.
    pub colors: ThemeColors,
    /// Typographic scale.
    pub typography: Typography,
}

impl Theme {
    /// Returns a copy of this theme rendering all text with `family`.
    #[must_use]
    pub const fn with_font_family(mut self, family: &'static str) -> Self {
        self.typography.font_family = family;
        self
    }

    /// Returns the theme corresponding to `mode`.
    #[must_use]
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    /// Returns the warm charcoal dark theme with the gittsu sky-blue accent (default).
    #[must_use]
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            colors: ThemeColors {
                background: rgb(0x0014_1413).into(),
                surface: rgb(0x001C_1B18).into(),
                surface_elevated: rgb(0x0026_2522).into(),
                surface_hover: rgb(0x002E_2D29).into(),
                surface_selected: rgb(0x001E_2C31).into(),
                border: rgb(0x0036_342F).into(),
                border_subtle: rgb(0x0028_2723).into(),
                text_primary: rgb(0x00F0_EFEA).into(),
                text_secondary: rgb(0x00B0_AEA5).into(),
                text_muted: rgb(0x00B0_AEA5).into(),
                accent: rgb(0x003B_B4DB).into(),
                accent_hover: rgb(0x005B_C3E4).into(),
                accent_pressed: rgb(0x002A_9DC3).into(),
                accent_foreground: rgb(0x000B_1A20).into(),
                accent_text: rgb(0x005B_C3E4).into(),
                badge_foreground: rgb(0x00FF_FFFF).into(),
                badge_muted_background: rgb(0x004A_4843).into(),
                focus_ring: rgb(0x005B_C3E4).into(),
                success: rgb(0x004F_8A56).into(),
                warning: rgb(0x00B8_7D2B).into(),
                danger: rgb(0x00C4_4D41).into(),
                diff_added_background: rgb(0x001D_271E).into(),
                diff_added_foreground: rgb(0x0092_C994).into(),
                diff_removed_background: rgb(0x002B_1E1D).into(),
                diff_removed_foreground: rgb(0x00E6_9187).into(),
                diff_hunk_background: rgb(0x0023_211E).into(),
                diff_line_number: rgb(0x00B0_AEA5).into(),
                syntax_keyword: rgb(0x00C9_A2F2).into(),
                syntax_type: rgb(0x0073_C2DD).into(),
                syntax_string: rgb(0x00E2_C27F).into(),
                syntax_number: rgb(0x00EF_A5C8).into(),
                syntax_comment: rgb(0x00A3_A096).into(),
                syntax_function: rgb(0x00E9_B07A).into(),
                find_match: rgb(0x004D_4220).into(),
                selection: rgba(0x3BB4_DB59).into(),
                overlay: rgba(0x0000_0099).into(),
                graph_lanes: [
                    rgb(0x003B_B4DB).into(),
                    rgb(0x00E0_A855).into(),
                    rgb(0x006B_BF73).into(),
                    rgb(0x00E0_7A68).into(),
                    rgb(0x00A9_8EE0).into(),
                    rgb(0x0058_B8A8).into(),
                ],
            },
            typography: Typography::standard(),
        }
    }

    /// Returns the warm parchment light theme with the gittsu sky-blue accent.
    ///
    /// Intentionally avoids pure `#FFFFFF` to keep long code-review sessions calm and glare-free.
    #[must_use]
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            colors: ThemeColors {
                background: rgb(0x00F5_F4ED).into(),
                surface: rgb(0x00FB_FAF9).into(),
                surface_elevated: rgb(0x00EF_ECE4).into(),
                surface_hover: Hsla::from(rgb(0x00EF_ECE4))
                    .blend(Hsla::from(rgb(0x00E8_E4DA)).opacity(0.4)),
                surface_selected: rgb(0x00DC_EEF4).into(),
                border: rgb(0x00DD_D8CC).into(),
                border_subtle: rgb(0x00E9_E5DC).into(),
                text_primary: rgb(0x001E_1D1A).into(),
                text_secondary: rgb(0x005C_5A54).into(),
                text_muted: rgb(0x005C_5A54).into(),
                accent: rgb(0x003B_B4DB).into(),
                accent_hover: rgb(0x002F_A6CD).into(),
                accent_pressed: rgb(0x0026_93B8).into(),
                accent_foreground: rgb(0x000B_1A20).into(),
                accent_text: rgb(0x001A_7090).into(),
                badge_foreground: rgb(0x0014_1413).into(),
                badge_muted_background: rgb(0x00D6_D1C5).into(),
                focus_ring: rgb(0x0026_93B8).into(),
                success: rgb(0x009B_CA9F).into(),
                warning: rgb(0x00E5_BE7E).into(),
                danger: rgb(0x00E6_9D95).into(),
                diff_added_background: rgb(0x00EB_F3EC).into(),
                diff_added_foreground: rgb(0x002C_6235).into(),
                diff_removed_background: rgb(0x00F7_E9E7).into(),
                diff_removed_foreground: rgb(0x009E_342A).into(),
                diff_hunk_background: rgb(0x00EC_E8DF).into(),
                diff_line_number: rgb(0x005C_5A54).into(),
                syntax_keyword: rgb(0x006F_3FB0).into(),
                syntax_type: rgb(0x0017_698A).into(),
                syntax_string: rgb(0x0080_5400).into(),
                syntax_number: rgb(0x00A3_3A70).into(),
                syntax_comment: rgb(0x0063_6159).into(),
                syntax_function: rgb(0x0094_4612).into(),
                find_match: rgb(0x00EB_CB6A).into(),
                selection: rgba(0x3BB4_DB47).into(),
                overlay: rgba(0x1E1D_1A59).into(),
                graph_lanes: [
                    rgb(0x001F_799B).into(),
                    rgb(0x00A5_6914).into(),
                    rgb(0x003A_8543).into(),
                    rgb(0x00C2_4F3C).into(),
                    rgb(0x0078_58B5).into(),
                    rgb(0x0028_8576).into(),
                ],
            },
            typography: Typography::standard(),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(color: Hsla) -> f32 {
        let rgba = color.to_rgb();
        let channel = |v: f32| {
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(rgba.r) + 0.7152 * channel(rgba.g) + 0.0722 * channel(rgba.b)
    }

    fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
        let (la, lb) = (relative_luminance(a), relative_luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn text_contrast_survives_interaction_and_diff_surfaces() {
        for theme in [Theme::dark(), Theme::light()] {
            let c = theme.colors;
            for surface in [
                c.background,
                c.surface,
                c.surface_elevated,
                c.surface_hover,
                c.surface_selected,
            ] {
                for ink in [
                    c.text_primary,
                    c.text_secondary,
                    c.text_muted,
                    c.accent_text,
                    c.diff_added_foreground,
                    c.diff_removed_foreground,
                ] {
                    assert!(
                        contrast_ratio(ink, surface) >= 4.5,
                        "{ink:?} on {surface:?}"
                    );
                }
            }
            for surface in [
                c.diff_added_background,
                c.diff_removed_background,
                c.diff_hunk_background,
            ] {
                assert!(contrast_ratio(c.diff_line_number, surface) >= 4.5);
            }
            for surface in [
                c.surface,
                c.diff_added_background,
                c.diff_removed_background,
            ] {
                for ink in [
                    c.syntax_keyword,
                    c.syntax_type,
                    c.syntax_string,
                    c.syntax_number,
                    c.syntax_comment,
                    c.syntax_function,
                ] {
                    assert!(
                        contrast_ratio(ink, surface) >= 4.5,
                        "syntax {ink:?} on {surface:?}"
                    );
                }
            }
            // Find matches replace the syntax color with readable text on their fill.
            assert!(contrast_ratio(c.text_primary, c.find_match) >= 4.5);
            assert!(contrast_ratio(c.accent_foreground, c.accent) >= 4.5);
            for line in [
                c.surface,
                c.diff_added_background,
                c.diff_removed_background,
            ] {
                assert!(
                    contrast_ratio(c.find_match, line) >= 1.3,
                    "a match must stand out from its line"
                );
            }
            // Check-state icons are graphics that carry meaning: WCAG 1.4.11 asks for 3:1.
            for icon in [c.diff_added_foreground, c.diff_removed_foreground] {
                for surface in [c.background, c.surface_elevated, c.surface_hover] {
                    assert!(
                        contrast_ratio(icon, surface) >= 3.0,
                        "status icon {icon:?} on {surface:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn accent_is_gittsu_sky_blue_in_both_modes() {
        let sky_blue: Hsla = rgb(0x003B_B4DB).into();
        assert_eq!(Theme::dark().colors.accent, sky_blue);
        assert_eq!(Theme::light().colors.accent, sky_blue);
    }

    #[test]
    fn graph_lane_palette_provides_distinct_colors_in_both_modes() {
        for theme in [Theme::dark(), Theme::light()] {
            let lanes = theme.colors.graph_lanes;
            for (i, a) in lanes.iter().enumerate() {
                for surface in [
                    theme.colors.surface,
                    theme.colors.surface_hover,
                    theme.colors.surface_selected,
                ] {
                    assert!(
                        contrast_ratio(*a, surface) >= 3.0,
                        "lane {i} lacks contrast in {:?}",
                        theme.mode
                    );
                }
                for b in &lanes[i + 1..] {
                    assert_ne!(a, b);
                }
            }
        }
    }

    #[test]
    fn single_font_family_resolves_to_installed_candidate_or_default() {
        let preferred = Typography::FONT_FAMILY_CANDIDATES[0];
        assert_eq!(
            Typography::resolve_font_family(&["Arial", preferred]),
            preferred
        );
        assert_eq!(
            Typography::resolve_font_family(&[preferred.to_ascii_lowercase()]),
            preferred
        );
        let none: [&str; 0] = [];
        assert_eq!(
            Typography::resolve_font_family(&none),
            Typography::DEFAULT_FONT_FAMILY
        );
        assert_eq!(
            Typography::FONT_FAMILY_CANDIDATES.last().copied(),
            Some(Typography::DEFAULT_FONT_FAMILY)
        );

        // Theme switching keeps the resolved family.
        let theme = Theme::dark().with_font_family(preferred);
        assert_eq!(theme.typography.font_family, preferred);
        assert_eq!(
            Theme::dark().typography.font_family,
            Typography::DEFAULT_FONT_FAMILY
        );
    }

    #[test]
    fn theme_mode_toggle_switches_between_dark_and_light() {
        assert_eq!(ThemeMode::default(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.toggle(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.toggle(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.label(), "Dark");
        assert_eq!(ThemeMode::Light.label(), "Light");
    }

    #[test]
    fn for_mode_returns_matching_theme() {
        let dark = Theme::for_mode(ThemeMode::Dark);
        let light = Theme::for_mode(ThemeMode::Light);
        assert_eq!(dark, Theme::dark());
        assert_eq!(light, Theme::light());
        assert_ne!(dark.colors.background, light.colors.background);
    }

    #[test]
    fn dark_and_light_themes_preserve_contrast_and_warm_parchment_invariant() {
        let dark = Theme::dark();
        let light = Theme::light();
        let pure_white: Hsla = rgb(0x00FF_FFFF).into();

        // Dark surfaces stay dark while primary text stays bright.
        assert!(dark.colors.background.l < 0.15);
        assert!(dark.colors.surface.l < 0.20);
        assert!(dark.colors.text_primary.l > 0.85);

        // Light surfaces stay warm parchment and never use pure #FFFFFF.
        assert!(light.colors.background.l > 0.90);
        assert!(light.colors.surface.l > 0.95);
        assert!(light.colors.text_primary.l < 0.20);
        assert_ne!(light.colors.background, pure_white);
        assert_ne!(light.colors.surface, pure_white);
        assert_ne!(light.colors.surface_elevated, pure_white);

        // Accent foreground and accent text meet WCAG AA (4.5:1) in both themes.
        for theme in [dark, light] {
            let c = theme.colors;
            assert!(contrast_ratio(c.accent_foreground, c.accent) >= 4.5);
            assert!(contrast_ratio(c.accent_text, c.surface) >= 4.5);
            assert!(contrast_ratio(c.accent_text, c.background) >= 4.5);
        }

        // Solid StatusBadge foreground is white in dark mode and black/near-black in light mode.
        assert_eq!(dark.colors.badge_foreground, pure_white);
        assert!(light.colors.badge_foreground.l < 0.15);
    }
}
