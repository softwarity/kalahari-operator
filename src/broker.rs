//! The broker a resource refers to: its `KalahariBroker`, and from it the
//! admin API (URL, credentials, CA) and the address clients connect to.

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use kube::{Api, Client};

use crate::admin::{Admin, Credentials};
use crate::crd::{BrokerRef, KalahariBroker, KalahariBrokerSpec, SecretKeyRef};
use crate::error::Error;

/// Kalahari's usual ports.
pub const AMQP_PORT: u16 = 5672;
pub const MQTT_PORT: u16 = 1883;

/// A resolved broker.
pub struct Broker {
    pub namespace: String,
    pub admin: Admin,
    /// Where clients connect (for users' Secrets).
    pub host: Option<String>,
    pub amqp_port: u16,
    pub mqtt_port: u16,
    /// Clients connect with TLS.
    pub tls: bool,
    /// The CA bundle (PEM) clients verify the broker's listeners with.
    pub client_ca: Option<String>,
    /// Namespaces allowed everything (`tenancy.allowedNamespaces`).
    pub allowed_namespaces: Vec<String>,
}

/// A key of a Secret, as text.
pub fn key(s: &Secret, k: &str) -> Option<String> {
    s.data
        .as_ref()
        .and_then(|d| d.get(k))
        .and_then(|ByteString(b)| String::from_utf8(b.clone()).ok())
        .or_else(|| s.string_data.as_ref().and_then(|d| d.get(k).cloned()))
}

/// The admin API a broker's spec describes, its Secrets read in `namespace`;
/// at `url` when given (one node of it), else at its `adminUrl`.
pub async fn connect(
    client: &Client,
    namespace: &str,
    spec: &KalahariBrokerSpec,
    url: Option<&str>,
) -> Result<Broker, Error> {
    let secrets: Api<Secret> = Api::namespaced(client.clone(), namespace);
    let s = secrets
        .get_opt(&spec.credentials_secret)
        .await?
        .ok_or_else(|| {
            Error::NotReady(format!(
                "Secret {namespace}/{} not found",
                spec.credentials_secret
            ))
        })?;
    let credentials = match (key(&s, "token"), key(&s, "username"), key(&s, "password")) {
        (Some(t), _, _) => Credentials::Bearer(t),
        (None, Some(username), Some(password)) => Credentials::Basic { username, password },
        _ => {
            return Err(Error::Invalid(format!(
                "Secret {namespace}/{}: token, or username and password",
                spec.credentials_secret
            )));
        }
    };
    let ca = match &spec.ca {
        Some(c) => Some(pem(&secrets, namespace, c).await?),
        None => None,
    };
    let client_ca = match spec.client_tls.as_ref().map(|t| t.ca.as_ref()) {
        Some(Some(c)) if Some(c) != spec.ca.as_ref() => Some(pem(&secrets, namespace, c).await?),
        Some(_) => ca.clone(),
        None => None,
    };
    let admin = Admin::new(
        url.unwrap_or(&spec.admin_url),
        credentials,
        ca.as_deref().map(str::as_bytes),
    )
    .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(Broker {
        namespace: namespace.to_owned(),
        admin,
        host: spec.host.clone(),
        amqp_port: spec.amqp_port.unwrap_or(AMQP_PORT),
        mqtt_port: spec.mqtt_port.unwrap_or(MQTT_PORT),
        tls: spec.client_tls.is_some(),
        client_ca,
        allowed_namespaces: spec.allowed_namespaces().to_vec(),
    })
}

/// A PEM certificate held by a Secret's key.
async fn pem(secrets: &Api<Secret>, namespace: &str, r: &SecretKeyRef) -> Result<String, Error> {
    let s = secrets
        .get_opt(&r.name)
        .await?
        .ok_or_else(|| Error::NotReady(format!("Secret {namespace}/{} not found", r.name)))?;
    key(&s, &r.key).ok_or_else(|| {
        Error::NotReady(format!(
            "Secret {namespace}/{} has no {} yet",
            r.name, r.key
        ))
    })
}

/// Resolves `r`, referred to from a resource of `own` namespace.
pub async fn resolve(client: &Client, r: &BrokerRef, own: &str) -> Result<Broker, Error> {
    let namespace = r.namespace.clone().unwrap_or_else(|| own.to_owned());
    let brokers: Api<KalahariBroker> = Api::namespaced(client.clone(), &namespace);
    let b = brokers.get_opt(&r.name).await?.ok_or_else(|| {
        Error::BrokerNotFound(format!("KalahariBroker {namespace}/{} not found", r.name))
    })?;
    connect(client, &namespace, &b.spec, None).await
}
