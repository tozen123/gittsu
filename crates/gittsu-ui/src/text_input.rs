//! Single- and multi-line plain-text input entity built on GPUI's platform input handler.
//!
//! GPUI 0.3 ships no text field, so this follows the structure of GPUI's `input.rs`
//! example: the entity owns the text and selection, implements [`EntityInputHandler`]
//! (so typing, IME composition, and the emoji palette go through the OS), and a custom
//! element shapes and paints the visible lines. Multi-line inputs do not wrap; they
//! scroll vertically and horizontally to keep the cursor visible.
//!
//! Editing keys are bound in the [`CONTEXT`] key context; anything else (Tab, Escape,
//! Ctrl+Enter) bubbles to the surrounding view.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, Window, actions, div, fill, point,
    prelude::*, px, relative, size,
};

use crate::theme::{ControlMetrics, Spacing, Theme};

actions!(
    text_input,
    [
        /// Delete the selection or the character before the cursor.
        Backspace,
        /// Delete the selection or the character after the cursor.
        Delete,
        /// Move the cursor one character left.
        Left,
        /// Move the cursor one character right.
        Right,
        /// Move the cursor one line up.
        Up,
        /// Move the cursor one line down.
        Down,
        /// Extend the selection one character left.
        SelectLeft,
        /// Extend the selection one character right.
        SelectRight,
        /// Extend the selection one line up.
        SelectUp,
        /// Extend the selection one line down.
        SelectDown,
        /// Select all text.
        SelectAll,
        /// Move to the start of the line.
        Home,
        /// Move to the end of the line.
        End,
        /// Paste clipboard text.
        Paste,
        /// Cut the selection to the clipboard.
        Cut,
        /// Copy the selection to the clipboard.
        Copy,
        /// Insert a line break (multi-line) or submit (single-line).
        Enter,
    ]
);

/// Key context active while a text input has focus.
pub const CONTEXT: &str = "TextInput";

/// Horizontal padding inside the field frame.
const FIELD_PADDING_X: f32 = Spacing::SM;
/// Vertical padding inside the field frame.
const FIELD_PADDING_Y: f32 = Spacing::XS;
/// Width of the caret.
const CURSOR_WIDTH: f32 = 2.0;
/// Extra highlight drawn past a line end when the selection includes its line break.
const NEWLINE_SELECTION_WIDTH: f32 = 6.0;

/// Returns the editing keybindings for [`CONTEXT`].
#[must_use]
pub fn keybindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    let (select_all, paste, cut, copy) = ("cmd-a", "cmd-v", "cmd-x", "cmd-c");
    #[cfg(not(target_os = "macos"))]
    let (select_all, paste, cut, copy) = ("ctrl-a", "ctrl-v", "ctrl-x", "ctrl-c");
    let context = Some(CONTEXT);
    vec![
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new(select_all, SelectAll, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new(paste, Paste, context),
        KeyBinding::new(cut, Cut, context),
        KeyBinding::new(copy, Copy, context),
        KeyBinding::new("enter", Enter, context),
    ]
}

/// Events emitted by [`TextInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextInputEvent {
    /// The text changed through user editing.
    Changed,
    /// Enter was pressed in a single-line input.
    Submit,
}

/// Cached geometry from the last paint, used for hit-testing and IME placement.
struct PaintedLayout {
    /// Shaped lines with the byte offset where each starts.
    lines: Vec<(usize, ShapedLine)>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
}

