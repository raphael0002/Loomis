#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool talks to the person through the terminal"
)]
//! The Loomis command line, for people and agents: list, create and move issues.
//! The server, token and workspace come from `LOOMIS_SERVER`, `LOOMIS_TOKEN` and
//! `LOOMIS_WORKSPACE`; a token in the environment, not the command line, so it never shows in a
//! process list.
use std::process::ExitCode;

use client::api::Api;
use domain::{IssueId, ProjectId, WorkflowStateId, WorkspaceId};

const USAGE: &str = "usage:
  loomis-cli issues [--json]
  loomis-cli create --project <id> --title <text>
  loomis-cli move --issue <id> --state <id>

LOOMIS_SERVER (default http://127.0.0.1:8080), LOOMIS_TOKEN and LOOMIS_WORKSPACE
say where and who.";

/// What the command line asks for.
#[derive(Debug)]
enum Command {
    Issues {
        json: bool,
    },
    Create {
        project: ProjectId,
        title: String,
    },
    Move {
        issue: IssueId,
        state: WorkflowStateId,
    },
}

#[derive(Debug)]
struct Options {
    server: String,
    token: String,
    workspace: WorkspaceId,
    command: Command,
}

/// Reads the arguments with `env` (`LOOMIS_*`), or says what is wrong.
fn parse(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Options, String> {
    let server = env("LOOMIS_SERVER").unwrap_or_else(|| "http://127.0.0.1:8080".to_owned());
    let token = env("LOOMIS_TOKEN").ok_or("no token: set LOOMIS_TOKEN")?;
    let workspace: WorkspaceId = env("LOOMIS_WORKSPACE")
        .ok_or("no workspace: set LOOMIS_WORKSPACE")?
        .parse()
        .map_err(|_| "LOOMIS_WORKSPACE is not a workspace id".to_owned())?;
    let mut rest = args.iter();
    let command = match rest.next().map(String::as_str) {
        Some("issues") => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Command::Issues { json }
        }
        Some("create") => {
            let mut project = None;
            let mut title = None;
            while let Some(flag) = rest.next() {
                match flag.as_str() {
                    "--project" => project = rest.next().cloned(),
                    "--title" => title = rest.next().cloned(),
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Command::Create {
                project: project
                    .ok_or("--project is needed")?
                    .parse()
                    .map_err(|_| "--project is not a project id".to_owned())?,
                title: title.ok_or("--title is needed")?,
            }
        }
        Some("move") => {
            let mut issue = None;
            let mut state = None;
            while let Some(flag) = rest.next() {
                match flag.as_str() {
                    "--issue" => issue = rest.next().cloned(),
                    "--state" => state = rest.next().cloned(),
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Command::Move {
                issue: issue
                    .ok_or("--issue is needed")?
                    .parse()
                    .map_err(|_| "--issue is not an issue id".to_owned())?,
                state: state
                    .ok_or("--state is needed")?
                    .parse()
                    .map_err(|_| "--state is not a state id".to_owned())?,
            }
        }
        _ => return Err("nothing to do".to_owned()),
    };
    Ok(Options {
        server,
        token,
        workspace,
        command,
    })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&args, &|key| std::env::var(key).ok()) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("{why}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match run(options).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// `parts` beside each other on one line. Other people wrote them, and a terminal obeys control
/// characters.
fn line(parts: &[&str]) -> String {
    parts.join("  ").replace(char::is_control, "\u{fffd}")
}

async fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let api = Api::new(&options.server, &options.token)?;
    match options.command {
        Command::Issues { json } => {
            for issue in api.list_issues(options.workspace).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string(&serde_json::json!({
                            "id": issue.id,
                            "key": issue.key,
                            "title": issue.title,
                            "state": issue.state,
                            "state_id": issue.state_id,
                            "priority": issue.priority,
                            "triage": issue.triage,
                            "archived": issue.archived,
                        }))?
                    );
                } else {
                    println!(
                        "{}  {:?}",
                        line(&[&issue.key, &issue.state, &issue.title]),
                        issue.priority
                    );
                }
            }
        }
        Command::Create { project, title } => {
            let issue = api.create_issue(options.workspace, project, &title).await?;
            println!("{}", line(&[&issue.key, &issue.title]));
        }
        Command::Move { issue, state } => {
            let moved = api.move_issue(options.workspace, issue, state).await?;
            println!("{}", line(&[&moved.key, &moved.state, &moved.title]));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "loomis-cli/tests.rs"]
mod tests;
