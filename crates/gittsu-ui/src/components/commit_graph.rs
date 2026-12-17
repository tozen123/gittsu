//! GPU-rendered swimlane cell for the virtualized commit history network graph.

use gpui::{
    Bounds, Hsla, IntoElement, PathBuilder, Pixels, Point, Window, canvas, fill, point, prelude::*,
    px, size,
};

use crate::theme::{ControlMetrics, Theme};

/// Horizontal spacing between adjacent graph swimlanes in logical pixels.
pub const GRAPH_LANE_WIDTH: f32 = 11.0;
/// Left and right horizontal inset inside the graph column.
pub const GRAPH_PADDING_X: f32 = 6.0;

const RAIL_STROKE_WIDTH: f32 = 1.5;
const NODE_RADIUS: f32 = 3.75;
const MERGE_NODE_RADIUS: f32 = 4.25;

/// Active vertical rail continuing straight through a commit row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphCellLane {
    /// Zero-based swimlane column index.
    pub lane: usize,
    /// Color index mapped modulo `ThemeColors::graph_lanes.len()`.
    pub color_index: usize,
}

/// Directed edge entering or leaving a commit node within a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphCellEdge {
    /// Source swimlane column index.
    pub from_lane: usize,
    /// Destination swimlane column index.
    pub to_lane: usize,
    /// Color index mapped modulo `ThemeColors::graph_lanes.len()`.
    pub color_index: usize,
}

/// Geometry borrowed at paint time from a shared row. No per-frame path buffers.
pub trait GraphCellPaths: 'static {
    /// Vertical rails that bypass this node.
    fn rails(&self) -> impl Iterator<Item = GraphCellLane>;
    /// Rail segments arriving at this node.
    fn incoming(&self) -> impl Iterator<Item = GraphCellEdge>;
    /// Rail segments leaving this node.
    fn outgoing(&self) -> impl Iterator<Item = GraphCellEdge>;
}

/// Presentation data for a single commit row's network graph cell.
pub struct CommitGraphCell {
    lane: usize,
    color_index: usize,
    is_merge: bool,
    is_selected: bool,
    has_incoming: bool,
    max_lanes: usize,
    theme: Theme,
}

impl CommitGraphCell {
    /// Creates a new graph cell for one virtualized commit row.
    #[must_use]
    pub const fn new(
        lane: usize,
        color_index: usize,
        is_merge: bool,
        is_selected: bool,
        has_incoming: bool,
        max_lanes: usize,
        theme: Theme,
    ) -> Self {
        Self {
            lane,
            color_index,
            is_merge,
            is_selected,
            has_incoming,
            max_lanes,
            theme,
        }
    }

    /// Computes the logical pixel width of the graph column for `max_lanes`.
    #[must_use]
    pub fn column_width(max_lanes: usize) -> f32 {
        let lanes = f32::from(u16::try_from(max_lanes.max(1)).unwrap_or(u16::MAX));
        GRAPH_PADDING_X.mul_add(2.0, lanes * GRAPH_LANE_WIDTH)
    }
}

fn lane_x(origin_x: Pixels, lane: usize) -> Pixels {
    let lane_f32 = f32::from(u16::try_from(lane).unwrap_or(u16::MAX));
    origin_x + px(GRAPH_PADDING_X + (lane_f32 + 0.5) * GRAPH_LANE_WIDTH)
}

const fn lane_color(theme: &Theme, color_index: usize) -> Hsla {
    let palette = &theme.colors.graph_lanes;
    palette[color_index % palette.len()]
}

// Adjacent canvases must agree on a physical pixel boundary even during scrolling.
fn snap(value: Pixels, scale: f32) -> Pixels {
    (value * scale).round() / scale
}

fn rail_bounds(from: Point<Pixels>, to: Point<Pixels>, scale: f32) -> Bounds<Pixels> {
    let half = px(RAIL_STROKE_WIDTH * 0.5);
    let left = snap(from.x - half, scale);
    let right = snap(from.x + half, scale);
    let top = snap(from.y, scale);
    Bounds::new(
        point(left, top),
        size(right - left, snap(to.y, scale) - top),
    )
}

fn stroke_line(from: Point<Pixels>, to: Point<Pixels>, color: Hsla, window: &mut Window) {
    window.paint_quad(fill(rail_bounds(from, to, window.scale_factor()), color));
}

