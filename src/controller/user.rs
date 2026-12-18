//! `KalahariUser`: a user declared on its broker, with a generated password
//! kept in a Secret the resource owns (or a certificate subject); its role
//! is `k8s:<username>`, which `KalahariPermission` grants name.

use std::collections::BTreeMap;
use std::sync::Arc;

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use kube::api::{DeleteParams, Patch, PatchParams, Preconditions};
use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, Resource, ResourceExt};
use serde_json::{Value, json};

use super::{Ctx, FINALIZER, Tenancy, next, owner};
use crate::admin::AdminError;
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

/// The password to declare: the one the user's Secret already holds for
/// this user name, else a new one; none for a certificate.
pub fn kept_password(
    existing: Option<&Secret>,
    username: &str,
    auth: Authentication,
) -> Option<String> {
    match auth {
        Authentication::Certificate => None,
        Authentication::Password => Some(
            existing
                .filter(|s| text(s, "username").as_deref() == Some(username))
                .and_then(|s| text(s, "password"))
                .unwrap_or_else(password),
        ),
    }
}

/// How the broker answered a user's declaration: applied, or set aside
/// (`409`, or a `conflict` status: the broker's file or another owner
/// holds the name) with its reason.
pub fn put_outcome(r: Result<Value, AdminError>, username: &str) -> Result<Outcome, Error> {
    match r {
        Ok(v) if v.get("status").and_then(|s| s.as_str()) == Some("conflict") => {
            Ok(Outcome::Conflict(
                v.get("reason")
                    .and_then(|r| r.as_str())
                    .unwrap_or("set aside by the broker")
                    .to_owned(),
            ))
        }
        Ok(_) => Ok(Outcome::Ready(format!("user {username} declared"))),
        Err(AdminError::Conflict(m)) => Ok(Outcome::Conflict(m)),
        Err(e) => Err(e.into()),
    }
}

/// What becomes of the user's Secret after an outcome.
#[derive(Debug, PartialEq, Eq)]
pub enum SecretFate {
    /// The broker applied the user: its credentials are written.
    Write,
    /// The name is held by another (the broker's file, an older resource):
    /// credentials that would not sign in are not left for a pod to use.
    Remove,
    /// Not declared this time (refused by a policy, the broker unreachable…):
    /// whatever the broker holds of the user stays, and so does its Secret.
    Keep,
}

pub fn secret_fate(out: &Outcome) -> SecretFate {
    match out {
        Outcome::Ready(_) => SecretFate::Write,
        Outcome::Conflict(_) => SecretFate::Remove,
        Outcome::Failed(..) => SecretFate::Keep,
    }
}

/// The user's Secret, if any; an error if it is not this resource's.
async fn own_secret(o: &KalahariUser, secrets: &Api<Secret>) -> Result<Option<Secret>, Error> {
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
    Ok(existing)
}

/// Writes the user's Secret (owned by the resource) with `password`.
async fn write_secret(
    o: &KalahariUser,
    secrets: &Api<Secret>,
    b: &Broker,
    password: Option<&str>,
) -> Result<(), Error> {
    let ns = o.namespace().unwrap_or_default();
    let name = o.secret_name();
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
        "stringData": secret_data(&o.username(), password, b),
    });
    secrets
        .patch(
            &name,
            &PatchParams::apply(MANAGER).force(),
            &Patch::Apply(&secret),
        )
        .await?;
    Ok(())
}

/// Applies an outcome's [`SecretFate`] to the user's Secret.
async fn settle_secret(
    o: &KalahariUser,
    secrets: &Api<Secret>,
    existing: Option<&Secret>,
    b: &Broker,
    out: &Outcome,
    password: Option<&str>,
) -> Result<(), Error> {
    match secret_fate(out) {
        SecretFate::Write => write_secret(o, secrets, b, password).await,
        SecretFate::Remove => {
            // Only the Secret seen as this resource's (the same uid).
            let Some(uid) = existing.and_then(|s| s.uid()) else {
                return Ok(());
            };
            let dp = DeleteParams {
                preconditions: Some(Preconditions {
                    uid: Some(uid),
                    resource_version: None,
                }),
                ..Default::default()
            };
            match secrets.delete(&o.secret_name(), &dp).await {
                Ok(_) => Ok(()),
                // Gone already, or no longer the one seen (precondition).
                Err(kube::Error::Api(e)) if e.code == 404 || e.code == 409 => Ok(()),
                Err(e) => Err(e.into()),
            }
        }
        SecretFate::Keep => Ok(()),
    }
}

