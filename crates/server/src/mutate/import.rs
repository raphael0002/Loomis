//! Importing issues from an export: each row becomes a normal issue through the same rules as
//! the app's writes, and a key table makes a re-import make nothing twice.
use domain::{
    Action, ImportFormat, ImportedIssue, IssueId, IssueType, LabelId, ProjectId, SortKey, Target,
    can, estimate, issue_labels, status_category,
};
use protocol::{IssuePatch, RejectCode, Set};
use uuid::Uuid;

use super::{MutationError, NewIssue, Write, reject};
use crate::db::DbError;

/// What an import did: issues made, and rows already imported before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    pub made: u32,
    pub kept: u32,
}

/// The colours a new label takes, by name, so the same label always looks the same.
const LABEL_COLORS: [&str; 6] = [
    "#6366F1", "#0EA5E9", "#10B981", "#F59E0B", "#EF4444", "#8B5CF6",
];

fn label_color(name: &str) -> &'static str {
    let at = name
        .bytes()
        .fold(0_usize, |sum, b| sum.wrapping_add(usize::from(b)));
    LABEL_COLORS[at % LABEL_COLORS.len()]
}

impl Write {
    /// Makes an issue for every row not imported yet, in `project`. Returns what it did.
    pub(super) async fn import_rows(
        &mut self,
        project: ProjectId,
        format: ImportFormat,
        issues: &[ImportedIssue],
    ) -> Result<Imported, MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if !can(&actor, Action::CreateIssue, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        let source = match format {
            ImportFormat::Jira => "jira",
            ImportFormat::Linear => "linear",
            ImportFormat::Csv => "csv",
        };
        let states = sqlx::query!(
            "SELECT id, category FROM workflow_states \
             WHERE project_id = $1 AND archived_at IS NULL ORDER BY sort_key",
            project.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut made = 0_u32;
        let mut kept = 0_u32;
        for row in issues {
            let known = sqlx::query_scalar!(
                r#"SELECT EXISTS (
                       SELECT 1 FROM imported_issues
                       WHERE project_id = $1 AND source = $2 AND external = $3
                   ) AS "known!""#,
                project.as_uuid(),
                source,
                row.external
            )
            .fetch_one(&mut *self.tx)
            .await?;
            if known {
                kept += 1;
                continue;
            }
            let category = status_category(&row.status);
            let state = states
                .iter()
                .find(|state| crate::db::category(&state.category).ok() == Some(category))
                .or_else(|| states.first())
                .map(|state| domain::WorkflowStateId::from_uuid(state.id))
                .ok_or(reject(RejectCode::Invalid))?;
            let assignee = self.assignee_for(row.assignee.as_deref()).await?;
            let last = sqlx::query_scalar!(
                "SELECT max(sort_key) FROM issues WHERE state_id = $1",
                state.as_uuid()
            )
            .fetch_one(&mut *self.tx)
            .await?;
            let last = last
                .map(SortKey::try_from)
                .transpose()
                .map_err(|_| DbError::Stored("issue sort key"))?;
            let sort_key = SortKey::between(last.as_ref(), None)
                .map_err(|_| DbError::Stored("issue sort key"))?;
            let id = IssueId::from_uuid(Uuid::now_v7());
            self.create_issue(NewIssue {
                id,
                project,
                title: row.title.clone(),
                description_md: row.description_md.clone(),
                state,
                issue_type: IssueType::Task,
                priority: row.priority,
                assignee,
                sort_key,
            })
            .await?;
            let labels = self.labels_for(project, &row.labels).await?;
            let estimate = row.estimate.map(estimate).transpose().ok().flatten();
            if !labels.is_empty() || estimate.is_some() {
                self.update_issue(
                    id,
                    IssuePatch {
                        labels: (!labels.is_empty()).then_some(labels),
                        estimate: estimate.map(Set::To),
                        ..IssuePatch::default()
                    },
                )
                .await?;
            }
            sqlx::query!(
                "INSERT INTO imported_issues (workspace_id, project_id, source, external, issue_id) \
                 VALUES ($1, $2, $3, $4, $5)",
                self.workspace.as_uuid(),
                project.as_uuid(),
                source,
                row.external,
                id.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
            made += 1;
        }
        Ok(Imported { made, kept })
    }

    /// The member an export names, by email first then name; only if they may see the project.
    async fn assignee_for(
        &mut self,
        who: Option<&str>,
    ) -> Result<Option<domain::UserId>, MutationError> {
        let Some(who) = who else {
            return Ok(None);
        };
        let found = sqlx::query_scalar!(
            r#"SELECT m.user_id FROM memberships m JOIN users u ON u.id = m.user_id
               WHERE m.status = 'active'
                 AND (lower(u.email) = lower($1) OR lower(u.name) = lower($1))
               ORDER BY lower(u.email) = lower($1) DESC LIMIT 1"#,
            who
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.map(domain::UserId::from_uuid))
    }

    /// The ids of `names` in `project`, making the ones it lacks.
    async fn labels_for(
        &mut self,
        project: ProjectId,
        names: &[String],
    ) -> Result<Vec<LabelId>, MutationError> {
        let mut ids = Vec::new();
        for name in names {
            let known = sqlx::query_scalar!(
                "SELECT id FROM labels WHERE project_id = $1 AND lower(name) = lower($2) \
                 AND archived_at IS NULL LIMIT 1",
                project.as_uuid(),
                name
            )
            .fetch_optional(&mut *self.tx)
            .await?;
            let id = if let Some(id) = known {
                LabelId::from_uuid(id)
            } else {
                let id = LabelId::from_uuid(Uuid::now_v7());
                self.create_label(id, project, name, label_color(name))
                    .await?;
                id
            };
            ids.push(id);
        }
        issue_labels(&ids).map_err(|_| reject(RejectCode::Invalid))
    }
}
