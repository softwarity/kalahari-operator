//! The custom resources of `kalahari.softwarity.io/v1alpha1`.
//!
//! Field names follow Kubernetes (camelCase); the operator translates them
//! into the broker's admin API (`snake_case`, as `kalahari.toml`).
//! Validation is in the schema (OpenAPI and CEL `x-kubernetes-validations`):
//! the API server refuses an invalid resource, no webhook is involved.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, LabelSelector};
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The broker a resource is declared in: a `KalahariBroker`, by name, in
/// this namespace unless another is given.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, KubeSchema,
)]
#[serde(rename_all = "camelCase")]
pub struct BrokerRef {
    /// Name of the `KalahariBroker`.
    #[x_kube(validation = kube::core::Rule::new("self.size() > 0").message("brokerRef.name is required"))]
    pub name: String,
    /// Its namespace; the resource's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

impl BrokerRef {
    /// The namespace this reference points into, for a resource in `own`.
    pub fn namespace_or<'a>(&'a self, own: &'a str) -> &'a str {
        self.namespace.as_deref().unwrap_or(own)
    }
}

/// What every resource reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommonStatus {
    /// The generation these conditions describe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// `Ready`, `Conflict`, `Error`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

// ---------------------------------------------------------------------------
// KalahariAddress

/// A routing type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Routing {
    Anycast,
    Multicast,
}

impl Routing {
    pub fn as_str(self) -> &'static str {
        match self {
            Routing::Anycast => "anycast",
            Routing::Multicast => "multicast",
        }
    }
}

/// What happens to the address on the broker when the resource is deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum DeletionPolicy {
    /// The address and its queues stay on the broker, no longer declared.
    Retain,
    /// Deleted once its queues are empty; until then the resource waits
    /// (its finalizer stays) and says why.
    #[default]
    DeleteIfEmpty,
    /// Deleted with whatever its queues hold.
    Delete,
}

/// A queue of the address.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct QueueSpec {
    /// The queue's name (often the address's, for an anycast queue).
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
    /// One of the address's routing types; its first when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<Routing>,
    /// A JMS selector (or `amqp-sql:` then an AMQP SQL filter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Kept across restarts (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durable: Option<bool>,
    /// One consumer at a time receives; the others stand by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<bool>,
    /// Only the last message for each value of this property is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_value_key: Option<String>,
    /// At most this many messages; a new one pushes the oldest out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub ring_size: Option<u64>,
    /// Consumers read without removing; each sees every message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub non_destructive: Option<bool>,
    /// Takes messages only while consumed; emptied when the last consumer
    /// leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purge_on_no_consumers: Option<bool>,
    /// Nothing dispatched until this many consumers are attached…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumers_before_dispatch: Option<u32>,
    /// …or this long after the first one (ms; -1: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub delay_before_dispatch_ms: Option<i64>,
    /// Most consumers at once (-1: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub max_consumers: Option<i32>,
}

/// What happens when the address holds more than `maxSizeBytes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum FullPolicy {
    Page,
    Block,
    Fail,
    Drop,
}

