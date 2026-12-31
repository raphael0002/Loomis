//! Calls to the Loomis server outside sync: sign-in and attachments.
//! Desktop sign-in (ADR 0004, RFC 8252): PKCE S256, the system browser and a loopback redirect.
//! The server exchanges the code, so this side never holds the provider's tokens or secret.
use std::{collections::HashMap, io, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{AttachmentId, ImportFormat, PictureId, ProjectId, UserId, WorkspaceId};
use protocol::{
    ApiTokenRow, AttachmentLink, AuditPage, AuditQuery, AuthConfig, EmailChoices, ImportDone,
    ImportRequest, InviteLink, InviteLinkChange, JoinVoice, MEANT, Made, MadeApiToken, Me,
    ModerateCall, MyWorkspace, NewApiToken, NewWorkspace, PeopleReport, PersonReport, Provider,
    PushDevice, RefreshRequest, SecondStep, SecondStepCode, SecondStepCodes, SecondStepSecret,
    SessionRow, ShowInCall, SignInNumber, SignInRequest, StatementRequest, Tokens, VoicePass,
    meant_for,
};
use reqwest::{
    StatusCode, Url,
    header::{CONTENT_LENGTH, CONTENT_TYPE},
};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    time::Instant,
};
use uuid::Uuid;

use crate::files::{FILE_TIMEOUT, NewFile};
use finish::Ending;

mod finish;

const CALLBACK_TIMEOUT: Duration = Duration::from_mins(5);
/// How long a finished sign-in keeps looking for the server, and the pause between two tries.
const REDEEM_FOR: Duration = Duration::from_mins(1);
const REDEEM_PAUSE: Duration = Duration::from_millis(500);
/// How long the browser's page waits to say how it ended.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Leaves time to ask again within the server's 30 seconds for a lost reply.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(10);
/// Room for the largest attachment on a slow line.
const UPLOAD_TIMEOUT: Duration = Duration::from_mins(5);
/// The server makes an import's tasks one by one before it answers.
const IMPORT_TIMEOUT: Duration = Duration::from_mins(5);
/// Sends of one upload when the network fails: the same id each time, so the server keeps one copy.
const UPLOAD_TRIES: u32 = 3;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST: usize = 8 * 1024;

