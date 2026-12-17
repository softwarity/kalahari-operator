//! `KalahariPermission`: one grant per address pattern of each rule, on its
//! broker, giving the roles of the users it names the permissions of the
//! rule. Grants it no longer makes are removed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, Resource, ResourceExt};
use serde_json::{Value, json};

use super::{Ctx, FINALIZER, Tenancy, next, owner};
use crate::admin::Admin;
use crate::broker;
use crate::crd::{KalahariPermission, KalahariUser, user_role};
use crate::error::Error;
use crate::status::{self, Outcome, conditions};

/// The grants of a permission: name → body, given the users' roles.
pub fn grants(o: &KalahariPermission, roles: &[String]) -> BTreeMap<String, Value> {
    let ns = o.namespace().unwrap_or_default();
    let name = o.name_any();
    let mut out = BTreeMap::new();
    for (i, rule) in o.spec.rules.iter().enumerate() {
        for (j, pattern) in rule.addresses.iter().enumerate() {
            let mut g = json!({ "owner": owner(o), "match": pattern });
            for p in &rule.permissions {
                g[p.broker_key()] = json!(roles);
            }
            out.insert(format!("{ns}.{name}.{i}.{j}"), g);
        }
    }
    out
}

/// The names of the grants an owner has on the broker.
async fn granted(admin: &Admin, owner: &str) -> Result<BTreeSet<String>, Error> {
    let v = admin.declared(owner).await?;
    Ok(v.get("grants")
        .and_then(|g| g.as_array())
        .into_iter()
        .flatten()
        .filter(|g| g.get("owner").and_then(|o| o.as_str()) == Some(owner))
        .filter_map(|g| g.get("name").and_then(|n| n.as_str()).map(str::to_owned))
        .collect())
}

async fn declare(o: &KalahariPermission, ctx: &Ctx) -> Result<Outcome, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await?;
    let t = Tenancy::load(&ctx.client, &ns).await?;
    let scope = t.scope(&o.spec.broker_ref, &b.namespace);
    for rule in &o.spec.rules {
        for a in &rule.addresses {
            for p in &rule.permissions {
                scope.grant(a, *p).map_err(Error::Policy)?;
            }
        }
    }
    // The users, of this namespace and this broker.
    let users: Api<KalahariUser> = Api::namespaced(ctx.client.clone(), &ns);
    let mut roles = Vec::new();
    for u in &o.spec.users {
        let user = users
            .get_opt(u)
            .await?
            .ok_or_else(|| Error::NotReady(format!("KalahariUser {u} not found")))?;
        if user.spec.broker_ref.name != o.spec.broker_ref.name
            || user.spec.broker_ref.namespace_or(&ns) != o.spec.broker_ref.namespace_or(&ns)
        {
            return Err(Error::Invalid(format!(
                "KalahariUser {u} is declared in another broker"
            )));
        }
        roles.push(user_role(&user.username()));
    }
    let me = owner(o);
    let wanted = grants(o, &roles);
    for (name, g) in &wanted {
        b.admin.put("grants", name, g).await?;
    }
    for stale in granted(&b.admin, &me).await? {
        if !wanted.contains_key(&stale) {
            b.admin.delete("grants", &stale, &me, false, false).await?;
        }
    }
    Ok(Outcome::Ready(format!(
        "{} grant(s) declared",
        wanted.len()
    )))
}

async fn apply(
    o: Arc<KalahariPermission>,
    ctx: &Ctx,
    api: &Api<KalahariPermission>,
) -> Result<Action, Error> {
    let out = match declare(&o, ctx).await {
        Ok(out) => out,
        Err(Error::Kube(e)) => return Err(Error::Kube(e)),
        Err(e) => Outcome::from(&e),
    };
    let generation = o.meta().generation;
    let old = o
        .status
        .as_ref()
        .map(|s| s.conditions.clone())
        .unwrap_or_default();
    status::patch(
        api,
        &o.name_any(),
        json!({
            "observedGeneration": generation,
            "conditions": conditions(&old, generation, &out),
        }),
    )
    .await?;
    Ok(next(ctx, matches!(out, Outcome::Ready(_))))
}

async fn cleanup(o: Arc<KalahariPermission>, ctx: &Ctx) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let b = match broker::resolve(&ctx.client, &o.spec.broker_ref, &ns).await {
        Err(Error::BrokerNotFound(_)) => return Ok(Action::await_change()),
        r => r?,
    };
    let me = owner(&*o);
    for g in granted(&b.admin, &me).await? {
        b.admin.delete("grants", &g, &me, false, false).await?;
    }
    Ok(Action::await_change())
}

pub async fn reconcile(o: Arc<KalahariPermission>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let api: Api<KalahariPermission> = Api::namespaced(ctx.client.clone(), &ns);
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
    use crate::crd::{BrokerRef, KalahariPermissionSpec, Permission, PermissionRule};

    #[test]
    fn one_grant_per_pattern_of_each_rule() {
        let mut p = KalahariPermission::new(
            "app",
            KalahariPermissionSpec {
                broker_ref: BrokerRef {
                    name: "k".into(),
                    namespace: None,
                },
                users: vec!["api".into()],
                rules: vec![
                    PermissionRule {
                        addresses: vec!["shop.orders".into(), "shop.events.#".into()],
                        permissions: vec![Permission::Send, Permission::Consume],
                    },
                    PermissionRule {
                        addresses: vec!["catalog.events".into()],
                        permissions: vec![Permission::CreateNonDurableQueue],
                    },
                ],
            },
        );
        p.metadata.namespace = Some("shop".into());
        let g = grants(&p, &["k8s:shop-api".into()]);
        let names: Vec<&str> = g.keys().map(String::as_str).collect();
        assert_eq!(names, ["shop.app.0.0", "shop.app.0.1", "shop.app.1.0"]);
        assert_eq!(g["shop.app.0.1"]["match"], "shop.events.#");
        assert_eq!(g["shop.app.0.0"]["send"], json!(["k8s:shop-api"]));
        assert_eq!(
            g["shop.app.1.0"]["create_non_durable_queue"],
            json!(["k8s:shop-api"])
        );
        assert!(g["shop.app.1.0"].get("send").is_none());
    }
}
