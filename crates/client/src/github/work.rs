//! The branches and pull requests of one repo on GitHub, for linking them to a task, and making a
//! branch for one.
use reqwest::{RequestBuilder, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use super::{GitHub, GitHubError, ok};

/// A pull request as GitHub lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubPull {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub draft: bool,
    /// "open" or "closed"; a merged one is closed too.
    state: String,
    #[serde(default)]
    merged_at: Option<String>,
}

impl GitHubPull {
    pub const fn merged(&self) -> bool {
        self.merged_at.is_some()
    }

    pub fn closed(&self) -> bool {
        self.state == "closed"
    }
}

#[derive(Deserialize)]
struct Branch {
    name: String,
}

#[derive(Deserialize)]
struct Repo {
    default_branch: String,
}

#[derive(Deserialize)]
struct Ref {
    object: Object,
}

#[derive(Deserialize)]
struct Object {
    sha: String,
}

impl GitHub {
    /// The 100 pull requests of `full_name` ("owner/name") that changed last, open or not.
    pub async fn pulls(
        &self,
        token: &str,
        full_name: &str,
    ) -> Result<Vec<GitHubPull>, GitHubError> {
        let path = "pulls?state=all&sort=updated&direction=desc&per_page=100";
        self.read(token, full_name, path).await
    }

    pub async fn pull(
        &self,
        token: &str,
        full_name: &str,
        number: u64,
    ) -> Result<GitHubPull, GitHubError> {
        self.read(token, full_name, &format!("pulls/{number}"))
            .await
    }

    /// The names of up to 100 branches of `full_name`.
    pub async fn branches(&self, token: &str, full_name: &str) -> Result<Vec<String>, GitHubError> {
        let path = "branches?per_page=100";
        let found: Vec<Branch> = self.read(token, full_name, path).await?;
        Ok(found.into_iter().map(|branch| branch.name).collect())
    }

    /// Makes the branch `name` at the tip of the repo's default branch; false when the repo has
    /// one of that name already.
    pub async fn make_branch(
        &self,
        token: &str,
        full_name: &str,
        name: &str,
    ) -> Result<bool, GitHubError> {
        let repo: Repo = self.read(token, full_name, "").await?;
        let from = format!("git/ref/heads/{}", repo.default_branch);
        let tip: Ref = self.read(token, full_name, &from).await?;
        let url = Self::at(&self.api, &format!("repos/{full_name}/git/refs"))?;
        let body = json!({ "ref": format!("refs/heads/{name}"), "sha": tip.object.sha });
        let response = signed(self.http.post(url), token)
            .json(&body)
            .send()
            .await?;
        if response.status() == StatusCode::UNPROCESSABLE_ENTITY {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let said = body.get("message").and_then(serde_json::Value::as_str);
            let said = said.unwrap_or("GitHub refused the branch");
            if said.contains("already exists") {
                return Ok(false);
            }
            return Err(GitHubError::Refused(said.to_owned()));
        }
        ok(response).await?;
        Ok(true)
    }

    async fn read<T: DeserializeOwned>(
        &self,
        token: &str,
        full_name: &str,
        path: &str,
    ) -> Result<T, GitHubError> {
        let path = format!("repos/{full_name}/{path}");
        let url = Self::at(&self.api, path.trim_end_matches('/'))?;
        let response = signed(self.http.get(url), token).send().await?;
        Ok(ok(response).await?.json().await?)
    }
}

fn signed(request: RequestBuilder, token: &str) -> RequestBuilder {
    request
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
}
