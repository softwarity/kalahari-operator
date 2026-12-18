//! Leader election: of the operator's replicas, only the one holding a
//! `coordination.k8s.io` Lease reconciles; the others wait to take it over.
//!
//! ```text
//!  follower  every 2 s: the lease is free, or its holder has not renewed it
//!            for 15 s → take it (a write conditioned on its resourceVersion:
//!            of two replicas trying at once, one wins)
//!  leader    every 5 s: renew it; not renewed for 10 s, or taken by another
//!            → stop reconciling and exit (restarted, it waits as a follower)
//!  shutdown  the leader releases the lease: another takes over at once
//! ```

use std::time::Duration;

use k8s_openapi::api::coordination::v1::{Lease, LeaseSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::MicroTime;
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use kube::api::{ObjectMeta, PostParams};
use kube::{Api, Client};

/// A lease not renewed for this long is free to take.
pub const LEASE_DURATION: Duration = Duration::from_secs(15);
/// The leader renews this often…
pub const RENEW_PERIOD: Duration = Duration::from_secs(5);
/// …and gives up leadership when it could not for this long.
pub const RENEW_DEADLINE: Duration = Duration::from_secs(10);
/// A follower looks at the lease this often.
pub const RETRY_PERIOD: Duration = Duration::from_secs(2);

/// What to do with the lease as it stands.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// None yet: create it, held.
    Create,
    /// Free or expired: take it over.
    Take,
    /// Held by this replica: renew it.
    Renew,
    /// Held by another, still renewed.
    Wait(String),
}

fn holder(l: &Lease) -> Option<&str> {
    l.spec
        .as_ref()
        .and_then(|s| s.holder_identity.as_deref())
        .filter(|h| !h.is_empty())
}

/// What `me` does with `lease` at `now`.
pub fn step(lease: Option<&Lease>, me: &str, now: Timestamp) -> Step {
    let Some(l) = lease else {
        return Step::Create;
    };
    let Some(h) = holder(l) else {
        return Step::Take;
    };
    if h == me {
        return Step::Renew;
    }
    let spec = l.spec.as_ref();
    let renewed = spec.and_then(|s| s.renew_time.as_ref().or(s.acquire_time.as_ref()));
    let duration = spec
        .and_then(|s| s.lease_duration_seconds)
        .map(|s| SignedDuration::from_secs(s.into()))
        .unwrap_or(SignedDuration::from_secs(LEASE_DURATION.as_secs() as i64));
    match renewed {
        Some(MicroTime(t)) if now.duration_since(*t) <= duration => Step::Wait(h.to_owned()),
        _ => Step::Take,
    }
}

/// The lease held by `me` from `now`: renewed, or taken over (a new
/// acquisition, one more transition).
pub fn held(lease: Option<Lease>, name: &str, me: &str, now: Timestamp) -> Lease {
    let mut l = lease.unwrap_or_else(|| Lease {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            ..Default::default()
        },
        spec: None,
    });
    let renewal = holder(&l) == Some(me);
    let spec = l.spec.get_or_insert_with(LeaseSpec::default);
    if !renewal {
        spec.acquire_time = Some(MicroTime(now));
        spec.lease_transitions = Some(spec.lease_transitions.map_or(0, |t| t + 1));
    }
    spec.holder_identity = Some(me.to_owned());
    spec.lease_duration_seconds = Some(LEASE_DURATION.as_secs() as i32);
    spec.renew_time = Some(MicroTime(now));
    l
}

/// One replica's part in the election.
pub struct Elector {
    api: Api<Lease>,
    name: String,
    identity: String,
}

