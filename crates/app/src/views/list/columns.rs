//! The table's columns that come and go: the project where a page shows several, the milestone and
//! the release once a project has any, and the description where there is room for it.
use std::collections::HashMap;

use domain::{MilestoneId, MilestoneKind, ProjectId};
use gpui_kit::{SharedString, Styled, relative};

/// The table's narrowest with every fixed column and a description; a narrower page scrolls it
/// sideways (`Main.dc.html:157`).
const MIN: f32 = 1040.;
/// The fixed columns' width, and the least a task's title gets beside them without a description.
const FIXED: f32 = 564.;
const TITLE: f32 = 280.;
/// The page's edges beside the table, and the least a description is worth showing at.
const EDGES: f32 = 58.;
const DESCRIPTION: f32 = 160.;

#[derive(Clone, Copy)]
pub(super) struct Columns {
    pub(super) project: bool,
    /// Milestone, and Release.
    pub(super) planned: [bool; 2],
    pub(super) description: bool,
}

impl Columns {
    /// For a page `width` wide. `planned` says whether the project has milestones, and releases.
    pub(super) fn new(project: bool, planned: [bool; 2], width: f32) -> Self {
        let mut columns = Self {
            project,
            planned,
            description: true,
        };
        if planned.contains(&true) {
            let extra: f32 = columns.extra().map(|(_, width)| width).sum();
            let title = width * columns.share();
            columns.description = width >= EDGES + FIXED + extra + title + DESCRIPTION;
        }
        columns
    }

    /// The columns after the status: name and width.
    pub(super) fn extra(self) -> impl Iterator<Item = (&'static str, f32)> {
        let [milestone, release] = self.planned;
        [
            (self.project, "Project", 136.),
            (milestone, "Milestone", 144.),
            (release, "Release", 108.),
        ]
        .into_iter()
        .filter_map(|(shows, name, width)| shows.then_some((name, width)))
    }

    /// The table's narrowest.
    pub(super) fn min(self) -> f32 {
        let extra: f32 = self.extra().map(|(_, width)| width).sum();
        match (self.description, self.project) {
            (true, false) => MIN + extra,
            (true, true) => MIN + 40.,
            (false, _) => FIXED + extra + TITLE,
        }
    }

    /// The Task column's share of the table; the columns after it take some of it.
    fn share(self) -> f32 {
        if self.extra().next().is_some() {
            0.26
        } else {
            0.3
        }
    }

    /// The Task column's cell: its share, or all that is left without a description.
    pub(super) fn task<T: Styled>(self, cell: T) -> T {
        if self.description {
            cell.w(relative(self.share())).flex_none()
        } else {
            cell.flex_1()
        }
    }
}

/// The names of the live milestones or releases, of one project or of all.
pub(in crate::views) fn plan_names(
    model: &client::Model,
    project: Option<ProjectId>,
    kind: MilestoneKind,
) -> HashMap<MilestoneId, SharedString> {
    let projects = model.projects().map(|row| row.id);
    projects
        .filter(|id| project.is_none_or(|project| project == *id))
        .flat_map(|id| model.planned(id, kind))
        .map(|row| (row.id, row.name.clone().into()))
        .collect()
}
