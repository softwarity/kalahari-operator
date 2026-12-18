//! The controllers, and what they share.

pub mod address;
pub mod broker;
pub mod divert;
pub mod permission;
pub mod resync;
pub mod user;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use k8s_openapi::api::core::v1::Namespace;
use kube::runtime::controller::Action;
use kube::{Api, Client, Resource, ResourceExt};
use serde_json::Value;

use crate::crd::{BrokerRef, KalahariTenancyPolicy};
use crate::error::Error;
use crate::tenancy::Scope;

/// The finalizer of every resource the operator declares in a broker.
pub const FINALIZER: &str = "kalahari.softwarity.io/declared";

/// What the controllers share.
pub struct Ctx {
    pub client: Client,
    /// Every resource is declared again this often.
    pub resync: Duration,
    /// The image of a deployed broker, unless its spec names one.
    pub default_image: String,
}

/// The owner marker of a resource on the broker:
/// `k8s:<namespace>/<kind>/<name>/<uid>`.
pub fn owner<K: Resource<DynamicType = ()>>(o: &K) -> String {
    format!(
        "k8s:{}/{}/{}/{}",
        o.meta().namespace.as_deref().unwrap_or_default(),
        K::kind(&()),
        o.meta().name.as_deref().unwrap_or_default(),
        o.meta().uid.as_deref().unwrap_or_default()
    )
}

/// `someKey` → `some_key`, in every object key of `v`.
pub fn snake(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| {
                    let mut s = String::with_capacity(k.len() + 4);
                    for c in k.chars() {
                        if c.is_ascii_uppercase() {
                            s.push('_');
                            s.push(c.to_ascii_lowercase());
                        } else {
                            s.push(c);
                        }
                    }
                    (s, snake(v))
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(snake).collect()),
        v => v,
    }
}

/// The tenancy policies, and the labels of a namespace.
pub struct Tenancy {
    policies: Vec<KalahariTenancyPolicy>,
    labels: BTreeMap<String, String>,
    namespace: String,
}

impl Tenancy {
    pub async fn load(client: &Client, namespace: &str) -> Result<Tenancy, Error> {
        let policies: Api<KalahariTenancyPolicy> = Api::all(client.clone());
        let namespaces: Api<Namespace> = Api::all(client.clone());
        let labels = namespaces
            .get_opt(namespace)
            .await?
            .map(|n| n.labels().clone())
            .unwrap_or_default();
        Ok(Tenancy {
            policies: policies.list(&Default::default()).await?.items,
            labels,
            namespace: namespace.to_owned(),
        })
    }

    /// The scope of a resource referring to `broker`, resolved as `b`.
    pub fn scope(&self, broker: &BrokerRef, b: &crate::broker::Broker) -> Scope<'_> {
        Scope::new(
            &self.policies,
            &self.namespace,
            &self.labels,
            broker,
            &b.namespace,
            &b.allowed_namespaces,
        )
    }
}

/// Whether `a` came before `b`: the older resource keeps what both claim
/// (by creation time, then by uid), so that declaring everything again
/// after a broker's loss gives it to the same one.
pub fn older<K: Resource>(a: &K, b: &K) -> bool {
    let key = |k: &K| {
        (
            k.meta().creation_timestamp.clone(),
            k.meta().uid.clone().unwrap_or_default(),
        )
    };
    key(a) < key(b)
}

/// Whether a resource's `Error` condition is set (refused by a policy,
/// invalid): it holds nothing on its broker.
pub fn failed(conditions: &[k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition]) -> bool {
    conditions
        .iter()
        .any(|c| c.type_ == "Error" && c.status == "True")
}

/// Same broker, as two resources of any namespaces refer to it.
pub fn same_broker(a: &BrokerRef, a_ns: &str, b: &BrokerRef, b_ns: &str) -> bool {
    a.name == b.name && a.namespace_or(a_ns) == b.namespace_or(b_ns)
}

/// Requeues a resource whose reconciliation failed outright (its status
/// could not even be written).
pub fn retry<K>(_: Arc<K>, e: &Error, _: Arc<Ctx>) -> Action {
    tracing::warn!(error = %e, "reconciliation failed");
    Action::requeue(Duration::from_secs(15))
}

/// The error a finalizer's run ended with.
pub fn unwrap_finalizer(e: kube::runtime::finalizer::Error<Error>) -> Error {
    use kube::runtime::finalizer::Error as F;
    match e {
        F::ApplyFailed(e) | F::CleanupFailed(e) => e,
        F::AddFinalizer(e) | F::RemoveFinalizer(e) => Error::Kube(e),
        other => Error::Invalid(other.to_string()),
    }
}

/// When to look again after an outcome.
pub fn next(ctx: &Ctx, ok: bool) -> Action {
    if ok {
        Action::requeue(ctx.resync)
    } else {
        Action::requeue(Duration::from_secs(20))
    }
}

/// Logs each reconciliation's result.
pub async fn drain<S, T, E>(s: S, what: &'static str)
where
    S: futures::Stream<Item = Result<T, E>>,
    T: std::fmt::Debug,
    E: std::fmt::Display,
{
    s.for_each(|r| async move {
        match r {
            Ok(o) => tracing::debug!(controller = what, object = ?o, "reconciled"),
            Err(e) => tracing::debug!(controller = what, error = %e, "reconcile"),
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_snake_case() {
        let v = snake(
            serde_json::json!({ "deadLetterAddress": "DLA", "queues": [{ "maxConsumers": 2 }] }),
        );
        assert_eq!(
            v,
            serde_json::json!({ "dead_letter_address": "DLA", "queues": [{ "max_consumers": 2 }] })
        );
    }
}