impl Elector {
    /// The lease `name` in `namespace`, as `identity`.
    pub fn new(client: Client, namespace: &str, name: &str, identity: &str) -> Elector {
        Elector {
            api: Api::namespaced(client, namespace),
            name: name.to_owned(),
            identity: identity.to_owned(),
        }
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// One look at the lease: whether this replica holds it afterwards
    /// (`None`), or which holds it (empty: another replica wrote it in
    /// between).
    async fn attempt(&self) -> Result<Option<String>, kube::Error> {
        let current = self.api.get_opt(&self.name).await?;
        let now = Timestamp::now();
        let s = step(current.as_ref(), &self.identity, now);
        if let Step::Wait(h) = s {
            return Ok(Some(h));
        }
        let lease = held(current, &self.name, &self.identity, now);
        let written = match s {
            Step::Create => self.api.create(&PostParams::default(), &lease).await,
            _ => {
                self.api
                    .replace(&self.name, &PostParams::default(), &lease)
                    .await
            }
        };
        match written {
            Ok(_) => {
                if s != Step::Renew {
                    tracing::info!(lease = %self.name, identity = %self.identity, "leader: lease acquired");
                }
                Ok(None)
            }
            Err(kube::Error::Api(e)) if e.code == 409 => Ok(Some(String::new())),
            Err(e) => Err(e),
        }
    }

    /// Waits until this replica holds the lease.
    pub async fn acquire(&self) {
        let mut said = None;
        loop {
            match self.attempt().await {
                Ok(None) => return,
                Ok(Some(h)) => {
                    if !h.is_empty() && said.as_ref() != Some(&h) {
                        tracing::info!(lease = %self.name, holder = %h, "follower: waiting for the lease");
                        said = Some(h);
                    }
                }
                Err(e) => tracing::warn!(lease = %self.name, error = %e, "lease"),
            }
            tokio::time::sleep(RETRY_PERIOD).await;
        }
    }

    /// Renews the lease while this replica holds it; returns once it no
    /// longer does (taken by another, or not renewed in time).
    pub async fn hold(&self) {
        let mut renewed = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(RENEW_PERIOD).await;
            let e = match tokio::time::timeout(RENEW_PERIOD, self.attempt()).await {
                Ok(Ok(None)) => {
                    renewed = tokio::time::Instant::now();
                    continue;
                }
                Ok(Ok(Some(h))) if !h.is_empty() => {
                    tracing::error!(lease = %self.name, holder = %h, "leadership lost: the lease is another's");
                    return;
                }
                Ok(Ok(Some(_))) => "written by another replica in between".to_owned(),
                Ok(Err(e)) => e.to_string(),
                Err(_) => "the API server did not answer in time".to_owned(),
            };
            tracing::warn!(lease = %self.name, error = %e, "lease not renewed");
            if renewed.elapsed() >= RENEW_DEADLINE {
                tracing::error!(lease = %self.name, "leadership lost: the lease could not be renewed");
                return;
            }
        }
    }

    /// Lets the lease go, if this replica still holds it: a follower takes
    /// over without waiting for it to expire.
    pub async fn release(&self) {
        let Ok(Some(mut l)) = self.api.get_opt(&self.name).await else {
            return;
        };
        if holder(&l) != Some(self.identity.as_str()) {
            return;
        }
        if let Some(s) = l.spec.as_mut() {
            s.holder_identity = None;
        }
        match self
            .api
            .replace(&self.name, &PostParams::default(), &l)
            .await
        {
            Ok(_) => tracing::info!(lease = %self.name, "lease released"),
            Err(e) => tracing::warn!(lease = %self.name, error = %e, "lease not released"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(holder: Option<&str>, renewed: Timestamp) -> Lease {
        Lease {
            metadata: ObjectMeta {
                name: Some("op".into()),
                resource_version: Some("7".into()),
                ..Default::default()
            },
            spec: Some(LeaseSpec {
                holder_identity: holder.map(Into::into),
                lease_duration_seconds: Some(15),
                acquire_time: Some(MicroTime(renewed)),
                renew_time: Some(MicroTime(renewed)),
                lease_transitions: Some(2),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn a_held_lease_is_waited_for_until_it_expires() {
        let t0 = Timestamp::from_second(1_800_000_000).unwrap();
        let l = lease(Some("op-b"), t0);
        let at = |s: i64| t0.checked_add(SignedDuration::from_secs(s)).unwrap();
        assert_eq!(step(None, "op-a", t0), Step::Create);
        assert_eq!(step(Some(&l), "op-a", at(10)), Step::Wait("op-b".into()));
        assert_eq!(step(Some(&l), "op-a", at(15)), Step::Wait("op-b".into()));
        // Not renewed for longer than its duration: taken over.
        assert_eq!(step(Some(&l), "op-a", at(16)), Step::Take);
        // Its own: renewed, however old.
        assert_eq!(step(Some(&l), "op-b", at(60)), Step::Renew);
        // Released: taken at once.
        assert_eq!(step(Some(&lease(None, t0)), "op-a", at(1)), Step::Take);
        assert_eq!(step(Some(&lease(Some(""), t0)), "op-a", at(1)), Step::Take);
    }

    #[test]
    fn taking_over_counts_a_transition_and_renewing_does_not() {
        let t0 = Timestamp::from_second(1_800_000_000).unwrap();
        let t1 = t0.checked_add(SignedDuration::from_secs(30)).unwrap();
        let taken = held(Some(lease(Some("op-b"), t0)), "op", "op-a", t1);
        let s = taken.spec.as_ref().unwrap();
        assert_eq!(s.holder_identity.as_deref(), Some("op-a"));
        assert_eq!(s.lease_transitions, Some(3));
        assert_eq!(s.acquire_time, Some(MicroTime(t1)));
        // The write is conditioned on the version read.
        assert_eq!(taken.metadata.resource_version.as_deref(), Some("7"));

        let renewed = held(Some(lease(Some("op-a"), t0)), "op", "op-a", t1);
        let s = renewed.spec.as_ref().unwrap();
        assert_eq!(s.lease_transitions, Some(2));
        assert_eq!(s.acquire_time, Some(MicroTime(t0)));
        assert_eq!(s.renew_time, Some(MicroTime(t1)));

        let created = held(None, "op", "op-a", t0);
        assert_eq!(created.metadata.name.as_deref(), Some("op"));
        assert_eq!(created.spec.unwrap().lease_transitions, Some(0));
    }
}
