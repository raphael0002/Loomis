#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an MCP server talks to the agent through the terminal"
)]
//! A Model Context Protocol server over stdio: an agent lists, creates and moves Loomis issues.
//! One JSON-RPC message per line in, one per line out. `LOOMIS_SERVER`, `LOOMIS_TOKEN` and
//! `LOOMIS_WORKSPACE` say where and who, as for the CLI.
use std::{
    io::{BufRead, Write},
    process::ExitCode,
};

use client::api::Api;
use domain::{IssueId, ProjectId, WorkflowStateId, WorkspaceId};
use serde::Deserialize;
use serde_json::{Value, json};

/// The protocol version this server speaks.
const PROTOCOL: &str = "2024-11-05";

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Where and who, from the environment.
struct Place {
    server: String,
    token: String,
    workspace: WorkspaceId,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let server =
        std::env::var("LOOMIS_SERVER").unwrap_or_else(|_| "http://127.0.0.1:8080".to_owned());
    let Ok(token) = std::env::var("LOOMIS_TOKEN") else {
        eprintln!("no token: set LOOMIS_TOKEN");
        return ExitCode::FAILURE;
    };
    let Ok(workspace) = std::env::var("LOOMIS_WORKSPACE")
        .unwrap_or_default()
        .parse::<WorkspaceId>()
    else {
        eprintln!("set LOOMIS_WORKSPACE to a workspace id");
        return ExitCode::FAILURE;
    };
    let place = Place {
        server,
        token,
        workspace,
    };
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            send(&json!({"jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": "parse error"}}));
            continue;
        };
        // Notifications (no id) are answered with nothing.
        let Some(id) = request.id.clone() else {
            continue;
        };
        let answer = match request.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "loomis", "version": env!("CARGO_PKG_VERSION")},
            })),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => match call(&place, &request.params).await {
                Ok(text) => Ok(json!({"content": [{"type": "text", "text": text}]})),
                Err(why) => Ok(json!({
                    "content": [{"type": "text", "text": why}],
                    "isError": true,
                })),
            },
            _ => Err(json!({"code": -32601, "message": "no such method"})),
        };
        match answer {
            Ok(result) => send(&json!({"jsonrpc": "2.0", "id": id, "result": result})),
            Err(error) => send(&json!({"jsonrpc": "2.0", "id": id, "error": error})),
        }
    }
    ExitCode::SUCCESS
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

/// The tools an agent may call, with their arguments.
fn tools() -> Value {
    json!([
        {
            "name": "list_issues",
            "description": "List every Loomis issue the token may see, with each one's id, key, title, state, state_id, priority and triage flag.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "create_issue",
            "description": "Create a Loomis issue in a project.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": {"type": "string", "description": "The project id"},
                    "title": {"type": "string", "description": "The issue title"},
                },
                "required": ["project", "title"],
            },
        },
        {
            "name": "move_issue",
            "description": "Move a Loomis issue to the end of a workflow state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue": {"type": "string", "description": "The issue id"},
                    "state": {"type": "string", "description": "The state id, as list_issues shows it"},
                },
                "required": ["issue", "state"],
            },
        },
    ])
}

/// Runs one tool call; the text is the result or the reason it failed.
async fn call(place: &Place, params: &Value) -> Result<String, String> {
    let api = Api::new(&place.server, &place.token).map_err(|error| error.to_string())?;
    let name = params["name"].as_str().unwrap_or_default();
    let arguments = &params["arguments"];
    match name {
        "list_issues" => {
            let issues = api
                .list_issues(place.workspace)
                .await
                .map_err(|error| error.to_string())?;
            let rows: Vec<Value> = issues
                .iter()
                .map(|issue| {
                    json!({
                        "id": issue.id,
                        "key": issue.key,
                        "title": issue.title,
                        "state": issue.state,
                        "state_id": issue.state_id,
                        "priority": issue.priority,
                        "triage": issue.triage,
                    })
                })
                .collect();
            serde_json::to_string(&rows).map_err(|error| error.to_string())
        }
        "create_issue" => {
            let project: ProjectId = arguments["project"]
                .as_str()
                .unwrap_or_default()
                .parse()
                .map_err(|_| "project is not a project id".to_owned())?;
            let title = arguments["title"].as_str().unwrap_or_default();
            let issue = api
                .create_issue(place.workspace, project, title)
                .await
                .map_err(|error| error.to_string())?;
            Ok(json!({"id": issue.id, "key": issue.key, "title": issue.title}).to_string())
        }
        "move_issue" => {
            let issue: IssueId = arguments["issue"]
                .as_str()
                .unwrap_or_default()
                .parse()
                .map_err(|_| "issue is not an issue id".to_owned())?;
            let state: WorkflowStateId = arguments["state"]
                .as_str()
                .unwrap_or_default()
                .parse()
                .map_err(|_| "state is not a state id".to_owned())?;
            let moved = api
                .move_issue(place.workspace, issue, state)
                .await
                .map_err(|error| error.to_string())?;
            Ok(json!({"id": moved.id, "key": moved.key, "state": moved.state}).to_string())
        }
        other => Err(format!("no tool named {other}")),
    }
}