fn stroke_curve(from: Point<Pixels>, to: Point<Pixels>, color: Hsla, window: &mut Window) {
    // Finish bends with a straight section shared with the adjoining rail.
    let inset = px(2.);
    stroke_line(from, point(from.x, from.y + inset), color, window);
    stroke_line(point(to.x, to.y - inset), to, color, window);
    let from = point(from.x, from.y + inset * 0.5);
    let to = point(to.x, to.y - inset * 0.5);
    let mid_y = (from.y + to.y) * 0.5;
    let mut builder = PathBuilder::stroke(px(RAIL_STROKE_WIDTH));
    builder.move_to(from);
    builder.cubic_bezier_to(to, point(from.x, mid_y), point(to.x, mid_y));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_circle(center: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let r = px(radius);
    let bounds = Bounds::new(
        point(center.x - r, center.y - r),
        size(px(radius * 2.0), px(radius * 2.0)),
    );
    window.paint_quad(fill(bounds, color).corner_radii(r));
}

impl CommitGraphCell {
    /// Build a canvas that reads shared geometry only when its row is visible.
    pub fn with_paths(self, paths: impl GraphCellPaths) -> impl IntoElement {
        let width = Self::column_width(self.max_lanes);
        let theme = self.theme;
        let row_bg = if self.is_selected {
            theme.colors.surface_selected
        } else {
            theme.colors.surface
        };

        canvas(
            |_bounds, _window, _cx| (),
            move |bounds, (), window, _cx| {
                let top = bounds.origin.y;
                let bottom = bounds.origin.y + bounds.size.height;
                let center_y = bounds.origin.y + bounds.size.height * 0.5;
                let node_x = lane_x(bounds.origin.x, self.lane);

                for rail in paths.rails() {
                    let x = lane_x(bounds.origin.x, rail.lane);
                    let color = lane_color(&theme, rail.color_index);
                    stroke_line(point(x, top), point(x, bottom), color, window);
                }

                if self.has_incoming {
                    let color = lane_color(&theme, self.color_index);
                    stroke_line(point(node_x, top), point(node_x, center_y), color, window);
                }

                for edge in paths.incoming() {
                    let from_x = lane_x(bounds.origin.x, edge.from_lane);
                    let to_x = lane_x(bounds.origin.x, edge.to_lane);
                    let color = lane_color(&theme, edge.color_index);
                    if edge.from_lane == edge.to_lane {
                        stroke_line(point(from_x, top), point(to_x, center_y), color, window);
                    } else {
                        stroke_curve(point(from_x, top), point(to_x, center_y), color, window);
                    }
                }

                for edge in paths.outgoing() {
                    let from_x = lane_x(bounds.origin.x, edge.from_lane);
                    let to_x = lane_x(bounds.origin.x, edge.to_lane);
                    let color = lane_color(&theme, edge.color_index);
                    if edge.from_lane == edge.to_lane {
                        stroke_line(point(from_x, center_y), point(to_x, bottom), color, window);
                    } else {
                        stroke_curve(point(from_x, center_y), point(to_x, bottom), color, window);
                    }
                }

                let node_center = point(node_x, center_y);
                let node_color = lane_color(&theme, self.color_index);
                let radius = if self.is_merge {
                    MERGE_NODE_RADIUS
                } else {
                    NODE_RADIUS
                };

                paint_circle(node_center, radius, node_color, window);
                if self.is_merge {
                    paint_circle(node_center, (radius - 1.75).max(1.5), row_bg, window);
                }
            },
        )
        .flex_shrink_0()
        .w(px(width))
        .h(px(ControlMetrics::COMMIT_ROW_HEIGHT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjoining_rails_share_a_pixel_boundary_at_fractional_scroll_offsets() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let at = |y| point(lane_x(px(0.25), 3), px(y));
            let upper = rail_bounds(at(-12.3), at(11.7), scale);
            let lower = rail_bounds(at(11.7), at(35.7), scale);
            assert_eq!(upper.origin.x, lower.origin.x);
            assert!(upper.size.width * scale >= px(0.99));
            assert!((upper.bottom() - lower.origin.y).abs() < px(0.001));
        }
    }

    #[test]
    fn wide_graph_keeps_distinct_rails_inside_the_column() {
        for i in 1..12 {
            assert!(lane_x(px(0.), i) > lane_x(px(0.), i - 1));
            assert!(lane_x(px(0.), i) < px(CommitGraphCell::column_width(12)));
        }
    }
}
