//! `KalahariUser`: a user declared on its broker, with a generated password
//! kept in a Secret the resource owns (or a certificate subject); its role
//! is `k8s:<username>`, which `KalahariPermission` grants name.

use std::collections::BTreeMap;
use std::sync::Arc;

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use kube::api::{Patch, PatchParams};
use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, Resource, ResourceExt};
use serde_json::{Value, json};

use super::{Ctx, FINALIZER, Tenancy, next, owner};
use crate::broker::{self, Broker};
use crate::crd::{Authentication, KalahariUser, user_role};
use crate::error::Error;
use crate::status::{self, Outcome, conditions};

pub const MANAGER: &str = "kalahari-operator";

/// A new password: 32 letters and digits.
pub fn password() -> String {
    use rand::distr::{Alphanumeric, SampleString};
    Alphanumeric.sample_string(&mut rand::rng(), 32)
}

fn text(s: &Secret, k: &str) -> Option<String> {
    s.data
        .as_ref()
        .and_then(|d| d.get(k))
        .and_then(|ByteString(b)| String::from_utf8(b.clone()).ok())
}

/// The body of `PUT /api/v1/declared/users/{username}`.
pub fn body(o: &KalahariUser, password: Option<&str>) -> Value {
    let mut v = json!({
        "owner": owner(o),
        "roles": [user_role(&o.username())],
    });
    if let Some(p) = password {
        v["password"] = p.into();
    }
    if let Some(s) = &o.spec.certificate_subject {
        v["certificate_subjects"] = json!([s]);
    }
    if let Some(l) = &o.spec.limits
        && let Value::Object(m) = super::snake(serde_json::to_value(l).unwrap_or_default())
    {
        for (k, x) in m {
            v[k] = x;
        }
    }
    v
}

/// What the user's Secret holds: its credentials, where to connect and,
/// when clients connect with TLS, the CA bundle to verify the broker with.
pub fn secret_data(username: &str, password: Option<&str>, b: &Broker) -> BTreeMap<String, String> {
    let mut d = BTreeMap::from([("username".to_owned(), username.to_owned())]);
    if let Some(p) = password {
        d.insert("password".into(), p.into());
    }
    if let Some(h) = &b.host {
        d.insert("host".into(), h.clone());
        d.insert("amqpPort".into(), b.amqp_port.to_string());
        d.insert("mqttPort".into(), b.mqtt_port.to_string());
        let auth = match password {
            Some(p) => format!("{username}:{p}@"),
            None => String::new(),
        };
        let s = if b.tls { "s" } else { "" };
        d.insert(
            "amqpUrl".into(),
            format!("amqp{s}://{auth}{h}:{}", b.amqp_port),
        );
        d.insert(
            "mqttUrl".into(),
            format!("mqtt{s}://{auth}{h}:{}", b.mqtt_port),
        );
    }
    d.insert("tls".into(), b.tls.to_string());
    if let Some(ca) = &b.client_ca {
        d.insert("ca.crt".into(), ca.clone());
    }
    d
}

/// Writes the user's Secret (owned by the resource), keeping the password
/// it holds; answers that password.
async fn write_secret(o: &KalahariUser, ctx: &Ctx, b: &Broker) -> Result<Option<String>, Error> {
    let ns = o.namespace().unwrap_or_default();
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), &ns);
    let name = o.secret_name();
    let uid = o.uid().unwrap_or_default();
    let existing = secrets.get_opt(&name).await?;
    if let Some(s) = &existing
        && !s.owner_references().iter().any(|r| r.uid == uid)
    {
        return Err(Error::Invalid(format!(
            "Secret {name} exists and is not this KalahariUser's"
        )));
    }
    let username = o.username();
    let password = match o.spec.authentication {
        Authentication::Certificate => None,
        Authentication::Password => Some(
            existing
                .as_ref()
                .filter(|s| text(s, "username").as_deref() == Some(username.as_str()))
                .and_then(|s| text(s, "password"))
                .unwrap_or_else(password),
        ),
    };
    let owner_ref = o
        .controller_owner_ref(&())
        .ok_or_else(|| Error::Invalid("no uid".into()))?;
    let secret = json!({
        "apiVersion": "v1",
        "kind": "Secret",
        "metadata": {
            "name": name,
            "namespace": ns,
            "labels": { "app.kubernetes.io/managed-by": MANAGER, "kalahari.softwarity.io/user": o.name_any() },
            "ownerReferences": [owner_ref],
        },
        "type": "Opaque",
        "stringData": secret_data(&username, password.as_deref(), b),
    });
    secrets
        .patch(
            &name,
            &PatchParams::apply(MANAGER).force(),
            &Patch::Apply(&secret),
        )
        .await?;
    Ok(password)
}

