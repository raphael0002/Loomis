<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/banner-dark.webp">
  <img src=".github/assets/banner-light.webp" alt="Loomis: plan the work, track the time, know what it costs. Below it, the Home page of the desktop app." width="100%">
</picture>

<br><br>

**Project management for teams that also need to know where the hours and the money went.**<br>
Boards, timelines, sprints, chat, timesheets and budgets in one native app. Open source, hosted by us or by you.

[![Release](https://img.shields.io/github/v/release/raphael0002/loomis-downloads?style=flat-square&color=5B5BD6&label=release)](https://github.com/raphael0002/loomis-downloads/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/raphael0002/Loomis/ci.yml?branch=main&style=flat-square&label=checks)](https://github.com/raphael0002/Loomis/actions/workflows/ci.yml)
[![Platforms](https://img.shields.io/badge/Windows%20·%20macOS%20·%20Android-18181B?style=flat-square)](#download)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-18181B?style=flat-square)](LICENSE)

[**Download**](#download) &nbsp;·&nbsp; [Features](#features) &nbsp;·&nbsp; [Host it yourself](#host-it-yourself) &nbsp;·&nbsp; [How it works](#how-it-works) &nbsp;·&nbsp; [Build from source](#build-from-source)

</div>

<br>

## What is Loomis?

Most teams plan in one tool, chat in another, track hours in a third and find out about the budget in a spreadsheet. Loomis keeps all four next to the task they belong to.

- **Fast.** A native app drawn by the graphics card, with no web view inside. Every action has a key, and changes show at once.
- **Works offline.** Your projects are on your computer. Keep working without a connection; it catches up when you are back.
- **Honest about money.** Hours become cost against a budget as they are logged. Rates and costs reach only the people allowed to see them.

## Two ways to use it

| | Hosted by us | Hosted by you |
|---|---|---|
| **For** | teams we have invited | everyone |
| **Start** | [Download](#download) the app and sign in with the email address your invitation went to | [Run the server](#host-it-yourself), then point the app at it with **Change server** on the sign-in page |
| **Your data** | on our server | on yours, in your own PostgreSQL |
| **Features** | all of them | all of them, the same code |

> [!NOTE]
> The hosted server is **by invitation only**. Signing in without one shows no workspace; ask an admin of your team to invite you, or run your own.

## Download

Get the latest version from the **[Releases page](https://github.com/raphael0002/loomis-downloads/releases/latest)**.

| Platform | File | Good to know |
|---|---|---|
| **Windows** 10, 11 (64-bit) | `Loomis-Setup-<version>.exe` | Installs for you alone, no administrator needed |
| **Windows**, portable | `Loomis-<version>-portable.exe` | One file, nothing installed |
| **macOS** 12 or newer | `Loomis-<version>.dmg` | Apple silicon and Intel in one app |
| **Android** 8 or newer, 64-bit | `Loomis-<version>.apk` | Allow your browser to install apps when Android asks |

<details>
<summary><b>Your system warns about an unknown developer?</b></summary>

<br>

The apps are not signed with a paid certificate yet, so Windows and macOS ask once.

- **Windows:** *More info* → *Run anyway*.
- **macOS:** try to open it, then *System Settings* → *Privacy & Security* → *Open Anyway*.

Every release has a `SHA256SUMS.txt`, so you can check that a download is the file we built. On Windows, compare the output with the line in it:

```powershell
Get-FileHash .\Loomis-Setup-*.exe
```

On macOS, with the download and `SHA256SUMS.txt` in the same folder:

```sh
shasum -a 256 --check --ignore-missing SHA256SUMS.txt
```

</details>

## A look inside

<table>
<tr>
<td width="50%"><img src=".github/assets/board.webp" alt="A project's board with columns for Todo, In progress, In review and Done" width="100%"><br><b>Board</b><br><sub>Drag cards or move them with the keyboard. Subtasks, labels, points and due dates at a glance.</sub></td>
<td width="50%"><img src=".github/assets/timeline.webp" alt="A project's timeline with bars for each task and a line for today" width="100%"><br><b>Timeline</b><br><sub>Drag a bar to move or stretch it. Dependencies and milestones show what waits for what.</sub></td>
</tr>
<tr>
<td><img src=".github/assets/sprint.webp" alt="A running sprint with its goal, burndown chart and tasks" width="100%"><br><b>Sprints</b><br><sub>A goal, a burndown and the velocity of the sprints before.</sub></td>
<td><img src=".github/assets/chat.webp" alt="A channel with messages, a thread and a shared task" width="100%"><br><b>Chat</b><br><sub>Channels, threads and direct messages. Turn a message into a task, or mark it as a decision.</sub></td>
</tr>
<tr>
<td><img src=".github/assets/timesheet.webp" alt="A week's timesheet with hours for each task and day" width="100%"><br><b>Timesheet</b><br><sub>Start a timer or fill in the week, hand it in, get it approved.</sub></td>
<td><img src=".github/assets/reports.webp" alt="The reports page with hours, cost and budget for every project" width="100%"><br><b>Reports</b><br><sub>Hours, cost and budget of every project, for people with finance access.</sub></td>
</tr>
</table>

<sub>Real screens of the app with made-up demo data.</sub>

## Features

<table>
<tr>
<td width="33%" valign="top"><b>Plan</b><br><br>
Board, list and backlog<br>
Timeline with dependencies<br>
Portfolio across projects<br>
Sprints, milestones and releases<br>
Triage for new requests<br>
Templates and repeating tasks<br>
Saved views and filters</td>
<td width="33%" valign="top"><b>Work together</b><br><br>
Channels, threads, direct messages<br>
Voice channels, calls, screen sharing<br>
Polls, reminders, voice messages<br>
Comments, mentions, reactions<br>
A log of decisions<br>
Documents in folders, files with preview<br>
Search inside messages and files<br>
Who is online, live updates<br>
Roles for workspace and project<br>
Audit log</td>
<td width="33%" valign="top"><b>Time and money</b><br><br>
Timer and weekly timesheet<br>
Handing in and approving weeks<br>
Budgets in hours or money<br>
Cost and billing rates<br>
Expenses and profit<br>
Burn rate and forecast<br>
CSV export</td>
</tr>
<tr>
<td valign="top"><b>Understand</b><br><br>
Burndown and velocity<br>
Cumulative flow<br>
Cycle time and lead time<br>
Trends for every project</td>
<td valign="top"><b>Connect</b><br><br>
GitHub branches and pull requests<br>
Slack and Microsoft Teams<br>
Import from Jira, Linear, CSV<br>
REST API and MCP server</td>
<td valign="top"><b>Use it your way</b><br><br>
Light and dark<br>
A command palette for everything<br>
A key for every action<br>
Screen reader support</td>
</tr>
</table>

### You hear about what concerns you

A mention, a task given to you, a comment, a task that moved, a pull request, a message, a week to approve: each one arrives where you are.

| Where | When |
|---|---|
| **Notifications** page | always, until you have read it |
| **Desktop notice** | while the app is open and you are doing something else |
| **Phone** | when you are away from your desk |
| **Email** | when it is still unread after ten minutes: one email for everything that waits |

Each kind of email can be turned off, in Preferences or from the email itself. Emails quote a title and a short excerpt, and never rates, costs or budgets.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/system-dark.webp">
  <img src=".github/assets/system-light.webp" alt="The desktop app, the phone app and your own tools connect to the Loomis server, which stores everything in PostgreSQL and talks to GitHub, Slack, Teams, email and push services" width="100%">
</picture>

Loomis is written in Rust from the database to the window.

| Part | Built with |
|---|---|
| [`crates/domain`](crates/domain) | Every rule, permission and formula, in one place and free of input and output |
| [`crates/server`](crates/server) | [axum](https://github.com/tokio-rs/axum) and [sqlx](https://github.com/launchbadge/sqlx) over PostgreSQL. No Redis, no message queue |
| [`crates/client`](crates/client) | Live sync, the offline copy in SQLite and the queue of changes not sent yet |
| [`crates/app`](crates/app) | The desktop app on [GPUI](https://www.gpui.rs), the interface framework of the Zed editor |
| [`crates/mobile`](crates/mobile), [`mobile`](mobile) | The same Rust core under a Compose Multiplatform interface |
| [`crates/protocol`](crates/protocol) | What client and server say to each other |

### Privacy and security

- **You see what you may see.** The server decides for each person what it sends; hidden projects, rates and costs never reach a device that may not show them.
- **Workspaces stay apart** by row-level security in the database, on top of the checks in the code.
- **No passwords.** People sign in with Google, Microsoft or GitHub in their own browser. Tokens are kept in the Windows Credential Manager or the macOS Keychain.
- **No tracking.** The apps collect no usage data. Work goes to the server you chose; only what you turn on involves others: GitHub for a connected repository, Resend for email, Firebase for phone notifications.

## Host it yourself

One container and one PostgreSQL. You need Docker, a domain with https, and a sign-in client from [Google](https://console.cloud.google.com/apis/credentials), Microsoft or GitHub.

**1. Create the database.** Loomis needs a role of its own; it refuses to start with one that can skip row-level security.

```sql
CREATE ROLE loomis LOGIN PASSWORD 'a-long-random-password' NOSUPERUSER NOBYPASSRLS;
CREATE DATABASE loomis OWNER loomis;
```

**2. Write down the settings** in a file called `loomis.env`:

```ini
DATABASE_URL=postgres://loomis:a-long-random-password@db.example.com:5432/loomis
LOOMIS_PUBLIC_URL=https://loomis.example.com
GOOGLE_CLIENT_ID=...
GOOGLE_CLIENT_SECRET=...
```

**3. Start the server.** It brings the database up to date each time it starts.

```sh
git clone https://github.com/raphael0002/Loomis.git && cd Loomis
docker build -t loomis-server .
docker run -d --name loomis --restart unless-stopped --env-file loomis.env -p 127.0.0.1:8080:8080 loomis-server
```

**4. Create your workspace,** with the address you will sign in with:

```sh
docker exec loomis loomis-server bootstrap you@example.com my-company "My Company"
```

**5. Put https in front of it** with Caddy, nginx, Coolify or whatever you use, passing WebSockets on to port 8080. Exactly one proxy: Loomis limits requests by the last address in `X-Forwarded-For`, so with two in a row everybody shares one limit. Then open Loomis, choose **Change server**, and invite your team.

<details>
<summary><b>All settings</b></summary>

<br>

| Setting | Needed | For |
|---|---|---|
| `DATABASE_URL` | yes | The PostgreSQL database. When it runs on another machine, turn on `ssl` there and end the address with `?sslmode=verify-full` |
| `LOOMIS_PUBLIC_URL` | yes, once people connect to it | Exactly the address people type into the apps, such as `https://loomis.example.com`, with its port if it has one. Emails link to it, and a sign-in through any other address is refused |
| `LOOMIS_SECRET_KEY` | no | A long random text, at least 32 characters, for example from `openssl rand -base64 48`. With it people can protect their sign-in with six-digit codes from their phone. Keep it: without the same text those codes stop working |
| `LOOMIS_LISTEN` | no | Address and port; the container uses `0.0.0.0:8080` |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | one of the three | Sign-in with Google (a client of type *Desktop app*) |
| `GOOGLE_APP_CLIENT_ID`, `GOOGLE_ANDROID_CLIENT_ID` | no | Google's own account sheet in the Android app: a client of type *Web application* and one of type *Android*. Without them the phone signs in through the browser |
| `MICROSOFT_CLIENT_ID`, `MICROSOFT_CLIENT_SECRET`, `MICROSOFT_TENANT` | one of the three | Sign-in with Microsoft; the secret and the tenant are optional |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GITHUB_REDIRECT_URL` | one of the three | Sign-in with GitHub; the redirect is `http://127.0.0.1:<port>/callback`, the same as in the OAuth app |
| `RESEND_API_KEY`, `MAIL_FROM` | no | Emails, sent through [Resend](https://resend.com) |
| `FIREBASE_SERVICE_ACCOUNT` | no | Phone notifications: the key file of your Firebase project, as it is or in base64 |
| `LOOMIS_FILES_DIR` | no | A folder for the files people upload, on a disk that stays. Previews and the search inside files need it; without it the files are kept in the database |
| `LOOMIS_WORKSPACE_GB` | no | How much the files of one workspace may take, in whole GB. Without it half of the disk that `LOOMIS_FILES_DIR` is on, or a fifth of `LOOMIS_DATABASE_GB` |
| `LOOMIS_DATABASE_GB` | no | How large the database may grow by files, in whole GB, when they are kept there; 50 without it |
| `LIVEKIT_URL`, `LIVEKIT_API_URL`, `LIVEKIT_KEY`, `LIVEKIT_SECRET` | no | Voice channels, calls and screen sharing, through your own [LiveKit](https://docs.livekit.io/home/self-hosting/deployment/): where the apps connect (`wss://...`), where this server reaches it, and its key. Calls show once all four are set |

`/healthz` answers when the server is well. Back up the PostgreSQL database, and `LOOMIS_FILES_DIR` if you set it; without it the files people upload are in the database too. A backup holds everything everybody wrote: encrypt it before it leaves the machine, for example with a [crypt](https://rclone.org/crypt/) remote of rclone, and keep its password somewhere else too.

</details>

## Build from source

You need [Rust](https://rustup.rs); the right version installs itself.

```sh
git clone https://github.com/raphael0002/Loomis.git && cd Loomis
cargo run --release -p app
```

On Windows also install the *Desktop development with C++* tools of Visual Studio, on macOS the Xcode command line tools. To start with another server, add `-- --server https://loomis.example.com`.

<details>
<summary><b>The Android app</b></summary>

<br>

You need a JDK 17 or newer, the Android SDK with NDK 28.2.13676358 and `ANDROID_HOME` set.

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
cd mobile
./gradlew :androidApp:core :androidApp:assembleDebug
```

</details>

<details>
<summary><b>The server and the command line</b></summary>

<br>

`cargo run -p server` starts the server with the settings from its environment; `migrate` and `bootstrap` are its two commands.

`loomis-cli` lists, creates and moves tasks, and `loomis-mcp` offers the same to AI agents over the Model Context Protocol. Both read `LOOMIS_SERVER`, `LOOMIS_TOKEN` and `LOOMIS_WORKSPACE`. Tokens are made through the REST API; there is no page for them in the app yet.

</details>

## Contributing

Bug reports and ideas are welcome as [issues](https://github.com/raphael0002/Loomis/issues). For a larger change, open an issue first so we can agree on the direction. Before a pull request, these should pass:

```sh
cargo fmt --all --check
cargo clippy --workspace -- -D warnings
```

The test suite is not part of this repository; we run it on every change before it is merged.

## License

Loomis is free software under the [GNU Affero General Public License v3.0](LICENSE): use it, change it and host it, and if you offer a changed version to others over a network, share your changes under the same license. The Geist typeface is under the [SIL Open Font License](crates/app/assets/Geist-LICENSE.txt).