/// Settings of the address (`[[address_settings]]` of this address only).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddressSettings {
    /// Where messages go after `maxDeliveryAttempts` failed deliveries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_letter_address: Option<String>,
    /// Failed deliveries before a message is dead-lettered (0: unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_delivery_attempts: Option<u32>,
    /// A queue `DLQ.<address>` of its own on the dead-letter address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_create_dead_letter_resources: Option<bool>,
    /// Where expired messages go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry_address: Option<String>,
    /// A queue `EXP.<address>` of its own on the expiry address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_create_expiry_resources: Option<bool>,
    /// Wait before a failed message is offered again (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redelivery_delay_ms: Option<u64>,
    /// Each further attempt waits this many times longer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1.0))]
    pub redelivery_multiplier: Option<f64>,
    /// Ceiling of that wait (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_redelivery_delay_ms: Option<u64>,
    /// A message sent without expiry expires this long after it arrives
    /// (ms; -1: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub expiry_delay_ms: Option<i64>,
    /// Bounds of a message's expiry (ms; -1: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub min_expiry_delay_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub max_expiry_delay_ms: Option<i64>,
    /// Messages sent to the address never expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_expiry: Option<bool>,
    /// Bytes the address's queues may hold (-1: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub max_size_bytes: Option<i64>,
    /// Past `maxSizeBytes`: PAGE (to disk), BLOCK, FAIL, DROP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address_full_policy: Option<FullPolicy>,
    /// Queues created on the address take at most this many consumers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    pub default_max_consumers: Option<i32>,
    /// Queues created on the address are exclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_exclusive_queue: Option<bool>,
    /// Clients may not create queues on the address (they use the declared
    /// ones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_create_queues: Option<bool>,
    /// What clients created on demand goes once unused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_delete_queues: Option<bool>,
    /// Duplicate ids the address remembers (0: no duplicate detection).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_cache_size: Option<u32>,
    /// Each message gets the time it arrived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_ingress_timestamp: Option<bool>,
}

/// An address on a Kalahari broker, with its queues and settings.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariAddress",
    namespaced,
    status = "KalahariAddressStatus",
    shortname = "kaddr",
    category = "kalahari",
    printcolumn = r#"{"name":"Address","type":"string","jsonPath":".status.address"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
#[x_kube(validation = kube::core::Rule::new("self.queues.all(q, !has(q.routing) || q.routing in self.routing)").message("a queue's routing is one of the address's"))]
#[x_kube(validation = kube::core::Rule::new("self.queues.all(q, self.queues.exists_one(o, o.name == q.name))").message("queue names are unique"))]
#[x_kube(validation = kube::core::Rule::new("!has(oldSelf.address) || (has(self.address) && self.address == oldSelf.address)").message("address is immutable"))]
#[x_kube(validation = kube::core::Rule::new("self.brokerRef == oldSelf.brokerRef").message("brokerRef is immutable"))]
pub struct KalahariAddressSpec {
    pub broker_ref: BrokerRef,
    /// The address's name on the broker; the resource's name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 255))]
    #[x_kube(validation = kube::core::Rule::new("self.matches('^[^#*:\\\\s]+$')").message("a plain address name: no wildcard, no '::', no space"))]
    pub address: Option<String>,
    /// anycast, multicast, or both.
    #[schemars(length(min = 1, max = 2))]
    #[x_kube(validation = kube::core::Rule::new("self.all(r, self.exists_one(o, o == r))").message("each routing type once"))]
    pub routing: Vec<Routing>,
    /// Its queues. An anycast address without any gets one named like it.
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub queues: Vec<QueueSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<AddressSettings>,
    /// Several resources (in any namespace) may declare this address
    /// together, each with its own queues, only if each says `shared`.
    #[serde(default)]
    pub shared: bool,
    /// Retain, DeleteIfEmpty (default) or Delete.
    #[serde(default)]
    pub deletion_policy: DeletionPolicy,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KalahariAddressStatus {
    #[serde(flatten)]
    pub common: CommonStatus,
    /// The address declared on the broker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

impl KalahariAddress {
    /// The address's name on the broker.
    pub fn address(&self) -> String {
        self.spec
            .address
            .clone()
            .unwrap_or_else(|| self.metadata.name.clone().unwrap_or_default())
    }
}

// ---------------------------------------------------------------------------
// KalahariDivert

/// A divert on a Kalahari broker: what is sent to `address` is copied (or,
/// `exclusive`, moved) to `forwardingAddress`, if it matches `filter`.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariDivert",
    namespaced,
    status = "KalahariDivertStatus",
    shortname = "kdiv",
    category = "kalahari",
    printcolumn = r#"{"name":"Address","type":"string","jsonPath":".spec.address"}"#,
    printcolumn = r#"{"name":"Forwarding","type":"string","jsonPath":".spec.forwardingAddress"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
#[x_kube(validation = kube::core::Rule::new("self.address != self.forwardingAddress").message("forwardingAddress is another address than address"))]
#[x_kube(validation = kube::core::Rule::new("self.brokerRef == oldSelf.brokerRef").message("brokerRef is immutable"))]
pub struct KalahariDivertSpec {
    pub broker_ref: BrokerRef,
    /// The address whose messages are diverted.
    #[schemars(length(min = 1, max = 255))]
    #[x_kube(validation = kube::core::Rule::new("self.matches('^[^#*:\\\\s]+$')").message("a plain address name: no wildcard, no '::', no space"))]
    pub address: String,
    /// Where the copy goes.
    #[schemars(length(min = 1, max = 255))]
    #[x_kube(validation = kube::core::Rule::new("self.matches('^[^#*:\\\\s]+$')").message("a plain address name: no wildcard, no '::', no space"))]
    pub forwarding_address: String,
    /// The message goes to `forwardingAddress` only (moved), rather than
    /// copied there.
    #[serde(default)]
    pub exclusive: bool,
    /// A JMS selector: only the messages it matches are diverted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub filter: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KalahariDivertStatus {
    #[serde(flatten)]
    pub common: CommonStatus,
    /// The divert's name on the broker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divert: Option<String>,
}

impl KalahariDivert {
    /// The divert's name on the broker: `<namespace>.<name>`.
    pub fn divert(&self) -> String {
        format!(
            "{}.{}",
            self.metadata.namespace.as_deref().unwrap_or_default(),
            self.metadata.name.as_deref().unwrap_or_default()
        )
    }
}

// ---------------------------------------------------------------------------
// KalahariUser

/// How the user signs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Authentication {
    /// A generated password, in the user's Secret.
    #[default]
    Password,
    /// A client certificate whose subject is `certificateSubject`.
    Certificate,
}

/// Resource limits of the user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_connections: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_links: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_queues: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_message_size: Option<u64>,
}

