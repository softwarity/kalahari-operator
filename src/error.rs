//! What a reconciliation can run into.

use crate::admin::AdminError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Kubernetes API: {0}")]
    Kube(#[from] kube::Error),
    #[error("{0}")]
    Admin(#[from] AdminError),
    /// The `KalahariCluster` named by `brokerRef` does not exist.
    #[error("{0}")]
    BrokerNotFound(String),
    /// Something it needs is not there yet (a Secret, a user).
    #[error("{0}")]
    NotReady(String),
    #[error("{0}")]
    Invalid(String),
    /// Outside the tenancy policies.
    #[error("{0}")]
    Policy(String),
    /// A deletion waits (a queue holding messages).
    #[error("{0}")]
    Waiting(String),
}

impl Error {
    /// The condition reason it is reported with.
    pub fn reason(&self) -> &'static str {
        match self {
            Error::Kube(_) => "KubernetesError",
            Error::Admin(AdminError::Conflict(_)) => "Conflict",
            Error::Admin(AdminError::Unreachable(_)) => "BrokerUnreachable",
            Error::Admin(_) => "BrokerRefused",
            Error::BrokerNotFound(_) => "BrokerNotFound",
            Error::NotReady(_) => "Waiting",
            Error::Invalid(_) => "Invalid",
            Error::Policy(_) => "PolicyRefused",
            Error::Waiting(_) => "DeletionWaiting",
        }
    }
}