async fn declare(o: &KalahariUser, ctx: &Ctx) -> Result<Outcome, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await?;
    let t = Tenancy::load(&ctx.client, &ns).await?;
    let scope = t.scope(&o.spec.broker_ref, &b);
    let username = o.username();
    scope.user(&username).map_err(Error::Policy)?;
    // An older resource with the same user name keeps it.
    let all: Api<KalahariUser> = Api::all(ctx.client.clone());
    for other in all.list(&Default::default()).await?.items {
        let other_ns = other.namespace().unwrap_or_default();
        if other.uid() != o.uid()
            && other.meta().deletion_timestamp.is_none()
            && !super::failed(
                other
                    .status
                    .as_ref()
                    .map(|s| s.common.conditions.as_slice())
                    .unwrap_or_default(),
            )
            && other.username() == username
            && super::same_broker(&other.spec.broker_ref, &other_ns, &o.spec.broker_ref, &ns)
            && super::older(&other, o)
        {
            return Ok(Outcome::Conflict(format!(
                "user {username} is declared by KalahariUser {other_ns}/{}",
                other.name_any()
            )));
        }
    }
    if let Some(s) = &o.spec.certificate_subject {
        scope.subject(s).map_err(Error::Policy)?;
    }
    let password = write_secret(o, ctx, &b).await?;
    let v = b
        .admin
        .put("users", &username, &body(o, password.as_deref()))
        .await?;
    if v.get("status").and_then(|s| s.as_str()) == Some("conflict") {
        return Ok(Outcome::Conflict(
            v.get("reason")
                .and_then(|r| r.as_str())
                .unwrap_or_default()
                .to_owned(),
        ));
    }
    Ok(Outcome::Ready(format!("user {username} declared")))
}

async fn apply(o: Arc<KalahariUser>, ctx: &Ctx, api: &Api<KalahariUser>) -> Result<Action, Error> {
    let out = match declare(&o, ctx).await {
        Ok(out) => out,
        Err(Error::Kube(e)) => return Err(Error::Kube(e)),
        Err(e) => Outcome::from(&e),
    };
    let generation = o.meta().generation;
    let old = o
        .status
        .as_ref()
        .map(|s| s.common.conditions.clone())
        .unwrap_or_default();
    status::patch(
        api,
        &o.name_any(),
        json!({
            "observedGeneration": generation,
            "conditions": conditions(&old, generation, &out),
            "username": o.username(),
            "secretName": o.secret_name(),
        }),
    )
    .await?;
    Ok(next(ctx, matches!(out, Outcome::Ready(_))))
}

async fn cleanup(o: Arc<KalahariUser>, ctx: &Ctx) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = match broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await {
        Err(Error::BrokerNotFound(_)) => return Ok(Action::await_change()),
        r => r?,
    };
    b.admin
        .delete("users", &o.username(), &owner(&*o), false, false)
        .await?;
    Ok(Action::await_change())
}

pub async fn reconcile(o: Arc<KalahariUser>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let api: Api<KalahariUser> = Api::namespaced(ctx.client.clone(), &ns);
    finalizer(&api, FINALIZER, o, |ev| async {
        match ev {
            Event::Apply(o) => apply(o, &ctx, &api).await,
            Event::Cleanup(o) => cleanup(o, &ctx).await,
        }
    })
    .await
    .map_err(super::unwrap_finalizer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::{BrokerRef, KalahariUserSpec, UserLimits};

    #[test]
    fn a_user_gets_its_role_and_limits() {
        let mut u = KalahariUser::new(
            "api",
            KalahariUserSpec {
                broker_ref: BrokerRef {
                    name: "k".into(),
                    namespace: None,
                },
                username: None,
                authentication: Authentication::Password,
                certificate_subject: None,
                secret_name: None,
                limits: Some(UserLimits {
                    max_connections: Some(10),
                    ..Default::default()
                }),
            },
        );
        u.metadata.namespace = Some("shop".into());
        assert_eq!(u.username(), "shop-api");
        assert_eq!(u.secret_name(), "api-kalahari");
        let b = body(&u, Some("pw"));
        assert_eq!(b["roles"], json!(["k8s:shop-api"]));
        assert_eq!(b["max_connections"], 10);
        assert_eq!(b["password"], "pw");
        let p = password();
        assert_eq!(p.len(), 32);
        assert_ne!(p, password());
    }

    fn broker(tls: bool, client_ca: Option<&str>) -> Broker {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        Broker {
            namespace: "messaging".into(),
            admin: crate::admin::Admin::new(
                "https://kb:8161",
                crate::admin::Credentials::Bearer("t".into()),
                None,
            )
            .unwrap(),
            host: Some("kb.messaging.svc".into()),
            amqp_port: if tls { 5671 } else { 5672 },
            mqtt_port: if tls { 8883 } else { 1883 },
            tls,
            client_ca: client_ca.map(Into::into),
            allowed_namespaces: vec![],
        }
    }

    #[test]
    fn a_tls_broker_gives_its_ca_and_tls_urls() {
        let ca = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";
        let d = secret_data("shop-api", Some("pw"), &broker(true, Some(ca)));
        assert_eq!(d["ca.crt"], ca);
        assert_eq!(d["tls"], "true");
        assert_eq!(d["amqpUrl"], "amqps://shop-api:pw@kb.messaging.svc:5671");
        assert_eq!(d["mqttUrl"], "mqtts://shop-api:pw@kb.messaging.svc:8883");
        // TLS with the system's roots: no CA of its own.
        let d = secret_data("shop-api", None, &broker(true, None));
        assert!(!d.contains_key("ca.crt"));
        assert_eq!(d["amqpUrl"], "amqps://kb.messaging.svc:5671");
    }

    #[test]
    fn a_plain_broker_gives_no_ca() {
        let d = secret_data("shop-api", Some("pw"), &broker(false, None));
        assert!(!d.contains_key("ca.crt"));
        assert_eq!(d["tls"], "false");
        assert_eq!(d["amqpUrl"], "amqp://shop-api:pw@kb.messaging.svc:5672");
        assert_eq!(d["mqttUrl"], "mqtt://shop-api:pw@kb.messaging.svc:1883");
    }
}