/// A user of a Kalahari broker. With a password, its credentials are
/// generated and written to a Secret, for the service to mount.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariUser",
    namespaced,
    status = "KalahariUserStatus",
    shortname = "kuser",
    category = "kalahari",
    printcolumn = r#"{"name":"Username","type":"string","jsonPath":".status.username"}"#,
    printcolumn = r#"{"name":"Secret","type":"string","jsonPath":".status.secretName"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
#[x_kube(validation = kube::core::Rule::new("self.authentication == 'Certificate' ? has(self.certificateSubject) : !has(self.certificateSubject)").message("certificateSubject goes with authentication: Certificate, and only with it"))]
#[x_kube(validation = kube::core::Rule::new("self.brokerRef == oldSelf.brokerRef").message("brokerRef is immutable"))]
#[x_kube(validation = kube::core::Rule::new("!has(oldSelf.username) || (has(self.username) && self.username == oldSelf.username)").message("username is immutable"))]
pub struct KalahariUserSpec {
    pub broker_ref: BrokerRef,
    /// The user's name on the broker; `<namespace>-<name>` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    #[x_kube(validation = kube::core::Rule::new("self.matches('^[A-Za-z0-9._@-]{1,128}$')").message("letters, digits, '.', '_', '@', '-'; 128 at most"))]
    pub username: Option<String>,
    /// Password (default) or Certificate.
    #[serde(default)]
    pub authentication: Authentication,
    /// The client certificate's subject (RFC 4514), with `Certificate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_subject: Option<String>,
    /// The Secret written with the credentials; `<name>-kalahari` when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<UserLimits>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KalahariUserStatus {
    #[serde(flatten)]
    pub common: CommonStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
}

impl KalahariUser {
    /// The user's name on the broker.
    pub fn username(&self) -> String {
        self.spec.username.clone().unwrap_or_else(|| {
            format!(
                "{}-{}",
                self.metadata.namespace.as_deref().unwrap_or_default(),
                self.metadata.name.as_deref().unwrap_or_default()
            )
        })
    }

