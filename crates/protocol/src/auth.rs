//! Sign-in messages. They travel as JSON over HTTPS, outside the sync stream. Types that carry
//! secrets do not implement `Debug`, so they cannot end up in logs.
use domain::UserId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
}

/// Where the client sends the browser; served by the Loomis server so clients need no config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    pub provider: Provider,
    pub authorize_url: String,
    pub client_id: String,
}

#[derive(Serialize, Deserialize)]
pub struct SignInRequest {
    pub provider: Provider,
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub nonce: String,
    pub device_name: String,
}

#[derive(Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub user: UserId,
    pub access_token: String,
    pub access_expires_in: u32,
    pub refresh_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub user: UserId,
    pub name: String,
    pub email: String,
}
