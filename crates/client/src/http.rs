//! Which server the apps talk to, and the one way every HTTPS client here starts.

/// The server the apps use until a person enters another: the one `LOOMIS_SERVER_URL` named when
/// this build was made, or the hosted Loomis.
pub const HOSTED_SERVER: &str = match option_env!("LOOMIS_SERVER_URL") {
    Some(url) if !url.is_empty() => url,
    _ => "https://loomis.140.245.4.106.sslip.io",
};
const _: () = assert!(
    HOSTED_SERVER.as_bytes()[HOSTED_SERVER.len() - 1] != b'/',
    "LOOMIS_SERVER_URL must not end with a slash"
);

/// A typed server address in full: https, or http for this computer, unless it says; no slash at
/// the end.
pub fn address(typed: &str) -> String {
    let typed = typed.trim().trim_end_matches('/');
    if typed.contains("://") {
        return typed.to_owned();
    }
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
        typed
            .strip_prefix(host)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
    });
    format!("{}://{typed}", if local { "http" } else { "https" })
}

/// What the app tells its own server about itself, for the audit log. No other address gets it.
pub(crate) fn app_name() -> String {
    format!(
        "Loomis/{} ({})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    )
}

/// A client that trusts what this device trusts. Android's own certificate checker needs a Java
/// helper that Loomis does not ship, so there the system's certificates are read as files.
pub(crate) fn builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(
        rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .filter_map(|cert| reqwest::Certificate::from_der(cert).ok()),
    );
    builder
}

#[cfg(test)]
mod tests;