    /// The Secret holding its credentials.
    pub fn secret_name(&self) -> String {
        self.spec.secret_name.clone().unwrap_or_else(|| {
            format!(
                "{}-kalahari",
                self.metadata.name.as_deref().unwrap_or_default()
            )
        })
    }
}

/// The single role of a user declared by the operator: grants name it.
pub fn user_role(username: &str) -> String {
    format!("k8s:{username}")
}

// ---------------------------------------------------------------------------
// KalahariPermission

/// What a grant allows.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Send,
    Consume,
    Browse,
    Manage,
    CreateDurableQueue,
    DeleteDurableQueue,
    CreateNonDurableQueue,
    DeleteNonDurableQueue,
    CreateAddress,
    DeleteAddress,
}

impl Permission {
    /// Its key in a broker grant (`[[security]]`).
    pub fn broker_key(self) -> &'static str {
        match self {
            Permission::Send => "send",
            Permission::Consume => "consume",
            Permission::Browse => "browse",
            Permission::Manage => "manage",
            Permission::CreateDurableQueue => "create_durable_queue",
            Permission::DeleteDurableQueue => "delete_durable_queue",
            Permission::CreateNonDurableQueue => "create_non_durable_queue",
            Permission::DeleteNonDurableQueue => "delete_non_durable_queue",
            Permission::CreateAddress => "create_address",
            Permission::DeleteAddress => "delete_address",
        }
    }
}

/// Permissions on address patterns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRule {
    /// Address patterns: `.`-separated words, `*` one word, `#` any.
    #[schemars(length(min = 1, max = 32))]
    pub addresses: Vec<String>,
    #[schemars(length(min = 1))]
    pub permissions: Vec<Permission>,
}

/// Permissions on addresses, for users declared in the same namespace.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariPermission",
    namespaced,
    status = "CommonStatus",
    shortname = "kperm",
    category = "kalahari",
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
#[x_kube(validation = kube::core::Rule::new("self.brokerRef == oldSelf.brokerRef").message("brokerRef is immutable"))]
pub struct KalahariPermissionSpec {
    pub broker_ref: BrokerRef,
    /// `KalahariUser` resources of this namespace, by name.
    #[schemars(length(min = 1, max = 64))]
    pub users: Vec<String>,
    #[schemars(length(min = 1, max = 32))]
    pub rules: Vec<PermissionRule>,
}

// ---------------------------------------------------------------------------
// KalahariTenancyPolicy

/// What a policy lets its namespaces grant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GrantRule {
    /// Address patterns the permissions may be granted on (a permission's
    /// pattern must fall within one).
    #[schemars(length(min = 1))]
    pub addresses: Vec<String>,
    #[schemars(length(min = 1))]
    pub permissions: Vec<Permission>,
}

/// Which namespaces may declare which addresses, users and grants, on
/// which brokers. Cluster-scoped: set by the platform's administrators.
/// Resources outside every policy are refused (`Error`, `PolicyRefused`),
/// except in the broker's own namespace and in the namespaces its
/// `tenancy.allowedNamespaces` names.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariTenancyPolicy",
    shortname = "ktenancy",
    category = "kalahari",
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
#[x_kube(validation = kube::core::Rule::new("size(self.namespaces) > 0 || has(self.namespaceSelector)").message("namespaces or namespaceSelector"))]
pub struct KalahariTenancyPolicySpec {
    /// Namespace names; `*` matches any run of characters (`shop-*`).
    #[serde(default)]
    pub namespaces: Vec<String>,
    /// Namespaces by label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace_selector: Option<LabelSelector>,
    /// The brokers it applies to; every broker when empty.
    #[serde(default)]
    pub brokers: Vec<BrokerRef>,
    /// Address patterns a `KalahariAddress` may declare (its address, its
    /// queues, its dead-letter and expiry addresses fall within one).
    #[serde(default)]
    pub addresses: Vec<String>,
    /// User names a `KalahariUser` may take; `*` matches any run.
    #[serde(default)]
    pub users: Vec<String>,
    /// Certificate subjects a `KalahariUser` may sign in with; `*` as above.
    #[serde(default)]
    pub certificate_subjects: Vec<String>,
    /// What a `KalahariPermission` may grant.
    #[serde(default)]
    pub grants: Vec<GrantRule>,
}