/// What Google's account sheet is asked with, and [`Made`] to go with the statement it gives.
pub struct Sheet {
    pub client_id: String,
    pub nonce: String,
    pub made: Made,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    #[error("cannot reach the server: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the server answered {0}")]
    Server(u16),
    #[error("sign-in was cancelled ({0})")]
    Denied(String),
    #[error("sign-in timed out")]
    Timeout,
    #[error(
        "the server is meant to be reached at another address. Ask who runs it for the right one"
    )]
    OtherAddress,
    #[error("the server names a page that is not {0}'s")]
    WrongPage(&'static str),
    #[error("the server address must be https (plain http only for this machine)")]
    BadUrl,
    #[error("browser or loopback listener: {0}")]
    Io(#[from] io::Error),
    #[error("system random source failed")]
    Random,
}

fn ask_audit(url: &mut Url, query: &AuditQuery) {
    let asked = [
        ("kind", query.kind.map(|kind| kind.name().to_owned())),
        ("q", query.q.clone()),
        ("before", query.before.map(|id| id.to_string())),
        ("upto", query.upto.map(|id| id.to_string())),
        ("skip", query.skip.map(|skip| skip.to_string())),
        ("limit", query.limit.map(|limit| limit.to_string())),
        ("person", query.person.map(|user| user.to_string())),
        ("from_ms", query.from_ms.map(|ms| ms.to_string())),
        ("until_ms", query.until_ms.map(|ms| ms.to_string())),
        ("ip", query.ip.clone()),
    ];
    for (name, value) in asked {
        if let Some(value) = value {
            url.query_pairs_mut().append_pair(name, &value);
        }
    }
}

/// Sign-in calls against one Loomis server.
pub struct Auth {
    pub(crate) http: reqwest::Client,
    server: Url,
}

impl Auth {
    /// Tokens travel in request bodies and headers, so the server must be https; plain http is
    /// allowed only for a server on this machine. Redirects are refused so a token is never
    /// replayed to another host.
    pub fn new(server: &str) -> Result<Self, AuthError> {
        let mut server = Url::parse(server).map_err(|_| AuthError::BadUrl)?;
        if !(server.scheme() == "https" || server.scheme() == "http" && is_local(&server)) {
            return Err(AuthError::BadUrl);
        }
        // `join` replaces the last path segment unless the base ends in a slash.
        if !server.path().ends_with('/') {
            let path = format!("{}/", server.path());
            server.set_path(&path);
        }
        let http = crate::http::builder()
            .user_agent(crate::http::app_name())
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, server })
    }

    /// The OAuth client id this server uses with `provider`: the desktop app signs in to GitHub
    /// with the same app to list and hook repos.
    pub async fn client_id(&self, provider: Provider) -> Result<String, AuthError> {
        let config = self.config(provider).await?;
        if config.provider == provider {
            Ok(config.client_id)
        } else {
            Err(AuthError::Denied(format!(
                "this server does not sign in with {}",
                provider.name()
            )))
        }
    }

    async fn config(&self, provider: Provider) -> Result<AuthConfig, AuthError> {
        let name = match provider {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
            Provider::GitHub => "github",
        };
        let mut url = self.url("auth/config")?;
        url.query_pairs_mut().append_pair("provider", name);
        Ok(check(self.http.get(url).send().await?)?.json().await?)
    }

    /// The providers this server signs in with, default first.
    pub async fn providers(&self) -> Result<Vec<Provider>, AuthError> {
        let config: AuthConfig = check(self.http.get(self.url("auth/config")?).send().await?)?
            .json()
            .await?;
        Ok(if config.available.is_empty() {
            vec![config.provider]
        } else {
            config.available
        })
    }

    /// Opens `provider`'s page with `open_browser` and waits up to five minutes for the user. The
    /// browser learns how it ended only once the server has said who this is.
    pub async fn sign_in(
        &self,
        provider: Provider,
        device_name: &str,
        open_browser: impl FnOnce(&str) -> io::Result<()>,
    ) -> Result<(Tokens, Me), AuthError> {
        let config = self.config(provider).await?;
        let page = self.page(&config)?;
        // GitHub matches its callback as an exact string, so the server says which one: the
        // client listens on its port and sends it unchanged. Others take any loopback port.
        let (listener, redirect_uri) = if let Some(uri) = &config.redirect {
            let port = Url::parse(uri)
                .ok()
                .and_then(|url| url.port())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "redirect"))?;
            (TcpListener::bind(("127.0.0.1", port)).await?, uri.clone())
        } else {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let uri = format!(
                "http://127.0.0.1:{}/callback",
                listener.local_addr()?.port()
            );
            (listener, uri)
        };
        let (seed, state, nonce) = (random_secret()?, random_secret()?, random_secret()?);
        let verifier = self.meant(&seed, "");
        let url = authorize_url(
            page,
            &config,
            &redirect_uri,
            &challenge(&verifier),
            &state,
            &nonce,
        );
        open_browser(url.as_str())?;
        let (code, tell) =
            wait_for_callback(&listener, &state, CALLBACK_TIMEOUT, ANSWER_WITHIN).await?;
        let request = SignInRequest {
            provider: config.provider,
            code,
            code_verifier: verifier,
            redirect_uri,
            nonce,
            device_name: device_name.into(),
            seed: Some(seed),
        };
        let signed = self.redeem("auth/sign-in", &request).await;
        // A page that waited too long has answered already.
        let _ = tell.send(Ending::of(signed.as_ref().map(|(_, me)| me)));
        signed
    }

    /// What Google's account sheet on Android needs to sign in to this server. None when this server
    /// cannot take a statement, or not one that is good for it alone.
    pub async fn google_sheet(&self) -> Result<Option<Sheet>, AuthError> {
        let config = self.config(Provider::Google).await?;
        let Some(client_id) = config.app_client_id.filter(|_| config.bound) else {
            return Ok(None);
        };
        let number: SignInNumber = self.post("auth/google/number", &()).await?;
        let made = Made {
            seed: random_secret()?,
            number: number.nonce,
        };
        Ok(Some(Sheet {
            client_id,
            nonce: self.meant(&made.seed, &made.number),
            made,
        }))
    }

    /// Signs in with the statement that sheet gave.
    pub async fn sign_in_with_statement(
        &self,
        id_token: String,
        made: Made,
        device_name: &str,
    ) -> Result<(Tokens, Me), AuthError> {
        let request = StatementRequest {
            id_token,
            device_name: device_name.into(),
            made: Some(made),
        };
        self.redeem("auth/google", &request).await
    }

    /// Trades the browser's code, or Google's statement, for tokens. A phone can cut an app off from
    /// the network while the browser is in front of it, so a request that fails on the way is sent
    /// again until the app is back. Each works once: sent again after it did arrive, it is refused.
    async fn redeem(
        &self,
        path: &str,
        request: &impl Serialize,
    ) -> Result<(Tokens, Me), AuthError> {
        let started = Instant::now();
        let tokens: Tokens = loop {
            match self.post(path, request).await {
                Err(AuthError::Http(error))
                    if !error.is_decode() && started.elapsed() < REDEEM_FOR =>
                {
                    tokio::time::sleep(REDEEM_PAUSE).await;
                }
                Err(AuthError::Server(421)) => return Err(AuthError::OtherAddress),
                answer => break answer?,
            }
        };
        let me = self.me(&tokens.access_token).await?;
        Ok((tokens, me))
    }

    /// Trades the refresh token for a new pair; the old refresh token stops working, after a
    /// short grace in case the reply was lost.
    pub async fn refresh(&self, refresh_token: &str) -> Result<Tokens, AuthError> {
        let response = self
            .http
            .post(self.url("auth/refresh")?)
            .timeout(REFRESH_TIMEOUT)
            .json(&RefreshRequest {
                refresh_token: refresh_token.into(),
            })
            .send()
            .await?;
        Ok(check(response)?.json().await?)
    }

    pub async fn sign_out(&self, access_token: &str) -> Result<(), AuthError> {
        let response = self
            .http
            .post(self.url("auth/sign-out")?)
            .bearer_auth(access_token)
            .send()
            .await?;
        check(response).map(drop)
    }

    /// Who the token belongs to and which workspaces they may open.
    pub async fn me(&self, access_token: &str) -> Result<Me, AuthError> {
        let response = self
            .http
            .get(self.url("auth/me")?)
            .bearer_auth(access_token)
            .send()
            .await?;
        Ok(check(response)?.json().await?)
    }

    /// Tells the server where Firebase reaches this app; `None` when nothing should any more.
    pub async fn push_device(
        &self,
        access_token: &str,
        token: Option<String>,
    ) -> Result<(), AuthError> {
        let url = self.url("push-device")?;
        let request = match token {
            Some(token) => self.http.put(url).json(&PushDevice { token }),
            None => self.http.delete(url),
        };
        check(request.bearer_auth(access_token).send().await?).map(drop)
    }

    /// A pass into the call of a voice channel, good for one minute. The server answers 404 when
    /// this person may not be there, 409 when it is full and 503 without voice.
    pub async fn join_voice(
        &self,
        access_token: &str,
        ask: JoinVoice,
    ) -> Result<VoicePass, AuthError> {
        let url = self.url("voice/join")?;
        let request = self.http.post(url).json(&ask);
        let response = request.bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Before this person shows a screen or their camera in the call they are in, and once they no
    /// longer do. The server answers 403 when they may not, 404 when they are not in that call, 409
    /// when as many as fit show one already and 503 without voice.
    pub async fn show_in_call(&self, access_token: &str, ask: ShowInCall) -> Result<(), AuthError> {
        let url = self.url("voice/show")?;
        let request = self.http.post(url).json(&ask);
        check(request.bearer_auth(access_token).send().await?).map(drop)
    }

    /// Does something to someone in a call. The server answers 403 when this person may not, 404
    /// when the other is not in that call or may not join the one to move to, 409 when that is
    /// full and 503 without voice.
    pub async fn moderate_call(
        &self,
        access_token: &str,
        ask: ModerateCall,
    ) -> Result<(), AuthError> {
        let url = self.url("voice/moderate")?;
        let request = self.http.post(url).json(&ask);
        check(request.bearer_auth(access_token).send().await?).map(drop)
    }

    /// Rings people, or stops or answers a ring: `what` is the last part of the address, and the
    /// answer says how all rings of this person stand then. 404 when the call or the one called is
    /// not theirs to reach, 403 when they may not ring, 503 without voice.
    pub(crate) async fn ring<T: DeserializeOwned>(
        &self,
        access_token: &str,
        what: &str,
        ask: &impl Serialize,
    ) -> Result<T, AuthError> {
        let url = self.url(&format!("calls/{what}"))?;
        let request = self.http.post(url).json(ask);
        let response = request.bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Uploads `bytes` as a file on `issue`; its row then arrives through sync.
    pub async fn upload(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        to: protocol::AttachTo,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<AttachmentId, AuthError> {
        let id = AttachmentId::from_uuid(Uuid::now_v7());
        let mut url = self.url("attachments")?;
        url.query_pairs_mut()
            .append_pair("workspace", &workspace.to_string())
            .append_pair(to.query().0, &to.query().1)
            .append_pair("id", &id.to_string())
            .append_pair("name", name);
        let mut request = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, mime_for(name))
            .timeout(UPLOAD_TIMEOUT)
            .body(bytes);
        let mut tries = 1;
        loop {
            // A byte body clones cheaply; a resend reuses the id the first send may have stored.
            let again = request.try_clone().filter(|_| tries < UPLOAD_TRIES);
            match request.send().await {
                // An earlier send landed and only its answer was lost.
                Ok(response) if tries > 1 && response.status() == StatusCode::CONFLICT => {
                    return Ok(id);
                }
                Ok(response) => {
                    check(response)?;
                    return Ok(id);
                }
                Err(error) => match again {
                    Some(again) if !error.is_builder() => {
                        request = again;
                        tries += 1;
                    }
                    _ => return Err(error.into()),
                },
            }
        }
    }

    /// What the workspace takes as files.
    pub async fn file_settings(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<protocol::FileSettings, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-settings"))?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// The files with `asked`'s words in them.
    pub async fn file_search(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        asked: &protocol::FileSearch,
    ) -> Result<protocol::FileHits, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-search"))?;
        let request = self.http.post(url).bearer_auth(access_token).json(asked);
        Ok(check(request.send().await?)?.json().await?)
    }

    /// Which messages have these words in them, among those one may read.
    pub async fn message_search(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        asked: &protocol::MessageSearch,
    ) -> Result<protocol::MessagesFound, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/message-search"))?;
        let request = self.http.post(url).bearer_auth(access_token).json(asked);
        Ok(check(request.send().await?)?.json().await?)
    }

    /// What the workspace keeps, for its owners and admins.
    pub async fn file_totals(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<protocol::FileTotals, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-totals"))?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    pub async fn file_list(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        asked: &protocol::FileListing,
    ) -> Result<protocol::ListedFiles, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-list"))?;
        let request = self.http.post(url).bearer_auth(access_token).json(asked);
        Ok(check(request.send().await?)?.json().await?)
    }

    /// Erases what is in the trash for good. Answers how many files that were.
    pub async fn empty_file_trash(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<u32, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-trash"))?;
        let response = self
            .http
            .delete(url)
            .bearer_auth(access_token)
            .send()
            .await?;
        Ok(check(response)?.json().await?)
    }

    pub async fn change_file_rules(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        rules: &domain::FileRules,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/file-settings"))?;
        let request = self.http.put(url).bearer_auth(access_token).json(rules);
        check(request.send().await?)?;
        Ok(())
    }

    /// Sends `file` as its bytes are read; `size` is how many there are.
    pub(crate) async fn attach(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        to: protocol::AttachTo,
        file: &NewFile,
        (body, size): (reqwest::Body, u64),
    ) -> Result<(), AuthError> {
        let mut url = self.url("attachments")?;
        url.query_pairs_mut()
            .append_pair("workspace", &workspace.to_string())
            .append_pair(to.query().0, &to.query().1)
            .append_pair("id", &file.id.to_string())
            .append_pair("name", &file.name);
        let request = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, mime_for(&file.name))
            .header(CONTENT_LENGTH, size)
            .timeout(FILE_TIMEOUT)
            .body(body);
        check(request.send().await?).map(drop)
    }

    /// A link to the file that a browser can open for the next few minutes.
    pub async fn attachment_link(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        id: AttachmentId,
    ) -> Result<Url, AuthError> {
        let mut url = self.url(&format!("attachments/{id}/link"))?;
        url.query_pairs_mut()
            .append_pair("workspace", &workspace.to_string());
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        let link: AttachmentLink = check(response)?.json().await?;
        self.url(link.path.trim_start_matches('/'))
    }

    /// Fifty entries of the workspace's audit log, newest first; for the next fifty, ask with the
    /// last one's id as `before`.
    pub async fn audit(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        query: &AuditQuery,
    ) -> Result<AuditPage, AuthError> {
        let mut url = self.url(&format!("workspaces/{workspace}/audit"))?;
        ask_audit(&mut url, query);
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// The entries of the audit log `query` asks for, as CSV. The server notes that they were
    /// taken out.
    pub async fn export_audit(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        query: &AuditQuery,
    ) -> Result<String, AuthError> {
        let mut url = self.url(&format!("workspaces/{workspace}/audit/export"))?;
        ask_audit(&mut url, query);
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.text().await?)
    }

    /// Everyone whose work the caller may see, over the `weeks` weeks ending today. The server
    /// notes when that is anyone but the caller.
    pub async fn people(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        weeks: u16,
    ) -> Result<PeopleReport, AuthError> {
        let response = self.read_people(access_token, workspace, "", weeks).await?;
        Ok(response.json().await?)
    }

    /// The same as CSV, a row for each person.
    pub async fn export_people(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        weeks: u16,
    ) -> Result<String, AuthError> {
        let path = "/export";
        let response = self
            .read_people(access_token, workspace, path, weeks)
            .await?;
        Ok(response.text().await?)
    }

    /// One person's page. The server notes who opened another person's.
    pub async fn person(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        user: UserId,
        weeks: u16,
    ) -> Result<PersonReport, AuthError> {
        let path = format!("/{user}");
        let response = self
            .read_people(access_token, workspace, &path, weeks)
            .await?;
        Ok(response.json().await?)
    }

    async fn read_people(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        path: &str,
        weeks: u16,
    ) -> Result<reqwest::Response, AuthError> {
        let mut url = self.url(&format!("workspaces/{workspace}/people{path}"))?;
        url.query_pairs_mut()
            .append_pair("weeks", &weeks.to_string());
        check(self.http.get(url).bearer_auth(access_token).send().await?)
    }

    /// Makes `bytes`, a PNG, JPEG or WebP picture, this person's own.
    pub async fn set_my_picture(
        &self,
        access_token: &str,
        bytes: Vec<u8>,
    ) -> Result<(), AuthError> {
        let url = self.url("me/picture")?;
        self.put_picture(url, access_token, bytes).await
    }

    pub async fn remove_my_picture(&self, access_token: &str) -> Result<(), AuthError> {
        let request = self.http.delete(self.url("me/picture")?);
        check(request.bearer_auth(access_token).send().await?)?;
        Ok(())
    }

    pub async fn set_workspace_picture(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        bytes: Vec<u8>,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/picture"))?;
        self.put_picture(url, access_token, bytes).await
    }

    /// Gives the workspace the look numbered `look` in place of its picture.
    pub async fn set_workspace_look(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        look: u8,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/look/{look}"))?;
        check(self.http.put(url).bearer_auth(access_token).send().await?)?;
        Ok(())
    }

    /// Adds `bytes` as the workspace's own emoji `name`, or changes the picture of the one there.
    pub async fn set_emoji(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/emoji/{name}"))?;
        self.put_picture(url, access_token, bytes).await
    }

    pub async fn remove_emoji(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        name: &str,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/emoji/{name}"))?;
        let request = self.http.delete(url).bearer_auth(access_token);
        check(request.send().await?)?;
        Ok(())
    }

    async fn put_picture(
        &self,
        url: Url,
        access_token: &str,
        bytes: Vec<u8>,
    ) -> Result<(), AuthError> {
        let request = self.http.put(url).bearer_auth(access_token);
        check(request.timeout(UPLOAD_TIMEOUT).body(bytes).send().await?)?;
        Ok(())
    }

    /// The picture numbered `id`, a WebP.
    pub(crate) async fn picture(
        &self,
        access_token: &str,
        id: PictureId,
    ) -> Result<Vec<u8>, AuthError> {
        let request = self.http.get(self.url(&format!("pictures/{id}"))?);
        let response = check(request.bearer_auth(access_token).send().await?)?;
        Ok(response.bytes().await?.into())
    }

    /// Makes a workspace called `name`, owned by the caller. The server answers 403 when
    /// `domain::can_create_workspace` says no.
    pub async fn create_workspace(
        &self,
        access_token: &str,
        name: &str,
        look: Option<u8>,
    ) -> Result<MyWorkspace, AuthError> {
        let url = self.url("workspaces")?;
        let request = self.http.post(url).bearer_auth(access_token);
        let new = NewWorkspace {
            name: name.into(),
            look,
        };
        Ok(check(request.json(&new).send().await?)?.json().await?)
    }

    /// The caller's own live sign-ins, the last used first.
    pub async fn sessions(&self, access_token: &str) -> Result<Vec<SessionRow>, AuthError> {
        let url = self.url("sessions")?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Signs one of the caller's own devices out.
    pub async fn end_session(&self, access_token: &str, session: Uuid) -> Result<(), AuthError> {
        let url = self.url(&format!("sessions/{session}"))?;
        let request = self.http.delete(url).bearer_auth(access_token);
        check(request.send().await?).map(drop)
    }

    /// Whether the caller has a second step, and whether this sign-in passed it.
    pub async fn second_step(&self, access_token: &str) -> Result<SecondStep, AuthError> {
        let url = self.url("auth/second-step")?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// What an app that makes codes is given. It counts from the first right code on.
    pub async fn begin_second_step(
        &self,
        access_token: &str,
    ) -> Result<SecondStepSecret, AuthError> {
        let url = self.url("auth/second-step")?;
        let response = self.http.post(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Passes the second step with `code`; the first right one of all brings the spare codes.
    pub async fn pass_second_step(
        &self,
        access_token: &str,
        code: &str,
    ) -> Result<SecondStepCodes, AuthError> {
        let request = self.http.put(self.url("auth/second-step")?);
        let request = request.bearer_auth(access_token).json(&typed(code));
        Ok(check(request.send().await?)?.json().await?)
    }

    pub async fn end_second_step(&self, access_token: &str, code: &str) -> Result<(), AuthError> {
        let request = self.http.delete(self.url("auth/second-step")?);
        let request = request.bearer_auth(access_token).json(&typed(code));
        check(request.send().await?).map(drop)
    }

    /// The link where people of the company ask to join.
    pub async fn invite_link(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<InviteLink, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/invite-link"))?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Turns the invite link on or off, or gives it another address.
    pub async fn change_invite_link(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        change: InviteLinkChange,
    ) -> Result<InviteLink, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/invite-link"))?;
        let request = self.http.put(url).bearer_auth(access_token).json(&change);
        Ok(check(request.send().await?)?.json().await?)
    }

    /// What the caller wants email about in `workspace`.
    pub async fn email_choices(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<EmailChoices, AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/email"))?;
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    pub async fn choose_email(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        choices: EmailChoices,
    ) -> Result<(), AuthError> {
        let url = self.url(&format!("workspaces/{workspace}/email"))?;
        let request = self.http.put(url).bearer_auth(access_token).json(&choices);
        check(request.send().await?).map(drop)
    }

    /// The caller's own API tokens in `workspace`, the oldest first, revoked ones too.
    pub async fn api_tokens(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
    ) -> Result<Vec<ApiTokenRow>, AuthError> {
        let mut url = self.url("api/v1/tokens")?;
        url.query_pairs_mut()
            .append_pair("workspace", &workspace.to_string());
        let response = self.http.get(url).bearer_auth(access_token).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Makes a token that acts as the caller in `workspace`. Only this answer holds it.
    pub async fn create_api_token(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        name: &str,
    ) -> Result<MadeApiToken, AuthError> {
        let request = self.http.post(self.url("api/v1/tokens")?);
        let new = NewApiToken {
            workspace,
            name: name.to_owned(),
        };
        let response = request.bearer_auth(access_token).json(&new).send().await?;
        Ok(check(response)?.json().await?)
    }

    /// Makes one of the caller's own tokens useless, for good.
    pub async fn revoke_api_token(&self, access_token: &str, id: Uuid) -> Result<(), AuthError> {
        let url = self.url(&format!("api/v1/tokens/{id}"))?;
        let request = self.http.delete(url).bearer_auth(access_token);
        check(request.send().await?).map(drop)
    }

    /// Makes the tasks of an export in `project`: all of them or none, and none twice, so it can be
    /// sent again when the answer was lost.
    pub async fn import_tasks(
        &self,
        access_token: &str,
        workspace: WorkspaceId,
        project: ProjectId,
        (format, csv): (ImportFormat, String),
    ) -> Result<ImportDone, AuthError> {
        let path = format!("api/v1/workspaces/{workspace}/projects/{project}/import");
        let request = self.http.post(self.url(&path)?).timeout(IMPORT_TIMEOUT);
        let body = ImportRequest {
            format: format.name().to_owned(),
            csv,
        };
        let response = request.bearer_auth(access_token).json(&body).send().await?;
        Ok(check(response)?.json().await?)
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, AuthError> {
        let response = self.http.post(self.url(path)?).json(body).send().await?;
        Ok(check(response)?.json().await?)
    }

    pub(crate) fn url(&self, path: &str) -> Result<Url, AuthError> {
        self.server.join(path).map_err(|_| AuthError::BadUrl)
    }

    /// A secret that is of use to this server alone, see [`protocol::meant_for`].
    fn meant(&self, seed: &str, number: &str) -> String {
        let origin = self.server.origin().ascii_serialization();
        MEANT.to_owned() + &challenge(&meant_for(seed, &origin, number))
    }

    /// The page to sign in on. A server far away says who signs people in, not where: from a page
    /// of its own it could go on to the real one with a sign-in that is not meant for it.
    fn page(&self, config: &AuthConfig) -> Result<Url, AuthError> {
        let mut page = Url::parse(&config.authorize_url).map_err(|_| AuthError::BadUrl)?;
        page.set_query(None);
        let host = match config.provider {
            Provider::Google => "accounts.google.com",
            Provider::Microsoft => "login.microsoftonline.com",
            Provider::GitHub => "github.com",
        };
        let real =
            page.scheme() == "https" && page.port().is_none() && page.host_str() == Some(host);
        if real || is_local(&self.server) {
            Ok(page)
        } else {
            Err(AuthError::WrongPage(config.provider.name()))
        }
    }
}

/// The media type a file name suggests; the server stores it only as a download hint.
pub(crate) fn mime_for(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("txt" | "log" | "md") => "text/plain",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// A code as somebody typed it.
fn typed(code: &str) -> SecondStepCode {
    SecondStepCode {
        code: protocol::Secret::new(code.to_owned()),
    }
}

fn check(response: reqwest::Response) -> Result<reqwest::Response, AuthError> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(AuthError::Server(status.as_u16()))
    }
}

/// 32 random bytes, base64url: a PKCE verifier, a sign-in state or a webhook secret.
pub fn random_secret() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn is_local(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// PKCE S256: base64url(SHA-256(verifier)).
pub(crate) fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub(crate) fn authorize_url(
    mut url: Url,
    config: &AuthConfig,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
    nonce: &str,
) -> Url {
    let github = config.provider == Provider::GitHub;
    let mut pairs = url.query_pairs_mut();
    pairs
        .append_pair("client_id", &config.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    if github {
        // GitHub has no OIDC id token: the server asks its user API instead.
        pairs.append_pair("scope", "read:user user:email");
    } else {
        pairs
            .append_pair("scope", "openid email profile")
            .append_pair("nonce", nonce)
            .append_pair("prompt", "select_account");
    }
    drop(pairs);
    url
}

/// Waits for the browser to deliver the code. Each connection is served on its own task with a
/// short read deadline, so an idle preconnect socket cannot hold up the real callback. Requests
/// that are not the callback, or carry another state, are answered and ignored: only a callback
/// with this sign-in's state ends the wait. Its browser gets a page once it is told how the
/// sign-in ended, or after `answer_within`.
pub(crate) async fn wait_for_callback(
    listener: &TcpListener,
    state: &str,
    timeout: Duration,
    answer_within: Duration,
) -> Result<(String, oneshot::Sender<Ending>), AuthError> {
    let (found, mut outcome) = mpsc::channel(1);
    let accept = async {
        loop {
            let (stream, _) = listener.accept().await?;
            tokio::spawn(serve_browser(
                stream,
                state.to_owned(),
                answer_within,
                found.clone(),
            ));
        }
    };
    let wait = async {
        tokio::select! {
            result = accept => result,
            Some(result) = outcome.recv() => result,
        }
    };
    tokio::time::timeout(timeout, wait)
        .await
        .map_err(|_| AuthError::Timeout)?
}

async fn serve_browser(
    mut stream: TcpStream,
    state: String,
    answer_within: Duration,
    found: mpsc::Sender<Result<(String, oneshot::Sender<Ending>), AuthError>>,
) {
    let Ok(Some(url)) = tokio::time::timeout(READ_TIMEOUT, read_request(&mut stream)).await else {
        respond(&mut stream, "400 Bad Request", "").await;
        return;
    };
    if url.path() != "/callback" {
        respond(&mut stream, "404 Not Found", "").await;
        return;
    }
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    if query.get("state") != Some(&state) {
        respond(
            &mut stream,
            "400 Bad Request",
            &finish::page(&Ending::Failed),
        )
        .await;
        return;
    }
    let (tell, told) = oneshot::channel();
    // At once: what follows takes two answers of the server and one of the provider.
    begin(&mut stream).await;
    let code = match (query.get("error"), query.get("code")) {
        (Some(error), _) => Err(AuthError::Denied(error.clone())),
        (None, Some(code)) => Ok(code.clone()),
        (None, None) => Err(AuthError::Denied("no code".into())),
    };
    // Without a code `tell` is dropped here, and the page need not wait.
    let outcome = code.map(|code| (code, tell));
    let ending = if found.send(outcome).await.is_err() {
        // This sign-in has its code already, from another request.
        Ending::Slow
    } else {
        match tokio::time::timeout(answer_within, told).await {
            Ok(Ok(ending)) => ending,
            // Nobody is left to tell: refused by the provider, or given up in the app.
            Ok(Err(_)) => Ending::Cancelled,
            Err(_) => Ending::Slow,
        }
    };
    let _ = stream.write_all(finish::end(&ending).as_bytes()).await;
}

/// The request target of one HTTP request, or `None` when it is not a readable `GET`.
async fn read_request(stream: &mut TcpStream) -> Option<Url> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buffer.windows(4).any(|w| w == b"\r\n\r\n") && buffer.len() < MAX_REQUEST {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let head = std::str::from_utf8(&buffer).ok()?;
    let target = head.strip_prefix("GET ")?.split(' ').next()?;
    Url::parse(&format!("http://127.0.0.1{target}")).ok()
}

/// Best effort: the outcome is already decided, a browser that went away changes nothing.
async fn respond(stream: &mut TcpStream, status: &str, page: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{}{page}",
        page.len(),
        headers()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

/// The page up to where the sign-in's end is told: it ends as the connection does.
async fn begin(stream: &mut TcpStream) {
    let response = format!("HTTP/1.1 200 OK\r\n{}{}", headers(), finish::start());
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.flush().await;
}

fn headers() -> String {
    format!(
        "Content-Type: text/html; charset=utf-8\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nContent-Security-Policy: {}\r\n\r\n",
        finish::policy()
    )
}

#[cfg(test)]
mod tests;
