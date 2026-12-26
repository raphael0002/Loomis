//! The one way every HTTPS client here starts.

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
