//! `KalahariBroker`: whether its admin API answers, and its instance.

use std::sync::Arc;
use std::time::Duration;

use kube::runtime::controller::Action;
use kube::{Api, ResourceExt};
use serde_json::json;

use super::Ctx;
use crate::broker;
use crate::crd::KalahariBroker;
use crate::error::Error;
use crate::status::{self, Outcome, conditions};

pub async fn reconcile(o: Arc<KalahariBroker>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let ns = o.namespace().unwrap_or_default();
    let api: Api<KalahariBroker> = Api::namespaced(ctx.client.clone(), &ns);
    let (out, instance) = match broker::connect(&ctx.client, &ns, &o.spec, None).await {
        Ok(b) => match b.admin.instance().await {
            Ok(i) => (
                Outcome::Ready(format!("{} answers", b.admin.base())),
                Some(i.to_string()),
            ),
            Err(e) => (Outcome::from(&Error::Admin(e)), None),
        },
        Err(Error::Kube(e)) => return Err(Error::Kube(e)),
        Err(e) => (Outcome::from(&e), None),
    };
    let generation = o.metadata.generation;
    let old = o
        .status
        .as_ref()
        .map(|s| s.common.conditions.clone())
        .unwrap_or_default();
    let mut st = json!({
        "observedGeneration": generation,
        "conditions": conditions(&old, generation, &out),
    });
    if let Some(i) = instance {
        st["instance"] = i.into();
    }
    status::patch(&api, &o.name_any(), st).await?;
    Ok(Action::requeue(Duration::from_secs(
        if matches!(out, Outcome::Ready(_)) {
            60
        } else {
            15
        },
    )))
}
