//! Pure deterministic commit network graph layout for the History list.
//!
//! Computes swimlane column assignments and row-to-row rail edges in a single
//! `O(N * active_lanes)` pass so GPUI views can render virtualized commit rows
//! with zero per-frame graph computation.

use std::sync::Arc;

use crate::CommitSummary;

/// Active vertical rail continuing straight from the top to the bottom of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphLane {
    /// Zero-based swimlane column index.
    pub lane: usize,
    /// Stable color slot index assigned to this lane.
    pub color_index: usize,
}

/// Directed rail segment connecting two swimlanes within a single commit row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphEdge {
    /// Source swimlane column index.
    pub from_lane: usize,
    /// Destination swimlane column index.
    pub to_lane: usize,
    /// Stable color slot index used to stroke this edge.
    pub color_index: usize,
}

/// Precomputed graph geometry for a single row in [`CommitGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    /// Local width including crossing edges, independent of wider rows elsewhere.
    pub lane_count: usize,
    /// Zero-based swimlane column of this commit's node.
    pub lane: usize,
    /// Stable color slot index for this commit's node and primary rail.
    pub color_index: usize,
    /// Whether this commit has more than one parent.
    pub is_merge: bool,
    /// Whether a rail enters this commit's node straight from above.
    pub has_incoming: bool,
    /// Whether this commit has at least one parent edge leaving downward.
    pub has_outgoing: bool,
    /// Active rails passing straight through this row without touching this commit.
    pub pass_through: Arc<[GraphLane]>,
    /// Converging rails entering from the top edge into `self.lane`.
    pub incoming: Arc<[GraphEdge]>,
    /// Edges leaving `self.lane` downward toward each parent's lane in the next row.
    pub outgoing: Arc<[GraphEdge]>,
}

/// Precomputed commit network graph aligned 1:1 with a [`CommitSummary`] slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGraph {
    rows: Arc<[GraphRow]>,
    max_lanes: usize,
}

impl Default for CommitGraph {
    fn default() -> Self {
        Self::empty()
    }
}

impl CommitGraph {
    /// Returns an empty graph with zero rows and zero lanes.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            rows: Arc::from(Vec::new()),
            max_lanes: 0,
        }
    }

    /// Returns all computed graph rows in the same order as the input commits.
    #[must_use]
    pub fn rows(&self) -> &[GraphRow] {
        &self.rows
    }

    /// Returns the graph row at `index`, if present.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&GraphRow> {
        self.rows.get(index)
    }

    /// Returns the maximum number of concurrent swimlanes across the graph.
    #[must_use]
    pub const fn max_lanes(&self) -> usize {
        self.max_lanes
    }

    /// Returns the number of commit rows in this graph.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns `true` when the graph contains no commit rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[derive(Debug, Clone)]
struct ActiveLane {
    expected_oid: String,
    color_index: usize,
}

fn allocate_lane(active: &mut Vec<Option<ActiveLane>>) -> usize {
    if let Some(slot) = active.iter().position(Option::is_none) {
        slot
    } else {
        active.push(None);
        active.len() - 1
    }
}

fn trim_trailing_empty(active: &mut Vec<Option<ActiveLane>>) {
    while matches!(active.last(), Some(None)) {
        active.pop();
    }
}

fn assign_outgoing_edges(
    active: &mut Vec<Option<ActiveLane>>,
    commit_lane: usize,
    commit_color: usize,
    parents: &[String],
    next_color: &mut usize,
) -> Vec<GraphEdge> {
    let mut outgoing = Vec::with_capacity(parents.len());
    for (parent_index, parent_oid) in parents.iter().enumerate() {
        let existing = active.iter().enumerate().find_map(|(idx, slot)| {
            slot.as_ref()
                .is_some_and(|lane| lane.expected_oid == *parent_oid)
                .then_some((idx, slot.as_ref().map_or(0, |lane| lane.color_index)))
        });

        // Keep the mainline straight when a side branch got to its base first.
        // Both rails then meet at the common ancestor in the leftmost lane.
        if let Some((target_lane, target_color)) = existing
            && (parent_index != 0 || target_lane < commit_lane)
        {
            let edge_color = if parent_index == 0 {
                commit_color
            } else {
                target_color
            };
            outgoing.push(GraphEdge {
                from_lane: commit_lane,
                to_lane: target_lane,
                color_index: edge_color,
            });
        } else if parent_index == 0 {
            active[commit_lane] = Some(ActiveLane {
                expected_oid: parent_oid.clone(),
                color_index: commit_color,
            });
            outgoing.push(GraphEdge {
                from_lane: commit_lane,
                to_lane: commit_lane,
                color_index: commit_color,
            });
        } else {
            let target_lane = allocate_lane(active);
            let branch_color = *next_color;
            *next_color = next_color.wrapping_add(1);
            active[target_lane] = Some(ActiveLane {
                expected_oid: parent_oid.clone(),
                color_index: branch_color,
            });
            outgoing.push(GraphEdge {
                from_lane: commit_lane,
                to_lane: target_lane,
                color_index: branch_color,
            });
        }
    }
    outgoing
}

