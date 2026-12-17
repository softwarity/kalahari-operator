//! `status.conditions`: `Ready`, `Conflict`, `Error`, each with the
//! generation it describes.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::api::{Patch, PatchParams};
use kube::{Api, Resource};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::admin::AdminError;
use crate::error::Error;

/// How a reconciliation ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Applied on the broker.
    Ready(String),
    /// Another resource, or the broker's file, holds it.
    Conflict(String),
    /// Not applied: reason, message.
    Failed(&'static str, String),
}

impl From<&Error> for Outcome {
    fn from(e: &Error) -> Outcome {
        match e {
            Error::Admin(AdminError::Conflict(m)) => Outcome::Conflict(m.clone()),
            e => Outcome::Failed(e.reason(), e.to_string()),
        }
    }
}

fn condition(
    old: &[Condition],
    kind: &str,
    on: bool,
    reason: &str,
    message: &str,
    generation: Option<i64>,
) -> Condition {
    let status = if on { "True" } else { "False" };
    let since = old
        .iter()
        .find(|c| c.type_ == kind && c.status == status)
        .map(|c| c.last_transition_time.clone())
        .unwrap_or_else(|| Time(k8s_openapi::jiff::Timestamp::now()));
    Condition {
        type_: kind.into(),
        status: status.into(),
        reason: reason.into(),
        message: message.chars().take(1024).collect(),
        observed_generation: generation,
        last_transition_time: since,
    }
}

/// The three conditions for an outcome (a condition's transition time
/// kept while its status stays).
pub fn conditions(old: &[Condition], generation: Option<i64>, o: &Outcome) -> Vec<Condition> {
    let c = |k, on, r, m: &str| condition(old, k, on, r, m, generation);
    match o {
        Outcome::Ready(m) => vec![
            c("Ready", true, "Applied", m),
            c("Conflict", false, "NoConflict", ""),
            c("Error", false, "NoError", ""),
        ],
        Outcome::Conflict(m) => vec![
            c("Ready", false, "Conflict", m),
            c("Conflict", true, "Conflict", m),
            c("Error", false, "NoError", ""),
        ],
        Outcome::Failed(r, m) => vec![
            c("Ready", false, r, m),
            c("Conflict", false, "NoConflict", ""),
            c("Error", true, r, m),
        ],
    }
}

/// Writes `status` (merged into the resource's).
pub async fn patch<K>(api: &Api<K>, name: &str, status: Value) -> Result<(), Error>
where
    K: Resource + Clone + DeserializeOwned + std::fmt::Debug,
{
    api.patch_status(
        name,
        &PatchParams::default(),
        &Patch::Merge(serde_json::json!({ "status": status })),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transition_time_is_kept_while_the_status_stays() {
        let first = conditions(&[], Some(1), &Outcome::Ready("ok".into()));
        assert_eq!(first[0].status, "True");
        let again = conditions(&first, Some(2), &Outcome::Ready("ok".into()));
        assert_eq!(again[0].last_transition_time, first[0].last_transition_time);
        assert_eq!(again[0].observed_generation, Some(2));
        let conflict = conditions(&again, Some(2), &Outcome::Conflict("taken".into()));
        assert_eq!(conflict[1].type_, "Conflict");
        assert_eq!(conflict[1].status, "True");
        assert_eq!(conflict[0].reason, "Conflict");
        let failed = conditions(
            &conflict,
            Some(2),
            &Outcome::Failed("PolicyRefused", "no".into()),
        );
        assert_eq!(
            (failed[2].status.as_str(), failed[2].reason.as_str()),
            ("True", "PolicyRefused")
        );
    }
}
