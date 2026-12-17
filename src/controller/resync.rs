//! What brings every resource back to its broker: a broker that lost its
//! state (its `instance` changed: a new data directory, a restore), a
//! tenancy policy that changed; and the declarations whose resource is
//! gone (its finalizer removed by hand) removed from the broker.

use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::Sender;
use kube::{Api, ResourceExt};

use super::Ctx;
use crate::admin::{Admin, AdminError};
use crate::broker;
use crate::crd::{
    KalahariAddress, KalahariBroker, KalahariPermission, KalahariTenancyPolicy, KalahariUser,
};

/// How often each broker's instance is read.
const EVERY: Duration = Duration::from_secs(15);
/// Orphans are looked for every this many rounds.
const GC_ROUNDS: u32 = 20;

/// `k8s:<namespace>/<kind>/<name>/<uid>` → its parts.
pub fn parse_owner(owner: &str) -> Option<(&str, &str, &str, &str)> {
    let rest = owner.strip_prefix("k8s:")?;
    let mut p = rest.splitn(4, '/');
    Some((p.next()?, p.next()?, p.next()?, p.next()?))
}

fn tell(triggers: &mut [Sender<()>]) {
    for t in triggers.iter_mut() {
        let _ = t.try_send(());
    }
}

pub async fn run(ctx: Arc<Ctx>, mut triggers: Vec<Sender<()>>) {
    let mut policies = String::new();
    let mut round = 0u32;
    loop {
        tokio::time::sleep(EVERY).await;
        round += 1;
        // A policy added, changed or removed: everything is checked again.
        let p: Api<KalahariTenancyPolicy> = Api::all(ctx.client.clone());
        if let Ok(list) = p.list(&Default::default()).await {
            let mut v: Vec<String> = list
                .items
                .iter()
                .map(|p| {
                    format!(
                        "{}@{}",
                        p.name_any(),
                        p.resource_version().unwrap_or_default()
                    )
                })
                .collect();
            v.sort();
            let now = v.join(",");
            if now != policies {
                if round > 1 {
                    tracing::info!("tenancy policies changed: every resource checked again");
                    tell(&mut triggers);
                }
                policies = now;
            }
        }
        let brokers: Api<KalahariBroker> = Api::all(ctx.client.clone());
        let Ok(list) = brokers.list(&Default::default()).await else {
            continue;
        };
        for c in list.items {
            let ns = c.namespace().unwrap_or_default();
            let Ok(b) = broker::connect(&ctx.client, &ns, &c.spec, None).await else {
                continue;
            };
            let Ok(instance) = b.admin.instance().await else {
                continue;
            };
            // The instance last acknowledged is kept in the broker's status:
            // a change while the operator was away is seen too.
            let now = instance.to_string();
            let before = c.status.as_ref().and_then(|s| s.instance.clone());
            if before.as_deref() != Some(now.as_str()) {
                if let Some(before) = &before {
                    tracing::warn!(broker = %format!("{ns}/{}", c.name_any()), before, now, "broker instance changed: declaring everything again");
                    tell(&mut triggers);
                }
                let api: Api<KalahariBroker> = Api::namespaced(ctx.client.clone(), &ns);
                if let Err(e) = crate::status::patch(
                    &api,
                    &c.name_any(),
                    serde_json::json!({ "instance": now }),
                )
                .await
                {
                    tracing::warn!(error = %e, "broker instance not recorded");
                }
            }
            if round.is_multiple_of(GC_ROUNDS) {
                orphans(&ctx, &b.admin).await;
            }
        }
    }
}

/// Whether the resource an owner names still exists, with that uid.
async fn exists(ctx: &Ctx, ns: &str, kind: &str, name: &str, uid: &str) -> Option<bool> {
    let c = ctx.client.clone();
    let found = match kind {
        "KalahariAddress" => Api::<KalahariAddress>::namespaced(c, ns)
            .get_opt(name)
            .await
            .ok()?
            .and_then(|o| o.uid()),
        "KalahariUser" => Api::<KalahariUser>::namespaced(c, ns)
            .get_opt(name)
            .await
            .ok()?
            .and_then(|o| o.uid()),
        "KalahariPermission" => Api::<KalahariPermission>::namespaced(c, ns)
            .get_opt(name)
            .await
            .ok()?
            .and_then(|o| o.uid()),
        _ => return None,
    };
    Some(found.as_deref() == Some(uid))
}

/// Removes from the broker what resources that no longer exist declared
/// (an address only if its queues are empty).
async fn orphans(ctx: &Ctx, admin: &Admin) {
    let Ok(all) = admin.declared("k8s:").await else {
        return;
    };
    for (kind, list) in [
        ("addresses", "addresses"),
        ("users", "users"),
        ("grants", "grants"),
    ] {
        for o in all
            .get(list)
            .and_then(|l| l.as_array())
            .into_iter()
            .flatten()
        {
            let (Some(owner), Some(name)) = (
                o.get("owner").and_then(|x| x.as_str()),
                o.get("name").and_then(|x| x.as_str()),
            ) else {
                continue;
            };
            let Some((ns, k, n, uid)) = parse_owner(owner) else {
                continue;
            };
            if exists(ctx, ns, k, n, uid).await != Some(false) {
                continue;
            }
            match admin.delete(kind, name, owner, false, false).await {
                Ok(()) => tracing::info!(kind, name, owner, "removed: its resource is gone"),
                Err(AdminError::Conflict(m)) => {
                    tracing::warn!(kind, name, owner, reason = %m, "its resource is gone; kept")
                }
                Err(e) => tracing::warn!(kind, name, error = %e, "orphan not removed"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_are_read_back() {
        assert_eq!(
            parse_owner("k8s:shop/KalahariAddress/orders/1-2-3"),
            Some(("shop", "KalahariAddress", "orders", "1-2-3"))
        );
        assert_eq!(parse_owner("team-a"), None);
    }
}