// ---------------------------------------------------------------------------
// KalahariBroker

/// A key of a Secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretKeyRef {
    pub name: String,
    pub key: String,
}

/// A Kalahari broker the operator declares objects in: where its admin API
/// is and how to sign in. `brokerRef` of the other resources names one.
#[derive(CustomResource, Clone, Debug, PartialEq, Serialize, Deserialize, KubeSchema)]
#[kube(
    group = "kalahari.softwarity.io",
    version = "v1alpha1",
    kind = "KalahariBroker",
    namespaced,
    status = "KalahariBrokerStatus",
    shortname = "kbroker",
    category = "kalahari",
    printcolumn = r#"{"name":"Admin","type":"string","jsonPath":".spec.adminUrl"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Instance","type":"string","jsonPath":".status.instance"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct KalahariBrokerSpec {
    /// Its admin API: `https://host:8161` (or `http://` on a trusted
    /// network).
    #[x_kube(validation = kube::core::Rule::new("self.startsWith('https://') || self.startsWith('http://')").message("an http(s) URL"))]
    pub admin_url: String,
    /// A Secret of this namespace with `username` and `password` (Basic),
    /// or `token` (an `[admin] tokens` bearer token). The user needs
    /// `manage` on `#`.
    pub credentials_secret: String,
    /// The CA certificate (PEM) the admin API's certificate is checked
    /// against; the system's roots when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<SecretKeyRef>,
    /// The host clients connect to, written to users' Secrets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amqp_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mqtt_port: Option<u16>,
    /// Clients connect with TLS on `amqpPort` and `mqttPort`: users'
    /// Secrets get `amqps://` and `mqtts://` URLs and the CA bundle
    /// (`ca.crt`) to verify the broker with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_tls: Option<ClientTls>,
    /// Which namespaces may declare in this broker without a
    /// `KalahariTenancyPolicy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenancy: Option<BrokerTenancy>,
}

/// Which namespaces may declare in a broker. Its own namespace always may;
/// a namespace matching `allowedNamespaces` may declare anything, no policy
/// needed; any other namespace, only what a `KalahariTenancyPolicy` allows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrokerTenancy {
    /// Namespace names whose resources may declare any address, user and
    /// grant; `*` matches any run of characters (`team-*`), `["*"]` every
    /// namespace. Empty or absent: none but the broker's own.
    #[serde(default)]
    pub allowed_namespaces: Vec<String>,
}

impl KalahariBrokerSpec {
    /// The namespaces allowed everything, as `tenancy.allowedNamespaces`
    /// names them.
    pub fn allowed_namespaces(&self) -> &[String] {
        self.tenancy
            .as_ref()
            .map(|t| t.allowed_namespaces.as_slice())
            .unwrap_or_default()
    }
}

/// TLS of the listeners clients connect to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientTls {
    /// The CA bundle (PEM) the listeners' certificates are signed by,
    /// written to users' Secrets as `ca.crt`. The admin API's `ca` when
    /// absent; neither: no `ca.crt` (the system's roots).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<SecretKeyRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KalahariBrokerStatus {
    #[serde(flatten)]
    pub common: CommonStatus,
    /// The broker's instance (`id/epoch`), as last seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

/// Every CRD of the core, in order.
pub fn all()
-> Vec<k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition>
{
    use kube::CustomResourceExt;
    vec![
        KalahariBroker::crd(),
        KalahariAddress::crd(),
        KalahariUser::crd(),
        KalahariPermission::crd(),
        KalahariDivert::crd(),
        KalahariTenancyPolicy::crd(),
    ]
}
