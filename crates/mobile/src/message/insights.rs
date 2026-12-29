//! How work moves through a project or all of them, and reports to share.
use domain::{Day, IssueId, ProjectId};
use serde::{Deserialize, Serialize};

use super::{Lasts, Person, ProjectRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightsData {
    pub today: Day,
    /// `None` for all of them.
    pub project: Option<ProjectRef>,
    /// Those it can be about, by name.
    pub projects: Vec<ProjectRef>,
    pub state: Figures,
    /// The first day of each shown week, oldest first.
    pub weeks: Vec<Day>,
    /// The rest is empty until the figures are here.
    pub trends: Vec<Trend>,
    /// Hours, and cost for people who may see money, added up week by week.
    pub burns: Vec<Spending>,
    pub findings: Vec<Finding>,
    /// Percent of the time from start to done spent in progress; the rest was in review.
    pub working: Option<u32>,
    /// How long a task waits before work starts.
    pub waiting: Option<String>,
    pub stays: Vec<LongStay>,
    pub finish: Option<Finish>,
    /// Finished, in progress or review, and to do in each shown week; of one project only.
    pub flow: Vec<[u32; 3]>,
    /// How many tasks one person should have in progress at most.
    pub limit: u32,
    /// Who has work in progress, the busiest first.
    pub people: Vec<Busy>,
    /// How much time was logged in all.
    pub logged: String,
    /// By project, or by person in one; `None` for whoever may not see who logged it.
    pub parts: Option<Vec<TimePart>>,
    /// How each project does in money, for people who may see that.
    pub gains: Vec<ProjectGain>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Figures {
    Loading,
    /// They are for members of the project.
    Hidden,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrendKind {
    Finished,
    TimeToFinish,
    InProgress,
}

/// A measure week by week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trend {
    pub kind: TrendKind,
    pub value: String,
    /// Against the weeks before.
    pub change: Option<String>,
    /// Whether that is good news.
    pub good: bool,
    /// One for each shown week, in tenths; `None` for a week that has none.
    pub values: Vec<Option<i64>>,
    pub shown: Vec<String>,
    /// "Average 3.5" of those weeks.
    pub usual: Option<String>,
}

/// What a project used so far, at the end of each shown week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spending {
    pub money: bool,
    /// Minutes, or minor units.
    pub values: Vec<i64>,
    pub shown: Vec<String>,
    /// What the plan says for each of those weeks; empty without a budget and a target date.
    pub plan: Vec<i64>,
    pub budget: Option<String>,
    /// What the plan says for today.
    pub planned: Option<String>,
    pub target: Option<Day>,
    /// What goes in a week lately.
    pub pace: String,
    pub lasts: Option<Lasts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingKind {
    SlowReviews,
    OverBudget,
    MoreFinished,
    FewerFinished,
}

/// Something worth a look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub title: String,
    pub text: String,
    /// Whose budget it is about, for those it opens for.
    pub project: Option<ProjectRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkStage {
    Doing,
    Review,
    Waiting,
}

/// An open task that is long at its stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LongStay {
    pub stage: WorkStage,
    pub task: IssueId,
    pub key: String,
    pub title: String,
    pub time: String,
}

/// How long the tasks finished in the shown weeks took.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finish {
    /// Half of them took this long or less.
    pub half: String,
    /// And 85 of 100 this.
    pub most: String,
    pub count: u32,
}

/// Someone's work in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Busy {
    pub person: Person,
    pub here: u32,
    /// In every project.
    pub total: u32,
    /// Whether that is as much as one person should have.
    pub full: bool,
}

/// A part of the logged time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimePart {
    pub name: String,
    /// Whose time it is, or of what; neither for the rest.
    pub person: Option<Person>,
    pub project: Option<ProjectRef>,
    pub shown: String,
    pub percent: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGain {
    pub project: ProjectRef,
    pub profit: String,
    pub loss: bool,
    pub margin: Option<i32>,
    pub revenue: String,
    pub cost: String,
    /// What it costs in the end if it goes on like this.
    pub ending: String,
}

/// What a report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ReportOf {
    /// The hours of every project.
    Time,
    /// The money of every project that has some, for people who may see it.
    Profit,
    /// The measures of Insights, week by week.
    Insights {
        #[serde(default)]
        project: Option<ProjectId>,
        weeks: u16,
    },
}

/// A file for a spreadsheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedReport {
    pub name: String,
    pub text: String,
}