/// An editable plain-text field.
pub struct TextInput {
    focus_handle: FocusHandle,
    content: String,
    revision: u64,
    placeholder: SharedString,
    theme: Theme,
    /// Visible rows; more than one makes the input multi-line.
    rows: usize,
    disabled: bool,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    scroll_top: usize,
    scroll_x: Pixels,
    layout: Option<PaintedLayout>,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    /// Creates an empty single-line input.
    #[must_use]
    pub fn new(theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            revision: 0,
            placeholder: SharedString::default(),
            theme,
            rows: 1,
            disabled: false,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            is_selecting: false,
            scroll_top: 0,
            scroll_x: px(0.0),
            layout: None,
        }
    }

    /// Makes the input multi-line, showing `rows` (at least two) lines.
    #[must_use]
    pub fn multiline(mut self, rows: usize) -> Self {
        self.rows = rows.max(2);
        self
    }

    /// Returns `true` for multi-line inputs.
    #[must_use]
    pub const fn is_multiline(&self) -> bool {
        self.rows > 1
    }

    /// Sets the placeholder shown while empty.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.content
    }

    /// Revision of this input, including programmatic replacements.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces the text (no [`TextInputEvent::Changed`] is emitted) and moves the
    /// cursor to the end.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.revision = self.revision.wrapping_add(1);
        self.content = self.sanitize(&text.into());
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    /// Updates the theme used to paint the field.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            cx.notify();
        }
    }

    /// Appearance the field is painted with.
    #[must_use]
    pub const fn theme_mode(&self) -> crate::ThemeMode {
        self.theme.mode
    }

    /// Enables or disables editing.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    /// Returns `true` while editing is disabled.
    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        self.disabled
    }

    fn sanitize(&self, text: &str) -> String {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.is_multiline() {
            normalized
        } else {
            normalized.replace('\n', " ")
        }
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        use unicode_segmentation::UnicodeSegmentation;
        self.content[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    fn next_boundary(&self, offset: usize) -> usize {
        use unicode_segmentation::UnicodeSegmentation;
        self.content[offset..]
            .graphemes(true)
            .next()
            .map_or(self.content.len(), |g| offset + g.len())
    }

    /// Byte range of the line containing `offset` (without its line break).
    fn line_range_at(&self, offset: usize) -> Range<usize> {
        let start = self.content[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = self.content[offset..]
            .find('\n')
            .map_or(self.content.len(), |i| offset + i);
        start..end
    }

    /// Offset on the neighbouring line (`delta` = ±1) closest to the cursor's column.
    fn vertical_target(&self, delta: isize) -> usize {
        let cursor = self.cursor_offset();
        let current = self.line_range_at(cursor);
        let target_line = if delta < 0 {
            if current.start == 0 {
                return 0;
            }
            self.line_range_at(current.start - 1)
        } else {
            if current.end >= self.content.len() {
                return self.content.len();
            }
            self.line_range_at(current.end + 1)
        };
        let shaped = |range: &Range<usize>| {
            self.layout.as_ref().and_then(|layout| {
                layout
                    .lines
                    .iter()
                    .find(|(start, _)| *start == range.start)
                    .map(|(_, line)| line)
            })
        };
        if let (Some(from), Some(to)) = (shaped(&current), shaped(&target_line)) {
            let x = from.x_for_index(cursor - current.start);
            return target_line.start + to.closest_index_for_x(x).min(target_line.len());
        }
        let column = self.content[current.start..cursor].chars().count();
        let mut offset = target_line.start;
        for c in self.content[target_line.clone()].chars().take(column) {
            offset += c.len_utf8();
        }
        offset
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.vertical_target(-1), window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.vertical_target(1), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical_target(-1), window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical_target(1), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_range_at(self.cursor_offset()).start, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_range_at(self.cursor_offset()).end, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let previous = self.previous_boundary(self.cursor_offset());
            if previous == self.cursor_offset() {
                return;
            }
            self.select_to(previous, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if next == self.cursor_offset() {
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_multiline() {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            cx.emit(TextInputEvent::Submit);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_owned(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_owned(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;
        let index = self.index_for_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else {
            self.move_to(index, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_position(event.position), window, cx);
        }
    }

    fn index_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = self.layout.as_ref() else {
            return self.content.len();
        };
        if self.content.is_empty() || layout.lines.is_empty() {
            return 0;
        }
        let rows = self.rows.max(1);
        let visible_row = (0..rows)
            .find(|row| {
                position.y < layout.bounds.top() + layout.line_height * visible_row_f32(row + 1)
            })
            .unwrap_or(rows - 1);
        let line_index = (self.scroll_top + visible_row).min(layout.lines.len() - 1);
        let (start, line) = &layout.lines[line_index];
        let x = position.x - layout.bounds.left() + self.scroll_x;
        start + line.closest_index_for_x(x)
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for c in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += c.len_utf16();
            utf8_offset += c.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for c in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += c.len_utf8();
            utf16_offset += c.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn replace_range(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.disabled {
            return None;
        }
        let new_text = self.sanitize(new_text);
        let start = range.start.min(self.content.len());
        let end = range.end.clamp(start, self.content.len());
        self.revision = self.revision.wrapping_add(1);
        self.content.replace_range(start..end, &new_text);
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Changed);
        cx.notify();
        Some(start + new_text.len())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        if let Some(cursor) = self.replace_range(range, new_text, window, cx) {
            self.selected_range = cursor..cursor;
            self.selection_reversed = false;
            self.marked_range = None;
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let Some(end) = self.replace_range(range.clone(), new_text, window, cx) else {
            return;
        };
        self.marked_range = (end > range.start).then_some(range.start..end);
        let start_utf16 = self.offset_to_utf16(range.start);
        let inserted_utf16 = self.offset_to_utf16(end) - start_utf16;
        self.selected_range = new_selected_range_utf16.map_or(end..end, |selected| {
            self.range_from_utf16(
                &(start_utf16 + selected.start.min(inserted_utf16)
                    ..start_utf16 + selected.end.min(inserted_utf16)),
            )
        });
        self.selection_reversed = false;
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let layout = self.layout.as_ref()?;
        let line_index = layout
            .lines
            .iter()
            .rposition(|(start, _)| *start <= range.start)?;
        let (start, line) = &layout.lines[line_index];
        let visible_row = line_index.checked_sub(self.scroll_top)?;
        let top = layout.bounds.top() + layout.line_height * visible_row_f32(visible_row);
        let left = layout.bounds.left() - self.scroll_x;
        let end_column = range.end.saturating_sub(*start).min(line.text.len());
        Some(Bounds::from_corners(
            point(left + line.x_for_index(range.start - start), top),
            point(
                left + line.x_for_index(end_column),
                top + layout.line_height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.layout.as_ref()?;
        Some(self.offset_to_utf16(self.index_for_position(point)))
    }
}

/// Converts a visible row index to a multiplier for line-height arithmetic.
fn visible_row_f32(row: usize) -> f32 {
    f32::from(u16::try_from(row).unwrap_or(u16::MAX))
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;
        let focused = self.focus_handle.is_focused(window);
        let line_height = self.theme.typography.body + 5.0;
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(if self.disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::enter))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .px(px(FIELD_PADDING_X))
            .py(px(FIELD_PADDING_Y))
            .rounded(px(ControlMetrics::RADIUS_SM))
            .border_1()
            .border_color(
                colors
                    .border
                    .blend(colors.focus_ring.opacity(crate::motion::value(
                        window,
                        cx,
                        "input-ring",
                        f32::from(focused),
                        crate::motion::SNAPPY,
                    ))),
            )
            .bg(colors.background)
            .text_size(px(self.theme.typography.body))
            .line_height(px(line_height))
            .text_color(colors.text_primary)
            .child(TextElement {
                input: cx.entity(),
                rows: self.rows,
            })
    }
}

/// Paints the visible lines, selection, and caret of a [`TextInput`].
struct TextElement {
    input: Entity<TextInput>,
    rows: usize,
}

struct Prepainted {
    lines: Vec<(usize, ShapedLine)>,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll_top: usize,
    scroll_x: Pixels,
    line_height: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * visible_row_f32(self.rows)).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let colors = input.theme.colors;
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let showing_placeholder = input.content.is_empty();

        let mut lines = Vec::new();
        if showing_placeholder {
            let text = input.placeholder.clone();
            let run = text_run(text.len(), &style, colors.text_muted);
            lines.push((
                0,
                window
                    .text_system()
                    .shape_line(text, font_size, &[run], None),
            ));
        } else {
            let mut start = 0;
            for segment in input.content.split('\n') {
                let text = SharedString::from(segment.to_owned());
                let run = text_run(text.len(), &style, colors.text_primary);
                lines.push((
                    start,
                    window
                        .text_system()
                        .shape_line(text, font_size, &[run], None),
                ));
                start += segment.len() + 1;
            }
        }

        // Keep the caret visible: scroll whole lines vertically, pixels horizontally.
        let cursor = input.cursor_offset();
        let cursor_line = lines
            .iter()
            .rposition(|(start, _)| *start <= cursor)
            .unwrap_or(0);
        let rows = self.rows.max(1);
        let mut scroll_top = input.scroll_top.min(lines.len().saturating_sub(rows));
        if cursor_line < scroll_top {
            scroll_top = cursor_line;
        } else if cursor_line >= scroll_top + rows {
            scroll_top = cursor_line + 1 - rows;
        }
        let cursor_x = if showing_placeholder {
            px(0.0)
        } else {
            lines
                .get(cursor_line)
                .map_or(px(0.0), |(start, line)| line.x_for_index(cursor - start))
        };
        let mut scroll_x = input.scroll_x;
        let visible_width = bounds.size.width - px(CURSOR_WIDTH);
        if cursor_x - scroll_x > visible_width {
            scroll_x = cursor_x - visible_width;
        } else if cursor_x < scroll_x {
            scroll_x = cursor_x;
        }

        let origin_x = bounds.left() - scroll_x;
        let row_top = |row: usize| bounds.top() + line_height * visible_row_f32(row);

        let mut selection = Vec::new();
        let selected = input.selected_range.clone();
        if !selected.is_empty() && !showing_placeholder {
            for (index, (start, line)) in lines.iter().enumerate().skip(scroll_top).take(rows) {
                let end = start + line.text.len();
                if selected.end < *start || selected.start > end {
                    continue;
                }
                let from = selected.start.max(*start) - start;
                let to = selected.end.min(end) - start;
                let mut right = origin_x + line.x_for_index(to);
                if selected.end > end {
                    right += px(NEWLINE_SELECTION_WIDTH);
                }
                let top = row_top(index - scroll_top);
                selection.push(fill(
                    Bounds::from_corners(
                        point(origin_x + line.x_for_index(from), top),
                        point(right, top + line_height),
                    ),
                    colors.selection,
                ));
            }
        }
        let cursor_quad = (selected.is_empty() && !input.disabled).then(|| {
            fill(
                Bounds::new(
                    point(origin_x + cursor_x, row_top(cursor_line - scroll_top)),
                    size(px(CURSOR_WIDTH), line_height),
                ),
                colors.accent,
            )
        });

        Prepainted {
            lines,
            selection,
            cursor: cursor_quad,
            scroll_top,
            scroll_x,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, disabled, empty) = {
            let input = self.input.read(cx);
            (
                input.focus_handle.clone(),
                input.disabled,
                input.content.is_empty(),
            )
        };
        if !disabled {
            window.handle_input(
                &focus_handle,
                ElementInputHandler::new(bounds, self.input.clone()),
                cx,
            );
        }
        let rows = self.rows.max(1);
        let line_height = prepaint.line_height;
        let scroll_top = prepaint.scroll_top;
        let origin_x = bounds.left() - prepaint.scroll_x;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepaint.selection.drain(..) {
                window.paint_quad(quad);
            }
            for (row, (_, line)) in prepaint
                .lines
                .iter()
                .skip(scroll_top)
                .take(rows)
                .enumerate()
            {
                let origin = point(origin_x, bounds.top() + line_height * visible_row_f32(row));
                // Painting fails only when the glyph atlas cannot grow; the next frame
                // retries, so there is nothing to recover here.
                let _ = line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx);
            }
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });

        let lines = if empty {
            Vec::new()
        } else {
            std::mem::take(&mut prepaint.lines)
        };
        let scroll_x = prepaint.scroll_x;
        self.input.update(cx, |input, _cx| {
            input.scroll_top = scroll_top;
            input.scroll_x = scroll_x;
            input.layout = Some(PaintedLayout {
                lines,
                bounds,
                line_height,
            });
        });
    }
}

fn text_run(len: usize, style: &gpui::TextStyle, color: gpui::Hsla) -> TextRun {
    TextRun {
        len,
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn composing_utf16_and_editing_graphemes(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| TextInput::new(Theme::dark(), cx).multiline(3));
        cx.update(|window, cx| {
            view.update(cx, |input, cx| {
                input.replace_text_in_range(None, "😀\n", window, cx);
                input.replace_and_mark_text_in_range(Some(3..3), "仮", Some(0..1), window, cx);
                assert_eq!(input.range_to_utf16(&input.selected_range), 3..4);
                input.replace_text_in_range(None, "日", window, cx);
                assert_eq!(input.text(), "😀\n日");
                assert!(input.marked_range.is_none());
                input.select_all(&SelectAll, window, cx);
                input.cut(&Cut, window, cx);
                assert_eq!(input.text(), "");
                input.paste(&Paste, window, cx);
                assert_eq!(input.text(), "😀\n日");
                let revision = input.revision();
                input.replace_text_in_range(None, "e\u{301}👩‍💻", window, cx);
                input.backspace(&Backspace, window, cx);
                assert_eq!(input.text(), "😀\n日e\u{301}");
                input.left(&Left, window, cx);
                input.delete(&Delete, window, cx);
                assert_eq!(input.text(), "😀\n日");
                assert!(input.revision() > revision);
            });
        });
    }
}
