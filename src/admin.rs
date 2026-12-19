//! A client of a Kalahari broker's admin API: its declared objects
//! (`/api/v1/declared/...`), its instance, its cluster.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;

/// How the operator signs in.
#[derive(Clone, Debug)]
pub enum Credentials {
    Basic { username: String, password: String },
    Bearer(String),
}

/// A broker's admin API.
#[derive(Clone)]
pub struct Admin {
    base: String,
    credentials: Credentials,
    http: reqwest::Client,
}

/// What a call came back with.
#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    /// The broker refused: another owner, the broker's file, messages left.
    #[error("{0}")]
    Conflict(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("refused by the broker ({status}): {message}")]
    Refused { status: u16, message: String },
    #[error("broker unreachable: {0}")]
    Unreachable(String),
}

/// The broker's identity: a change of either means it lost what was
/// declared.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Instance {
    pub id: String,
    pub epoch: u64,
}

impl std::fmt::Display for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.id, self.epoch)
    }
}

/// Encodes a path segment.
pub fn segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Admin {
    /// `base`: `https://host:8161`; `ca`: a PEM CA certificate to trust.
    pub fn new(base: &str, credentials: Credentials, ca: Option<&[u8]>) -> anyhow::Result<Admin> {
        let mut b = reqwest::Client::builder().connect_timeout(Duration::from_secs(5));
        if let Some(pem) = ca {
            for c in reqwest::Certificate::from_pem_bundle(pem)? {
                b = b.add_root_certificate(c);
            }
        }
        Ok(Admin {
            base: base.trim_end_matches('/').to_owned(),
            credentials,
            http: b.build()?,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, AdminError> {
        self.call_within(method, path, body, Duration::from_secs(60))
            .await
    }

    async fn call_within(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        within: Duration,
    ) -> Result<Value, AdminError> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .timeout(within);
        req = match &self.credentials {
            Credentials::Basic { username, password } => req.basic_auth(username, Some(password)),
            Credentials::Bearer(t) => req.bearer_auth(t),
        };
        if let Some(b) = body {
            req = req.json(b);
        }
        let r = req
            .send()
            .await
            .map_err(|e| AdminError::Unreachable(format!("{}: {e}", self.base)))?;
        let status = r.status();
        let text = r.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(value);
        }
        let message = value
            .get("error")
            .and_then(|e| e.as_str())
            .map(str::to_owned)
            .unwrap_or(text);
        Err(match status {
            StatusCode::CONFLICT => AdminError::Conflict(message),
            StatusCode::NOT_FOUND => AdminError::NotFound(message),
            StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT => AdminError::Unreachable(message),
            s => AdminError::Refused {
                status: s.as_u16(),
                message,
            },
        })
    }

    /// Declares (creates or replaces) an object: `kind` is `addresses`,
    /// `users` or `grants`. Answers what the broker says of it.
    pub async fn put(&self, kind: &str, name: &str, body: &Value) -> Result<Value, AdminError> {
        self.call(
            Method::PUT,
            &format!("/api/v1/declared/{kind}/{}", segment(name)),
            Some(body),
        )
        .await
    }

    /// Removes an owner's declaration (`force`, `retain` for addresses).
    pub async fn delete(
        &self,
        kind: &str,
        name: &str,
        owner: &str,
        force: bool,
        retain: bool,
    ) -> Result<(), AdminError> {
        let mut path = format!(
            "/api/v1/declared/{kind}/{}?owner={}",
            segment(name),
            segment(owner)
        );
        if force {
            path.push_str("&force=true");
        }
        if retain {
            path.push_str("&retain=true");
        }
        match self.call(Method::DELETE, &path, None).await {
            Ok(_) | Err(AdminError::NotFound(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Every declared object of the owners starting with `prefix`.
    pub async fn declared(&self, prefix: &str) -> Result<Value, AdminError> {
        self.call(
            Method::GET,
            &format!("/api/v1/declared?owner_prefix={}", segment(prefix)),
            None,
        )
        .await
    }

    /// The broker's instance.
    pub async fn instance(&self) -> Result<Instance, AdminError> {
        let v = self.call(Method::GET, "/api/v1/config", None).await?;
        serde_json::from_value(v.get("instance").cloned().unwrap_or_default()).map_err(|e| {
            AdminError::Refused {
                status: 200,
                message: format!(
                    "no instance in /api/v1/config ({e}): a broker too old for the operator"
                ),
            }
        })
    }

    /// `GET /api/v1/cluster`.
    #[cfg(feature = "cluster")]
    pub async fn cluster(&self) -> Result<Value, AdminError> {
        self.call(Method::GET, "/api/v1/cluster", None).await
    }

    /// A node joins the cluster.
    #[cfg(feature = "cluster")]
    pub async fn add_node(&self, body: &Value) -> Result<Value, AdminError> {
        // It answers once the node caught up with every partition.
        self.call_within(
            Method::POST,
            "/api/v1/cluster/nodes",
            Some(body),
            Duration::from_secs(1800),
        )
        .await
    }

    /// Drains a node (it hands its partitions over and takes none back), or
    /// undrains it.
    #[cfg(feature = "cluster")]
    pub async fn drain(&self, name: &str, on: bool) -> Result<Value, AdminError> {
        let what = if on { "drain" } else { "undrain" };
        self.call(
            Method::POST,
            &format!("/api/v1/cluster/nodes/{}/{what}", segment(name)),
            None,
        )
        .await
    }

    /// A node leaves the cluster, by name.
    #[cfg(feature = "cluster")]
    pub async fn remove_node(&self, name: &str) -> Result<(), AdminError> {
        match self
            .call(
                Method::DELETE,
                &format!("/api/v1/cluster/nodes/{}", segment(name)),
                None,
            )
            .await
        {
            Ok(_) | Err(AdminError::NotFound(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_encoded() {
        assert_eq!(segment("k8s:ns/Kind/a/uid"), "k8s%3Ans%2FKind%2Fa%2Fuid");
        assert_eq!(segment("shop.orders"), "shop.orders");
    }
}
