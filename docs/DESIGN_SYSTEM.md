# gittsu Design System

All visual tokens and reusable UI primitives live in `gittsu-ui`. Feature views in `gittsu-workspace` must consume `Theme` tokens and `gittsu-ui` components rather than hardcoding colors or duplicating presentation primitives.

## Visual Identity

gittsu has a calm, warm, high-clarity native desktop look:

- **Warm Neutrals:** Deep warm charcoal surfaces in dark mode (`#141413`–`#262522`) and warm parchment/cream surfaces in light mode (`#F5F4ED`–`#FBFAF9`, never stark `#FFFFFF`), paired with warm stone secondary text.
- **Single gittsu Sky-Blue Accent:** `#3BB4DB` (the mascot's blue) is the accent fill in both modes. Use it only for primary actions, active indicators, and keyboard focus. Accent-colored *text* uses the separate `accent_text` token (`#5BC3E4` dark / `#1A7090` light), because the bright fill is too light to read as text on parchment. Keeping the accent restrained preserves readability and visual calm.
- **One Font Everywhere:** Every component (toolbar, sidebar rows, buttons, badges, commit panel) and the diff viewer render with the same monospaced family. See [Typography](#typography-typography).
- **Tonal Hierarchy over Heavy Borders:** Panes and controls are separated mainly by subtle warm tonal shifts and low-contrast `1px` hairlines, not heavy outlines or drop shadows.
- **Code-Tool Clarity:** Uncluttered toolbars, scannable file and commit rows, muted semantic Git badges, and crisp unified diffs.
- **Compact Native Density:** Consistent control heights (`46px` two-line toolbar, `28px` buttons, `34px` file rows, `24px` commit rows, `22px` diff rows), no decorative chrome, and SVG icons only (never emoji or Unicode glyphs).

## Application Header

The header follows the familiar desktop Git client layout: full-height, two-line sections separated by `1px` dividers, sitting on the darkest `background` surface.

| Section | Width | Caption (muted, `10px`) | Title (semibold, `12px`) | Behavior |
| --- | --- | --- | --- | --- |
| Repository selector | Current sidebar width (default `310px`); follows the sidebar when it is resized | `Current repository` | Repository name | Open a sidebar-width picker under the header. Pin Filter and Add above the scrolling list. Show three recent entries, then group remaining checkouts by GitHub owner or Local without duplicates. Highlight the current checkout with a check mark and show its known sync direction |
| Branch selector | `TOOLBAR_SECTION_WIDTH` (`210px`) | `Current branch` | Branch / unborn / detached label | Dropdown caret; opens the branch menu (local and remote branches, `New Branch…`) |
| Sync call to action | `TOOLBAR_SECTION_WIDTH` (`210px`) | Context description (for example `Check for remote changes`, `2 commits ahead`), or the live progress phase and percent while running | `Publish branch`, `Fetch origin`, `Pull origin`, or `Push origin` | Derived from `BranchInfo::sync_action()`; runs the operation. While any operation runs it shows progress and a cancel button appears |
| Utilities (right) | content | - | - | Pull request badge (signed in to GitHub, open pull request for the branch), `Read-only` badge (only when Git is unavailable), refresh button with busy state, and the hamburger (`Menu`) button |

All sections use the shared `ToolbarSection` component. The open section is highlighted with the `surface` tone and a `2px` accent bar along its bottom edge. Sync actions follow the usual flow: **publish** when nothing tracks the branch, **pull** when behind (pull wins when the branch has diverged), **push** when only ahead, otherwise **fetch**. Show a compact count pill for measured outgoing or incoming commits. The action icon gives the direction. Omit the pill for zero, unknown or capped counts. Keep file staging independent from commit divergence.

### Application menu (hamburger)

The hamburger button opens a right-aligned popover that holds app-level settings, so the header stays free of one-off toggles:

- **Appearance:** `System` (monitor), `Light` (sun), and `Dark` (moon) radio items. The active preference is tinted `surface_selected` and marked with a check. `System` follows the OS appearance live. The choice is saved in the app data folder. `Ctrl+Shift+T` switches between explicit Light and Dark.
- **Clone Repository…** (`Ctrl+Shift+O`).
- **Open Repository…** (`Ctrl+O`).
- **GitHub** (only when a client ID is configured): `Sign in to GitHub…` (log-in icon) while signed out, `Checking sign-in…` while the saved token is confirmed, or `Signed in as <login>` with `Sign Out` (log-out icon).
- **Settings:** visible but disabled, reserving the place for future application settings.

The repository, branch and hamburger menus dim the workspace below the toolbar using the theme’s translucent `overlay` color. Keep the toolbar interactive and context menu backdrops transparent. Menus close on `Escape`, on selection or on an outside click.

## Live refresh behavior

A live update uses the existing refresh state. Keep the previous list visible while loading and preserve the draft, tab and valid selection. If a clean repository receives its first edit, show that file automatically. Keep manual refresh available. Avoid a toast or a new activity entry for each save. Invalidate stale discard reviews and preserve input in open clone and branch dialogs.

## Staging, Commit Panel, and Feedback

- **Changes list:** each row has a `Checkbox` (checked = fully staged, indeterminate = partially staged); the list header has a tri-state "all files" checkbox and a `Discard all…` action. Clicking the checkbox never changes the selected file.
- **Diff header actions:** `Stage file` / `Unstage file`, `Discard…` (danger), and an `Unstaged | Staged` segmented toggle when the file has both sides. Each hunk header carries a compact `Stage hunk` / `Unstage hunk` button for modified files.
- **Commit panel:** single-line summary (required) and three-row description `TextInput`s plus a primary `Commit to <branch>` button (`Ctrl+Enter`). Keep the icon and one semibold line centered. Ellipsize the branch within the available width and retain the full accessible name. A disabled primary action uses a neutral elevated surface with a legible reason. The button explains why it is disabled, including conflicts, empty drafts and refreshes. Each repository has its own in-memory draft.
- **Bottom status bar:** reserve 24 px for branch, tracking, working-tree counts and operation activity. Show progress, completed actions with elapsed time, cancellation and errors here. Details opens a scrollable panel above the bar. Dismiss clears the message. Keep the area beneath the toolbar free of notification banners.
- **Dialogs:** `Dialog` is a centered panel over an `overlay` scrim. Used for discard confirmation (lists the files, danger confirm button), new branch (validated name), and clone (URL, destination folder with a picker, progress, cancel). `Escape` or clicking the scrim dismisses, except while a clone runs. Keep Tab and Shift+Tab inside the dialog and restore focus on dismissal. Block unrelated workspace shortcuts. Show the complete scrollable discard list and enable confirmation only after review succeeds.
- Checkboxes expose checked, mixed and unchecked states. Disabled checkboxes skip keyboard activation. Use Space on a focused checkbox to toggle it.
- Keep branch choices virtualized. Show the remote prefix for tracking branches. For a push, show the resolved remote and destination branch. Label unknown and capped tracking without presenting zero as an exact count.

### Branch switch confirmation

When at least one file is staged, including partial staging and files hidden by a filter, show **Bring staged changes?** before changing branches. Name the current and destination branches, show the staged count and explain that compatible unstaged edits come along. This applies to local, remote and newly created branches, including branches created from History.

Focus **Stay on this branch** first. Stay, Escape and dismissal close the prompt without running Git or creating a branch. **Bring changes** submits the reviewed switch once. A refresh or repository change invalidates the prompt. Unstaged-only and clean checkouts use the existing direct switch.

### Conflicts in Changes

Use one danger alert per conflicted file and keep the unresolved count separate from staged changes. The alert in the Changes header selects the next visible conflict and wraps around. The filter still scopes the list. Disable the bulk checkbox and replace bulk discard while conflicts are visible. Keep copy actions in the conflict context menu.

The main pane shows the path and **Open in IDE** beside **Mark resolved**. On first use, choose the installed editor executable. Remember a successful launch for this window and offer **Change IDE**. Saving alone keeps the conflict open. Marking resolved stages the current file, then refreshes the repository. Failures appear through the standard operation notice. Without supported Git, show the conflict and allow external resolution and refresh.

## Resizable Sidebar

Drag the `6px` handle on the sidebar's right edge to resize the Changes/History sidebar. The handle shows a column-resize cursor and a `2px` accent line while dragging; double-click it to restore the default `310px`. The width is clamped between `SIDEBAR_MIN_WIDTH` (`220px`) and `SIDEBAR_MAX_WIDTH` (`640px`), and always leaves `MAIN_PANE_MIN_WIDTH` (`360px`) for the diff pane. The repository header section and its dropdown follow the sidebar width, so the header stays aligned with the columns below.

## Icons

All interface icons are SVG files embedded in the executable and served to GPUI by `gittsu_ui::Assets` (an `AssetSource`; register it with `Application::with_assets(Assets)`). This follows the approach of [Arke](https://github.com/Koimsurai/Arke): each SVG is a single-color shape that GPUI rasterizes as a mask and tints with the element's `text_color`, so one file works in every theme. Arke's own icons are AGPL-3.0 and are **not** copied. The filled dot is drawn locally for legibility at 14 px. The remaining icons come from **[Lucide](https://lucide.dev)** (ISC license; notice in `crates/gittsu-ui/assets/icons/LICENSE-lucide.txt`). On import, `stroke="currentColor"` becomes `stroke="black"`, because only the shape matters for the mask.

| `Icon` variant | Lucide source | Used for |
| --- | --- | --- |
| `Menu` | `menu` | Hamburger application menu |
| `Monitor` | `monitor` | Current repository section |
| `GitBranch` | `git-branch` | Current branch section |
| `ChevronDown` | `chevron-down` | Dropdown caret |
| `RefreshCw` | `refresh-cw` | Idle Refresh and Fetch actions |
| `LoaderCircle` | [Lucide loader-circle](https://github.com/lucide-icons/lucide/blob/main/icons/loader-circle.svg) | Active work only, static under reduced motion |
| `Upload` | `upload` | Publish repository / branch |
| `ArrowDown` | `arrow-down` | Pull |
| `ArrowUp` | `arrow-up` | Push |
| `ArrowDownUp` | `arrow-down-up` | Sync placeholder (no repository open) |
| `Sun` / `Moon` | `sun` / `moon` | Light / Dark appearance items |
| `Check` | `check` | Selected menu item |
| `CircleAlert` | `circle-exclamation-point` | Error state |
| `GitCommit` | `git-commit-horizontal` | Commit identifiers |
| `FolderOpen` | `folder-open` | Open Repository… |
| `Settings` | `settings` | Settings (future) |
| `Lock` | `lock` | Read-only marker (reserved) |
| `Trash2` | `trash-2` | Discard actions |
| `Plus` / `Minus` | `plus` / `minus` | Stage / unstage file, New Branch, added or untracked / deleted files |
| `Dot` / `ArrowRight` | local filled dot / `arrow-right` | Modified / renamed files |
| `X` | `x` | Dismiss notice, cancel operation |
| `Download` | `download` | Clone Repository… |
| `CircleCheck` | `circle-check` | Success notice |
| `Undo2` | `undo-2` | Reserved for undo actions |
| `Info` | `info` | Informational notice |
| `Search` | `search` | Filter and find fields |
| `GitPullRequest` | `git-pull-request` | Pull request badge, Open and Create Pull Request |
| `ExternalLink` | `external-link` | Open on GitHub, Open GitHub in the sign-in dialog |
| `Copy` | `copy` | Copy the sign-in code |
| `LogIn` / `LogOut` | `log-in` / `log-out` | Sign in to GitHub / Sign Out |
| `CircleDashed` | `circle-dashed` | Checks still running. Static, unlike the loader |

To add an icon: copy the Lucide SVG into `crates/gittsu-ui/assets/icons/`, replace `currentColor` with `black`, and add a variant to the `icon_set!` list in `icons.rs`. A unit test checks that every variant is embedded, served, and mask-ready. Only draw a custom SVG (24×24, 2px stroke, round caps and joins, to match) when Lucide has no suitable icon.

## Brand Mark & Application Icon

- **Artwork:** The gittsu ninja cat (sky-blue head, terracotta headband, charcoal mask). The source image is cleaned up (stray background speckles removed, cropped square) with no added outline.
- **Executable icon:** `crates/gittsu-app/assets/gittsu.ico` holds `16`, `20`, `24`, `32`, `40`, `48`, `64`, `128`, and `256` px frames. `crates/gittsu-app/build.rs` embeds it as Windows icon resource ID `1`, which GPUI uses for the window, taskbar, and Alt+Tab icon, and Explorer uses for the `.exe`. The same resource script adds version info naming the app `gittsu`. Windows reads the `.ico` itself; the app never decodes it.
- **In-app mark:** `GittsuMark` is pure vector. The shuriken mark is composed of two single-color SVG layers (`crates/gittsu-ui/assets/brand/mark-bevel.svg` and `mark-blade.svg`): sky-blue bevels (`#3BB4DB`) and charcoal blades (`#151514`). They are stacked bottom to top and each is tinted with its fixed brand color (`MarkLayer::rgb`). Like the icons, the layers render through GPUI's SVG mask path, so no PNG or other raster image is decoded at runtime. The mark appears on the welcome screen, not in the header.

## Theme Modes (`ThemeMode`)

Both appearances are first-class citizens via `Theme::dark()`, `Theme::light()`, and `Theme::for_mode(ThemeMode)`. The user's `ThemePreference` (`System` by default, `Light`, or `Dark`) resolves to a mode; `System` reads the window appearance and updates when the OS setting changes.

- **Dark (`ThemeMode::Dark`):** Warm charcoal canvas with stone neutrals and the sky-blue accent.
- **Light (`ThemeMode::Light`):** Warm parchment canvas with ink/stone typography and the same sky-blue accent fill. It intentionally avoids pure `#FFFFFF` to prevent glare during long code-review sessions.

Switching modes keeps the resolved font family (`Theme::with_font_family`).

## Semantic Color Tokens (`ThemeColors`)

| Token | Dark (`Theme::dark()`) | Light (`Theme::light()`) | Role |
| --- | --- | --- | --- |
| `background` | `#141413` | `#F5F4ED` | Base application canvas behind panes |
| `surface` | `#1C1B18` | `#FBFAF9` | Primary sidebar and content panels |
| `surface_elevated` | `#262522` | `#EFECE4` | Toolbar, dropdown menus, section headers, and input frames |
| `surface_hover` | `#2E2D29` | 40% `#E8E4DA` over `surface_elevated` | Subtle interactive hover feedback on rows and controls |
| `surface_selected` | `#1E2C31` | `#DCEEF4` | Calm accent-tinted active row and tab selection |
| `border` | `#36342F` | `#DDD8CC` | Primary structural `1px` pane dividers and control outlines |
| `border_subtle` | `#282723` | `#E9E5DC` | Low-contrast hairlines separating list rows and headers |
| `text_primary` | `#F0EFEA` | `#1E1D1A` | Primary labels, filenames, and diff code |
| `text_secondary` | `#B0AEA5` | `#5C5A54` | Parent paths, commit metadata, and secondary labels |
| `text_muted` | `#B0AEA5` | `#5C5A54` | Line numbers, placeholders, and disabled labels |
| `accent` | `#3BB4DB` | `#3BB4DB` | gittsu sky-blue accent fill (primary buttons, active indicators) |
| `accent_hover` | `#5BC3E4` | `#2FA6CD` | Hover state of `accent` |
| `accent_pressed` | `#2A9DC3` | `#2693B8` | Pressed state of `accent` |
| `accent_foreground` | `#0B1A20` | `#0B1A20` | Text/icon color on `accent` fills (about 7.4:1 contrast) |
| `accent_text` | `#5BC3E4` | `#1A7090` | Accent-colored text on regular surfaces (commit hashes, progress text); at least 4.5:1 |
| `focus_ring` | `#5BC3E4` | `#2693B8` | Keyboard focus-visible outline |
| `success` | `#74A876` | `#3D7A47` | Added / clean / read-only semantic accent (muted sage) |
| `warning` | `#D49B54` | `#A66D24` | Modified / untracked semantic accent (warm ochre) |
| `danger` | `#D66B5E` | `#B84237` | Deleted / conflicted / error semantic accent (muted brick) |
| `diff_added_background` | `#1D271E` | `#EBF3EC` | Subtle sage-tinted background for added diff lines |
| `diff_added_foreground` | `#92C994` | `#2C6235` | Foreground text and `+` sigil for added diff lines |
| `diff_removed_background` | `#2B1E1D` | `#F7E9E7` | Subtle brick-tinted background for removed diff lines |
| `diff_removed_foreground` | `#E69187` | `#9E342A` | Foreground text and `-` sigil for removed diff lines |
| `diff_hunk_background` | `#23211E` | `#ECE8DF` | Warm neutral banner for unified diff hunk headers (`@@ ... @@`) |
| `diff_line_number` | `#B0AEA5` | `#5C5A54` | Dual-gutter old/new line numbers |
| `syntax_keyword` | `#C9A2F2` | `#6F3FB0` | Keywords and language constants in diff code |
| `syntax_type` | `#73C2DD` | `#17698A` | Built-in and capitalized type names, markup tags and data keys |
| `syntax_string` | `#E2C27F` | `#805400` | String and character literals |
| `syntax_number` | `#EFA5C8` | `#A33A70` | Numeric literals |
| `syntax_comment` | `#A3A096` | `#636159` | Comments and preprocessor lines |
| `syntax_function` | `#E9B07A` | `#944612` | Called or declared function names |
| `find_match` | `#4D4220` | `#EBCB6A` | Fill behind a find match; its text uses `text_primary`. The current match uses `accent` with `accent_foreground` |
| `selection` | `#3BB4DB` at 35% | `#3BB4DB` at 28% | Selected text inside `TextInput` |
| `overlay` | `#000000` at 60% | `#1E1D1A` at 35% | Scrim behind dialogs |

## Spacing Scale (`Spacing`)

Strict 4px base grid: `4`, `8`, `12`, `16`, `20`, `24`, `32` logical pixels (`XS`, `SM`, `MD`, `LG`, `XL`, `XXL`, `XXXL`).

## Typography (`Typography`)

**Exactly one font family** is used for all text: diffs, line numbers, and every main component. It is a monospaced system font (nothing bundled, so the executable stays small):

| Platform | Preferred | Guaranteed fallback (`DEFAULT_FONT_FAMILY`) |
| --- | --- | --- |
| Windows | `Cascadia Mono` | `Consolas` |

How it is resolved and applied:

1. `WorkspaceView` calls `Typography::resolve_font_family(&text_system.all_font_names())` **once** at construction. This picks the first installed entry of `FONT_FAMILY_CANDIDATES`. GPUI silently substitutes the *proportional* system UI font for a missing family, which would misalign diff columns, so the family is never hard-coded blindly.
2. The result is stored in `Theme.typography.font_family`. The window root sets it **once**, and every element inherits it. Components and views must **not** call `.font_family(...)` themselves.

Hierarchy comes from size and weight alone:

- **Application Title:** `13px` semibold
- **Section Heading / Toolbar Title / Body:** `12px` (semibold for headings and titles)
- **Secondary Text / Button Text / Diff Line Numbers:** `11px`
- **Code:** `12px`
- **Caption / Badge / Toolbar Caption:** `10px`

## Motion and visual discipline

Use the shared [motion helpers](../crates/gittsu-ui/src/motion.rs). Keep click targets, visible information and keyboard focus available from the first frame.

| Interaction | Duration | Behavior |
| --- | ---: | --- |
| File, hunk and commit selection, pane swaps, live updates | 0 ms | Apply data immediately and preserve focus |
| Menus, dialog entry, segmented indicator, hover and focus feedback | 110 ms | Cubic ease-out with a solid focus outline |
| Details, status feedback and progress changes | 160 ms | Ease out from the displayed value and avoid replaying on unrelated renders |
| Reduced motion | 0 ms | Keep progress, selection and focus visible |

The loading ring makes one linear turn every 960 ms at up to 30 frames per second, only while work is active. Use GPUI’s timed SVG transformation without a workspace timer. Keep the sync section width fixed and place Cancel inside it. Show the current phase with its percentage first. Show the 160 ms progress fill only when Git provides a fraction. Cancellation drops stale progress immediately and keeps the operation visible until Git returns.

Use tonal surfaces and 1 px hairlines. Avoid glows, gradient borders, translucent panels, decorative icon containers, nested cards and idle animation. Keep semantic Git colors for Git states. Use the readable diff foreground tokens for addition and deletion text. Keep body and accent text at 4.5:1 or better on interactive surfaces and graph rails at 3:1 or better. Ellipsized labels retain their full accessible names.

## Reusable Components (`gittsu-ui`)

- `ToolbarSection` (full-height two-line header section: icon, muted caption, semibold title, optional dropdown caret, active accent bar, disabled reason exposed to assistive technology)
- `GittsuMark` (layered-vector shuriken brand mark, configurable square size)
- `Icon` (enum of embedded SVG icons; `Icon::element(size, color)` returns a tinted GPUI `svg()`)
- `Button` (Primary, Secondary, Subtle, Danger variants; `compact()` 18px size for hunk headers; `accent_foreground` contrast on primary fills; explicit disabled state with reason; keyboard focus-visible ring)
- `Checkbox` (unchecked / checked / indeterminate via `CheckState::from_counts`; accessible `CheckBox` role; clicks do not reach the parent row)
- `TextInput` (stateful entity: single-line or multi-line, IME support through `EntityInputHandler`, selection, clipboard, placeholder, disabled state; emits `Changed` and `Submit`; bind `text_input::keybindings()`)
- `Dialog` (modal panel over the `overlay` scrim with title, description, body, and action row)
- `Notice` (Info / Success / Error banner with optional expandable detail and dismiss)
- `ProgressBar` (determinate fraction or indeterminate)
- `IconButton` (compact SVG-icon action button with accessible label, focus ring, and disabled state)
- `SegmentedControl` (Changes / History tab switcher with subtle active elevation and count badge)
- `StatusBadge` for compact text labels. File rows use a plus for added or untracked, a minus for deleted, a dot for modified, an arrow for renamed and an alert icon for conflicts.
- `FileRow` (filename prominent, parent directory subtle, 16 px status icons in staged then unstaged order, with a plus for added or untracked files, minus for deletions, dot for edits, right arrow for renames and alert for conflicts, tonal hover/selection)
- `EmptyState` (structured title, description, optional secondary hint)
- `LoadingState` shows the active inspection step on first load, from opening the checkout and starting monitoring through index, branch, status, verification and history. Once verified, Changes can be browsed while History displays its loading state. Keep the previous data visible during refresh.
- `ErrorState` (plain-language error summary, expandable technical details, recovery actions)
- `FieldFrame` (warm-bordered read-only field frame)
- `PullRequestBadge` (compact toolbar pill with the pull request icon, `#number`, a `Draft` marker and a check icon: `circle-check` in `diff_added_foreground` for passed, `circle-alert` in `diff_removed_foreground` for failed, `circle-dashed` in `text_secondary` for running, nothing without checks. The accessible label spells out the state, and both check colors keep 3:1 against the header surfaces)

## Diff Visualization

Unified diff layout designed for long reading sessions:

- File summary header showing relative path, independent staged/unstaged status summary, and muted `+added / -removed` counts.
- Virtualized rows (`uniform_list`) for hunk headers (`@@ -a,b +c,d @@`) and diff lines, indexing hunk offsets once and formatting only visible rows.
- Fixed-width old/new line number gutters, `+`/`-`/` ` change sign column, and content in the single application font (monospaced, so columns align) with horizontal scroll support.
- Dedicated states for binary files, large files, clean changesets, no selection, unavailable real diffs, loading, and errors.
- Syntax highlighting for the selected file's language, detected from its path. Highlighted code uses `text_primary` with `syntax_*` token colors, and the line background and `+`/`-` sigil keep the added or removed meaning. Unknown languages, lines over 4 KiB and diffs whose index is still being prepared fall back to the existing added/removed foreground, so text is never hidden while highlighting loads. Every syntax token keeps at least 4.5:1 contrast against `surface`, `diff_added_background` and `diff_removed_background` in both themes.

## Design Trade-offs

- **One monospaced font instead of a UI + code pair:** Paths, hashes, branch names, and code share one rhythm, and the diff viewer can never drift out of alignment with the UI font. The trade-off is that monospaced labels are wider than a proportional UI font, so the header and sidebar truncate long names with an ellipsis instead of wrapping.
- The application uses installed monospace fonts with a platform fallback. See [performance measurements](PERFORMANCE.md) for results and limits.
- **Single accent family:** The sky-blue accent is used for interactive chrome, and muted sage/ochre/brick strictly for Git semantics. This prevents visual noise while keeping large diffs scannable. The bright `#3BB4DB` fill always carries dark `accent_foreground` text, because white text on it would fall below 3:1 contrast.
- **System appearance through GPUI instead of a platform watcher:** `window.appearance()` and `observe_window_appearance` already report the OS light/dark setting on every platform, so no registry or listener code is needed in `gittsu-platform`.

## History sidebar

History follows the checked-out commit and its ancestors, including merged branches. Switch branches to see commits exclusive to another branch. Keep the first-parent line on the left and join side lanes at their common ancestor. Continue rails to parents outside the 200-commit window through the bottom of the connected graph.

Each 24 px row places the subject beside its own graph, followed by the author when space permits and one reference badge with a count of additional labels. Keep lane centers 11 px apart in both themes. A hollow center marks a merge. Rails meet the node edge directly. Align adjoining segments to the same physical pixel boundary at every display scale.

Compact mode limits the graph to 40% of the sidebar and clips between lanes. A colored lane number beside the graph identifies a node beyond the visible area. Keep this label outside the rails. **Full graph** exposes all lanes with horizontal scrolling. **Compact** restores the default layout. Keep the list usable below the toggle and any incomplete-history notice. Empty, unavailable and partial history have separate presentations.

## Commit inspector

Right-click the commit header for the same actions as its History row, including opening the repository folder. Right-click a changed file or its diff path to copy paths, reveal it or open the current checkout copy. Keep historical file menus read-only. If a file is missing, Reveal opens the closest existing folder inside the checkout.

Keep the subject, message, author, UTC date, commit ID and abbreviated parents above the file list. **Copy SHA** copies the full commit ID. The metadata area scrolls at 144 px so long messages leave the files and diff usable. Show at most four parent IDs and a count for any others.

The summary strip shows the changed path count and line totals. Mark partial previews and first-parent comparisons. Allocate 28% of the detail area to a virtualized file list, bounded to 132–320 px. Each row shows the filename, directory and change icon. Highlight the selection. The adjoining diff header contains its path, additions, deletions and Unified/Split control. History has no staging or discard controls.

## Filters and find

A search field heads the Changes and History lists. Matching ignores case and keeps Git's order. The Changes filter matches the repository-relative path and treats `\` and `/` alike. While it is active the header reads `N of M files shown`, and the checkbox, its label and Discard act on the shown files only. The History filter matches subject, author or a commit ID prefix of at least four hexadecimal characters within the loaded commits. It hides the graph, because lanes cannot be drawn faithfully for a subset, and a note reports `N of M loaded commits`. A selection the filter hides is cleared rather than kept off-screen. An empty result explains itself. Escape clears the field, and a second Escape returns focus to the workspace. Each repository keeps its own filter text for the session.

`Ctrl+F` opens a find bar above the diff rows in Changes and History. Find is literal apart from case. Matches use `find_match` and the current match uses the accent fill, over syntax colors. The bar shows `k of n` (with `+` after 10,000 matches), `Searching…` or `No matches`. Enter, F3 and the down-arrow button move to the next match. Shift+Enter, Shift+F3 and the up-arrow button move back, wrapping at the ends and centering the row in either layout. Escape closes the bar and returns focus to the diff.

## GitHub

GitHub controls appear only when the build or environment provides an OAuth App client ID. While signed out, gittsu makes no GitHub request. The branch menu still offers `Open on GitHub` and `Create Pull Request` for a remote that maps to github.com, because both only open the browser. `Create Pull Request` is disabled with `Publish the branch first` until the branch tracks a remote branch. With an open pull request it becomes `Open Pull Request #n`.

`Sign in to GitHub…` opens a dialog that shows the one-time code in large type with `Copy Code`, `Open GitHub` and `Cancel`. The description names the `repo` scope, says that GitHub grants it write access but gittsu only reads, and that the token is kept in Windows Credential Manager. Polling follows GitHub's interval. Expiry, denial and network failures show a plain message with `Try Again`.

When signed in, the toolbar shows the branch's open pull request as a `PullRequestBadge`. Clicking it opens the pull request. A failed lookup shows a muted `GitHub unavailable` with the reason in its accessible label, and the branch stays usable. A rejected token signs out with the notice `GitHub sign-in expired`. The clone dialog lists the account's repositories (up to 500, most recently updated first) above the URL field, with a filter on name and description. Choosing one fills the URL and destination.

## Split diff

Changes and History share the mode selected in either diff header or with `Ctrl+Shift+D`. Unified is the default. Split aligns paired changes, leaves a blank cell on the shorter side and shows context on both sides. Keep hunk actions on the same hunk in either layout. Show a preparation state until the selected split index is ready.

## Status and graph feedback

Use the bottom bar for branch, tree counts, active progress and recent activity. Show a danger icon and failure text after a failed repository load. The mode switch controls both diff panes. Keep graph rail contrast at least 3 to 1 against normal, hovered and selected row surfaces in both themes. Use geometry and merge rings alongside color.