async fn declare(o: &KalahariUser, ctx: &Ctx) -> Result<Outcome, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await?;
    let t = Tenancy::load(&ctx.client, &ns).await?;
    let scope = t.scope(&o.spec.broker_ref, &b);
    let username = o.username();
    scope.user(&username).map_err(Error::Policy)?;
    if let Some(s) = &o.spec.certificate_subject {
        scope.subject(s).map_err(Error::Policy)?;
    }
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), &ns);
    let existing = own_secret(o, &secrets).await?;
    // An older resource with the same user name keeps it.
    let all: Api<KalahariUser> = Api::all(ctx.client.clone());
    let mut out = None;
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
            out = Some(Outcome::Conflict(format!(
                "user {username} is declared by KalahariUser {other_ns}/{}",
                other.name_any()
            )));
            break;
        }
    }
    // The Secret is written only once the broker has applied the user
    // with its password.
    let password = kept_password(existing.as_ref(), &username, o.spec.authentication);
    let out = match out {
        Some(out) => out,
        None => put_outcome(
            b.admin
                .put("users", &username, &body(o, password.as_deref()))
                .await,
            &username,
        )?,
    };
    settle_secret(
        o,
        &secrets,
        existing.as_ref(),
        &b,
        &out,
        password.as_deref(),
    )
    .await?;
    Ok(out)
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

    fn secret(username: &str, password: &str) -> Secret {
        Secret {
            data: Some(BTreeMap::from([
                ("username".into(), ByteString(username.into())),
                ("password".into(), ByteString(password.into())),
            ])),
            ..Default::default()
        }
    }

    #[test]
    fn the_secrets_password_is_kept_for_its_user_name() {
        let s = secret("shop-api", "kept");
        let p = |e, u, a| kept_password(e, u, a);
        assert_eq!(
            p(Some(&s), "shop-api", Authentication::Password).as_deref(),
            Some("kept")
        );
        let renamed = p(Some(&s), "shop-other", Authentication::Password).unwrap();
        assert_ne!(renamed, "kept", "another user name: a new password");
        assert_eq!(renamed.len(), 32);
        assert_eq!(
            p(None, "shop-api", Authentication::Password).unwrap().len(),
            32
        );
        assert_eq!(p(Some(&s), "shop-api", Authentication::Certificate), None);
    }

    #[test]
    fn the_brokers_answer_is_the_outcome() {
        let applied = put_outcome(Ok(json!({ "status": "applied" })), "shop-api").unwrap();
        assert!(matches!(applied, Outcome::Ready(_)));
        let file = "user shop-api is declared in the configuration file";
        assert_eq!(
            put_outcome(Err(AdminError::Conflict(file.into())), "shop-api").unwrap(),
            Outcome::Conflict(file.into())
        );
        assert_eq!(
            put_outcome(
                Ok(json!({ "status": "conflict", "reason": file })),
                "shop-api"
            )
            .unwrap(),
            Outcome::Conflict(file.into())
        );
        assert!(put_outcome(Err(AdminError::Unreachable("down".into())), "shop-api").is_err());
    }

    #[test]
    fn a_secret_only_for_a_user_the_broker_applied() {
        assert_eq!(secret_fate(&Outcome::Ready("ok".into())), SecretFate::Write);
        // The name is the file's or an older resource's: no Secret whose
        // credentials would not sign in.
        assert_eq!(
            secret_fate(&Outcome::Conflict("in the file".into())),
            SecretFate::Remove
        );
        // Refused, unreachable: what the broker holds, and the Secret, stay.
        assert_eq!(
            secret_fate(&Outcome::Failed("PolicyRefused", "no".into())),
            SecretFate::Keep
        );
        assert_eq!(
            secret_fate(&Outcome::Failed("BrokerUnreachable", "down".into())),
            SecretFate::Keep
        );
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
