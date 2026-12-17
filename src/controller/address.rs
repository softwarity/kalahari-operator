//! `KalahariAddress`: declared on its broker as an address with its queues
//! and settings, owned by the resource; removed as its `deletionPolicy`
//! says.

use std::sync::Arc;

use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, Resource, ResourceExt};
use serde_json::{Value, json};

use super::{Ctx, FINALIZER, Tenancy, next, owner, snake};
use crate::admin::AdminError;
use crate::broker;
use crate::crd::{DeletionPolicy, KalahariAddress};
use crate::error::Error;
use crate::status::{self, Outcome, conditions};

/// The body of `PUT /api/v1/declared/addresses/{address}`.
pub fn body(o: &KalahariAddress) -> Value {
    let s = &o.spec;
    let mut v = json!({
        "owner": owner(o),
        "routing": s.routing.iter().map(|r| r.as_str()).collect::<Vec<_>>(),
        "shared": s.shared,
        "queues": snake(serde_json::to_value(&s.queues).unwrap_or_default()),
    });
    if let Some(settings) = &s.settings {
        v["settings"] = snake(serde_json::to_value(settings).unwrap_or_default());
    }
    v
}

/// Checks the address against the tenancy policies: its name, its queues,
/// where its dead letters and expired messages go.
async fn allowed(o: &KalahariAddress, ctx: &Ctx, broker_namespace: &str) -> Result<(), Error> {
    let ns = o.namespace().unwrap_or_default();
    let t = Tenancy::load(&ctx.client, &ns).await?;
    let scope = t.scope(&o.spec.broker_ref, broker_namespace);
    let mut names = vec![o.address()];
    names.extend(o.spec.queues.iter().map(|q| q.name.clone()));
    if let Some(s) = &o.spec.settings {
        names.extend(s.dead_letter_address.clone());
        names.extend(s.expiry_address.clone());
    }
    for n in names {
        scope.address(&n).map_err(Error::Policy)?;
    }
    Ok(())
}

async fn declare(o: &KalahariAddress, ctx: &Ctx) -> Result<Outcome, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await?;
    allowed(o, ctx, &b.namespace).await?;
    // An older resource claiming the address, unless both share it: it
    // keeps it (even after the broker lost both declarations).
    let all: Api<KalahariAddress> = Api::all(ctx.client.clone());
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
            && other.address() == o.address()
            && super::same_broker(&other.spec.broker_ref, &other_ns, &o.spec.broker_ref, &ns)
            && !(other.spec.shared && o.spec.shared)
            && super::older(&other, o)
        {
            return Ok(Outcome::Conflict(format!(
                "address {} is declared by KalahariAddress {other_ns}/{} (both must say shared to declare it together)",
                o.address(),
                other.name_any()
            )));
        }
    }
    let v = b.admin.put("addresses", &o.address(), &body(o)).await?;
    if v.get("status").and_then(|s| s.as_str()) == Some("conflict") {
        return Ok(Outcome::Conflict(
            v.get("reason")
                .and_then(|r| r.as_str())
                .unwrap_or("set aside by the broker")
                .to_owned(),
        ));
    }
    Ok(Outcome::Ready(format!(
        "address {} declared on {}/{}",
        o.address(),
        b.namespace,
        o.spec.broker_ref.name
    )))
}

async fn apply(
    o: Arc<KalahariAddress>,
    ctx: &Ctx,
    api: &Api<KalahariAddress>,
) -> Result<Action, Error> {
    let out = match declare(&o, ctx).await {
        Ok(out) => out,
        Err(Error::Kube(e)) => return Err(Error::Kube(e)),
        Err(e) => Outcome::from(&e),
    };
    let generation = o.metadata.generation;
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
            "address": o.address(),
        }),
    )
    .await?;
    Ok(next(ctx, matches!(out, Outcome::Ready(_))))
}

async fn cleanup(
    o: Arc<KalahariAddress>,
    ctx: &Ctx,
    api: &Api<KalahariAddress>,
) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = match broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await {
        // The broker is gone: nothing left to remove.
        Err(Error::BrokerNotFound(_)) => return Ok(Action::await_change()),
        r => r?,
    };
    let (force, retain) = match o.spec.deletion_policy {
        DeletionPolicy::Retain => (false, true),
        DeletionPolicy::DeleteIfEmpty => (false, false),
        DeletionPolicy::Delete => (true, false),
    };
    match b
        .admin
        .delete("addresses", &o.address(), &owner(&*o), force, retain)
        .await
    {
        Ok(()) => Ok(Action::await_change()),
        Err(AdminError::Conflict(m)) => {
            let generation = o.metadata.generation;
            let old = o
                .status
                .as_ref()
                .map(|s| s.common.conditions.clone())
                .unwrap_or_default();
            let out = Outcome::Failed("DeletionWaiting", m.clone());
            status::patch(
                api,
                &o.name_any(),
                json!({ "conditions": conditions(&old, generation, &out) }),
            )
            .await?;
            Err(Error::Waiting(m))
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn reconcile(o: Arc<KalahariAddress>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let api: Api<KalahariAddress> = Api::namespaced(ctx.client.clone(), &ns);
    finalizer(&api, FINALIZER, o, |ev| async {
        match ev {
            Event::Apply(o) => apply(o, &ctx, &api).await,
            Event::Cleanup(o) => cleanup(o, &ctx, &api).await,
        }
    })
    .await
    .map_err(super::unwrap_finalizer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::{AddressSettings, BrokerRef, KalahariAddressSpec, QueueSpec, Routing};

    #[test]
    fn the_body_speaks_the_brokers_keys() {
        let mut a = KalahariAddress::new(
            "orders",
            KalahariAddressSpec {
                broker_ref: BrokerRef {
                    name: "kalahari".into(),
                    namespace: None,
                },
                address: Some("shop.orders".into()),
                routing: vec![Routing::Anycast],
                queues: vec![QueueSpec {
                    name: "shop.orders".into(),
                    max_consumers: Some(2),
                    ..Default::default()
                }],
                settings: Some(AddressSettings {
                    dead_letter_address: Some("shop.dla".into()),
                    max_delivery_attempts: Some(5),
                    ..Default::default()
                }),
                shared: false,
                deletion_policy: Default::default(),
            },
        );
        a.metadata.namespace = Some("shop".into());
        a.metadata.uid = Some("u1".into());
        let b = body(&a);
        assert_eq!(b["owner"], "k8s:shop/KalahariAddress/orders/u1");
        assert_eq!(b["routing"], json!(["anycast"]));
        assert_eq!(b["queues"][0]["max_consumers"], 2);
        assert_eq!(b["settings"]["dead_letter_address"], "shop.dla");
        assert_eq!(b["settings"]["max_delivery_attempts"], 5);
    }
}