/// Computes a deterministic [`CommitGraph`] from commits ordered newest-first.
#[must_use]
pub fn build_commit_graph(commits: &[CommitSummary]) -> CommitGraph {
    if commits.is_empty() {
        return CommitGraph::empty();
    }

    let mut active: Vec<Option<ActiveLane>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());
    let mut max_lanes: usize = 1;

    let visible: std::collections::HashSet<_> = commits.iter().map(|c| c.id.as_str()).collect();
    for commit in commits {
        let matching: Vec<usize> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .is_some_and(|lane| lane.expected_oid == commit.id)
                    .then_some(idx)
            })
            .collect();

        let (commit_lane, commit_color, has_incoming, incoming) =
            if let Some(&first_lane) = matching.first() {
                let color = active[first_lane]
                    .as_ref()
                    .map_or(0, |lane| lane.color_index);
                let mut converging = Vec::with_capacity(matching.len().saturating_sub(1));
                for &extra_lane in &matching[1..] {
                    if let Some(taken) = active[extra_lane].take() {
                        converging.push(GraphEdge {
                            from_lane: extra_lane,
                            to_lane: first_lane,
                            color_index: taken.color_index,
                        });
                    }
                }
                (first_lane, color, true, converging)
            } else {
                // Continue off-page parents through the connected history, but
                // do not extend them into a separate tip's history.
                for slot in &mut active {
                    if slot
                        .as_ref()
                        .is_some_and(|lane| !visible.contains(lane.expected_oid.as_str()))
                    {
                        *slot = None;
                    }
                }
                trim_trailing_empty(&mut active);
                let lane = allocate_lane(&mut active);
                let color = next_color;
                next_color = next_color.wrapping_add(1);
                (lane, color, false, Vec::new())
            };

        let pass_through: Vec<GraphLane> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                if idx == commit_lane {
                    return None;
                }
                slot.as_ref().map(|lane| GraphLane {
                    lane: idx,
                    color_index: lane.color_index,
                })
            })
            .collect();

        // Release this commit's slot before assigning outgoing parent lanes.
        active[commit_lane] = None;
        let outgoing = assign_outgoing_edges(
            &mut active,
            commit_lane,
            commit_color,
            &commit.parents,
            &mut next_color,
        );
        // Before trimming, the slots span both entering and departing edges.
        let lane_count = active.len();
        trim_trailing_empty(&mut active);

        max_lanes = max_lanes.max(lane_count);
        rows.push(GraphRow {
            lane_count,
            lane: commit_lane,
            color_index: commit_color,
            is_merge: commit.is_merge(),
            has_incoming,
            has_outgoing: !outgoing.is_empty(),
            pass_through: Arc::from(pass_through),
            incoming: Arc::from(incoming),
            outgoing: Arc::from(outgoing),
        });
    }

    CommitGraph {
        rows: Arc::from(rows),
        max_lanes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileDiff;

    fn make_commit(id: &str, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            id: id.to_owned(),
            short_id: id.chars().take(7).collect(),
            parents: Arc::from(
                parents
                    .iter()
                    .map(|parent| (*parent).to_owned())
                    .collect::<Vec<_>>(),
            ),
            refs: Arc::from(Vec::new()),
            summary: format!("commit {id}"),
            body: None,
            author_name: "Author".to_owned(),
            author_email: "author@example.com".to_owned(),
            timestamp_display: "2026-12-16 00:00 UTC".to_owned(),
            changed_files: Arc::from(Vec::new()),
            diff: FileDiff::Pending,
        }
    }

    #[test]
    fn empty_history_produces_empty_graph() {
        let graph = build_commit_graph(&[]);
        assert!(graph.is_empty());
        assert_eq!(graph.len(), 0);
        assert_eq!(graph.max_lanes(), 0);
    }

    #[test]
    fn missing_parents_do_not_leave_rails_across_unrelated_rows() {
        let graph = build_commit_graph(&[
            make_commit("merge", &["outside", "other"]),
            make_commit("next", &["base"]),
            make_commit("base", &[]),
        ]);
        assert_eq!(graph.rows()[0].lane_count, 2);
        assert_eq!(graph.rows()[1].lane_count, 1);
        assert_eq!(graph.rows()[1].lane, 0);
        assert_eq!(graph.rows()[1].pass_through.len(), 0);
    }

    #[test]
    fn off_page_merge_parent_continues_through_the_connected_page() {
        let graph = build_commit_graph(&[
            make_commit("merge", &["main", "outside"]),
            make_commit("main", &["older"]),
            make_commit("older", &["past-limit"]),
        ]);
        let side = &graph.rows()[0].outgoing[1];
        for row in &graph.rows()[1..] {
            assert!(row.has_incoming);
            assert_eq!(row.pass_through.len(), 1);
            assert_eq!(row.pass_through[0].lane, side.to_lane);
            assert_eq!(row.pass_through[0].color_index, side.color_index);
        }
    }

    #[test]
    fn linear_history_stays_in_single_lane() {
        let commits = vec![
            make_commit("c3", &["c2"]),
            make_commit("c2", &["c1"]),
            make_commit("c1", &[]),
        ];
        let graph = build_commit_graph(&commits);

        assert_eq!(graph.len(), 3);
        assert_eq!(graph.max_lanes(), 1);

        let r0 = &graph.rows()[0];
        assert_eq!(r0.lane, 0);
        assert!(!r0.has_incoming);
        assert!(r0.has_outgoing);
        assert_eq!(
            r0.outgoing.as_ref(),
            [GraphEdge {
                from_lane: 0,
                to_lane: 0,
                color_index: 0,
            }]
        );

        let r1 = &graph.rows()[1];
        assert_eq!(r1.lane, 0);
        assert!(r1.has_incoming);
        assert!(r1.has_outgoing);

        let r2 = &graph.rows()[2];
        assert_eq!(r2.lane, 0);
        assert!(r2.has_incoming);
        assert!(!r2.has_outgoing);
        assert_eq!(r2.outgoing.as_ref(), []);
    }

    #[test]
    fn branch_and_merge_assigns_second_lane_and_rejoins_base() {
        // m (merge) -> parents [a, b]
        // b (feature) -> parent [base]
        // a (main) -> parent [base]
        // base -> root
        let commits = vec![
            make_commit("m", &["a", "b"]),
            make_commit("b", &["base"]),
            make_commit("a", &["base"]),
            make_commit("base", &[]),
        ];
        let graph = build_commit_graph(&commits);

        assert_eq!(graph.max_lanes(), 2);

        let merge = &graph.rows()[0];
        assert!(merge.is_merge);
        assert_eq!(merge.lane, 0);
        assert_eq!(merge.outgoing.len(), 2);
        assert_eq!(merge.outgoing[0].to_lane, 0);
        assert_eq!(merge.outgoing[1].to_lane, 1);

        let feature = &graph.rows()[1];
        assert_eq!(feature.lane, 1);
        assert_eq!(feature.pass_through.len(), 1);
        assert_eq!(feature.pass_through[0].lane, 0);

        let main_commit = &graph.rows()[2];
        assert_eq!(main_commit.lane, 0);
        assert_eq!(main_commit.pass_through.len(), 1);
        assert_eq!(main_commit.pass_through[0].lane, 1);
        assert_eq!(main_commit.outgoing[0].to_lane, 0);

        let base = &graph.rows()[3];
        assert_eq!(base.lane, 0);
        assert_eq!(base.color_index, merge.color_index);
        assert_eq!(base.incoming.len(), 1);
        assert_eq!(base.incoming[0].from_lane, feature.lane);
        assert_eq!(base.incoming[0].to_lane, base.lane);
        assert!(base.has_incoming);
        assert!(!base.has_outgoing);
    }

    #[test]
    fn diverging_branch_tips_converge_onto_shared_ancestor() {
        // Two independent tips (tip_a, tip_b) sharing ancestor `base`.
        let commits = vec![
            make_commit("tip_a", &["base"]),
            make_commit("tip_b", &["base"]),
            make_commit("base", &[]),
        ];
        let graph = build_commit_graph(&commits);

        assert_eq!(graph.max_lanes(), 2);
        assert_eq!(graph.rows()[0].lane, 0);
        assert!(!graph.rows()[0].has_incoming);

        assert_eq!(graph.rows()[1].lane, 1);
        assert!(!graph.rows()[1].has_incoming);
        // tip_b curves directly into lane 0 where `base` is already expected.
        assert_eq!(graph.rows()[1].outgoing[0].from_lane, 1);
        assert_eq!(graph.rows()[1].outgoing[0].to_lane, 0);

        assert_eq!(graph.rows()[2].lane, 0);
        assert!(graph.rows()[2].has_incoming);
    }
}
