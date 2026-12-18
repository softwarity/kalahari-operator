//! `KalahariDivert`: declared on its broker as a divert named
//! `<namespace>.<name>`, owned by the resource; removed with it. A
//! namespace declares a divert only if it may declare both its addresses.

use std::sync::Arc;

use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, ResourceExt};
use serde_json::{Value, json};

use super::{Ctx, FINALIZER, Tenancy, next, owner};
use crate::broker;
use crate::crd::KalahariDivert;
use crate::error::Error;
use crate::status::{self, Outcome, conditions};
use crate::tenancy::Scope;

/// The body of `PUT /api/v1/declared/diverts/{name}`.
pub fn body(o: &KalahariDivert) -> Value {
    let s = &o.spec;
    let mut v = json!({
        "owner": owner(o),
        "address": s.address,
        "forwarding_address": s.forwarding_address,
        "exclusive": s.exclusive,
    });
    if let Some(f) = &s.filter {
        v["filter"] = f.clone().into();
    }
    v
}

/// Both addresses within what the namespace may declare.
pub fn allowed(o: &KalahariDivert, scope: &Scope) -> Result<(), String> {
    scope.address(&o.spec.address)?;
    scope.address(&o.spec.forwarding_address)
}

async fn declare(o: &KalahariDivert, ctx: &Ctx) -> Result<Outcome, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await?;
    let t = Tenancy::load(&ctx.client, &ns).await?;
    allowed(o, &t.scope(&o.spec.broker_ref, &b)).map_err(Error::Policy)?;
    let v = b.admin.put("diverts", &o.divert(), &body(o)).await?;
    if v.get("status").and_then(|s| s.as_str()) == Some("conflict") {
        return Ok(Outcome::Conflict(
            v.get("reason")
                .and_then(|r| r.as_str())
                .unwrap_or("set aside by the broker")
                .to_owned(),
        ));
    }
    Ok(Outcome::Ready(format!(
        "divert {} declared on {}/{}",
        o.divert(),
        b.namespace,
        o.spec.broker_ref.name
    )))
}

async fn apply(
    o: Arc<KalahariDivert>,
    ctx: &Ctx,
    api: &Api<KalahariDivert>,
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
            "divert": o.divert(),
        }),
    )
    .await?;
    Ok(next(ctx, matches!(out, Outcome::Ready(_))))
}

async fn cleanup(o: Arc<KalahariDivert>, ctx: &Ctx) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = match broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await {
        // The broker is gone: nothing left to remove.
        Err(Error::BrokerNotFound(_)) => return Ok(Action::await_change()),
        r => r?,
    };
    // Another owner's divert of that name (the broker's file, say) is not
    // this resource's to remove.
    match b
        .admin
        .delete("diverts", &o.divert(), &owner(&*o), false, false)
        .await
    {
        Ok(()) | Err(crate::admin::AdminError::Conflict(_)) => Ok(Action::await_change()),
        Err(e) => Err(e.into()),
    }
}

pub async fn reconcile(o: Arc<KalahariDivert>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let api: Api<KalahariDivert> = Api::namespaced(ctx.client.clone(), &ns);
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
    use std::collections::BTreeMap;

    use super::*;
    use crate::crd::{
        BrokerRef, GrantRule, KalahariDivertSpec, KalahariTenancyPolicy, KalahariTenancyPolicySpec,
    };

    fn divert(address: &str, forwarding: &str) -> KalahariDivert {
        let mut d = KalahariDivert::new(
            "invoices",
            KalahariDivertSpec {
                broker_ref: BrokerRef {
                    name: "kalahari".into(),
                    namespace: Some("messaging".into()),
                },
                address: address.into(),
                forwarding_address: forwarding.into(),
                exclusive: true,
                filter: Some("kind = 'invoice'".into()),
            },
        );
        d.metadata.namespace = Some("shop".into());
        d.metadata.uid = Some("u1".into());
        d
    }

    #[test]
    fn the_body_speaks_the_brokers_keys() {
        let d = divert("shop.inbound", "shop.invoices");
        assert_eq!(d.divert(), "shop.invoices");
        let b = body(&d);
        assert_eq!(b["owner"], "k8s:shop/KalahariDivert/invoices/u1");
        assert_eq!(b["address"], "shop.inbound");
        assert_eq!(b["forwarding_address"], "shop.invoices");
        assert_eq!(b["exclusive"], true);
        assert_eq!(b["filter"], "kind = 'invoice'");
    }

    fn policy(addresses: &[&str]) -> KalahariTenancyPolicy {
        KalahariTenancyPolicy::new(
            "p",
            KalahariTenancyPolicySpec {
                namespaces: vec!["shop".into()],
                namespace_selector: None,
                brokers: vec![],
                addresses: addresses.iter().map(|a| a.to_string()).collect(),
                users: vec![],
                certificate_subjects: vec![],
                grants: vec![GrantRule {
                    addresses: vec!["shop.#".into()],
                    permissions: vec![crate::crd::Permission::Consume],
                }],
            },
        )
    }

    /// Whether namespace `ns` (policies `all`, the broker's
    /// `allowedNamespaces` `allowed`) may declare a divert between them.
    fn may(ns: &str, all: &[KalahariTenancyPolicy], allowed: &[&str], a: &str, f: &str) -> bool {
        let mut d = divert(a, f);
        d.metadata.namespace = Some(ns.into());
        let allowed: Vec<String> = allowed.iter().map(|s| s.to_string()).collect();
        let scope = Scope::new(
            all,
            ns,
            &BTreeMap::new(),
            &d.spec.broker_ref,
            "messaging",
            &allowed,
        );
        allowed_ok(&d, &scope)
    }

    fn allowed_ok(d: &KalahariDivert, scope: &Scope) -> bool {
        allowed(d, scope).is_ok()
    }

    #[test]
    fn a_divert_needs_both_addresses() {
        let shop = [policy(&["shop.#"])];
        // Both covered by the namespace's policy.
        assert!(may("shop", &shop, &[], "shop.inbound", "shop.invoices"));
        // Its source, or its target, outside: refused either way.
        assert!(!may("shop", &shop, &[], "billing.inbound", "shop.invoices"));
        assert!(!may("shop", &shop, &[], "shop.inbound", "billing.invoices"));
        // Two policies, each covering one: allowed (their union).
        let two = [policy(&["shop.#"]), policy(&["audit.shop"])];
        assert!(may("shop", &two, &[], "shop.inbound", "audit.shop"));
        // No policy: refused; the broker's allowedNamespaces or its own
        // namespace: anything.
        assert!(!may("shop", &[], &[], "shop.inbound", "shop.invoices"));
        assert!(may("shop", &[], &["shop"], "billing.a", "audit.b"));
        assert!(may("messaging", &[], &[], "billing.a", "audit.b"));
        // The reason names the address refused.
        let d = divert("shop.inbound", "billing.invoices");
        let scope = Scope::new(
            &shop,
            "shop",
            &BTreeMap::new(),
            &d.spec.broker_ref,
            "messaging",
            &[],
        );
        assert!(
            allowed(&d, &scope)
                .unwrap_err()
                .contains("billing.invoices")
        );
    }
}
