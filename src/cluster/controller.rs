//! `KalahariCluster`: a broker the operator deploys (one node, or a Raft
//! cluster of three and more), and the `KalahariBroker` of the same name
//! through which the core declares objects in it.
//!
//! Deployed: a StatefulSet (one pod per node, a volume each), a Service for
//! clients and a headless one between the nodes, a ConfigMap with each
//! node's `kalahari.toml`, a Secret with the operator's admin credentials
//! and one with the certificates (generated, or issued by cert-manager).
//! Scaling and upgrades follow Kalahari's procedure (`docs/cluster.md`):
//!
//! ```text
//!  scale up    StatefulSet replicas → new pods ready → POST /api/v1/cluster/nodes
//!  scale down  DELETE /api/v1/cluster/nodes/{id} → StatefulSet replicas
//!  upgrade     OnDelete: one outdated pod deleted at a time, the next only
//!              once every node is back, every partition led and caught up
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use k8s_openapi::ByteString;
use k8s_openapi::api::apps::v1::StatefulSet;
use k8s_openapi::api::core::v1::{ConfigMap, Pod, Secret, Service};
use kube::api::{DeleteParams, DynamicObject, ListParams, Patch, PatchParams};
use kube::core::{ApiResource, GroupVersionKind};
use kube::runtime::controller::Action;
use kube::{Api, Resource, ResourceExt};
use serde_json::{Value, json};

use super::KalahariCluster;
use crate::admin::Admin;
use crate::broker::{self, AMQP_PORT, MQTT_PORT};
use crate::controller::Ctx;
use crate::controller::user::{MANAGER, password};
use crate::crd::{BrokerTenancy, ClientTls, KalahariBrokerSpec, SecretKeyRef};
use crate::error::Error;
use crate::status::{self, Outcome, conditions};

pub const ADMIN_PORT: u16 = 8161;
pub const RAFT_PORT: u16 = 7000;
const DATA: &str = "/var/lib/kalahari";
const CONFIG: &str = "/etc/kalahari";
const TLS: &str = "/etc/kalahari-tls";
pub const AMQPS_PORT: u16 = 5671;
pub const MQTTS_PORT: u16 = 8883;

/// The Secret holding the operator's admin credentials.
pub fn admin_secret(cluster: &str) -> String {
    format!("{cluster}-admin")
}

/// The Secret holding the certificates.
pub fn tls_secret(cluster: &str) -> String {
    format!("{cluster}-tls")
}

/// The admin API, through the Service.
pub fn admin_url(cluster: &str, namespace: &str) -> String {
    format!("https://{cluster}.{namespace}.svc:{ADMIN_PORT}")
}

/// The admin API of one node (`ordinal` from 0).
pub fn node_admin_url(cluster: &str, namespace: &str, ordinal: i32) -> String {
    format!("https://{cluster}-{ordinal}.{cluster}-nodes.{namespace}.svc:{ADMIN_PORT}")
}

/// The `KalahariBroker` the cluster is declared in through: clients
/// connect with TLS, and users' Secrets get the cluster's CA; the
/// cluster's `tenancy`.
pub fn broker_spec(
    cluster: &str,
    namespace: &str,
    tenancy: Option<BrokerTenancy>,
) -> KalahariBrokerSpec {
    KalahariBrokerSpec {
        admin_url: admin_url(cluster, namespace),
        credentials_secret: admin_secret(cluster),
        ca: Some(SecretKeyRef {
            name: tls_secret(cluster),
            key: "ca.crt".into(),
        }),
        host: Some(format!("{cluster}.{namespace}.svc")),
        amqp_port: Some(AMQPS_PORT),
        mqtt_port: Some(MQTTS_PORT),
        client_tls: Some(ClientTls { ca: None }),
        tenancy,
    }
}

/// The admin API of the cluster (`url`: one node's, else the Service's).
async fn managed_admin(
    ctx: &Ctx,
    cluster: &str,
    namespace: &str,
    url: Option<&str>,
) -> Result<Admin, Error> {
    Ok(broker::connect(
        &ctx.client,
        namespace,
        &broker_spec(cluster, namespace, None),
        url,
    )
    .await?
    .admin)
}

fn ns(o: &KalahariCluster) -> String {
    o.namespace().unwrap_or_default()
}

fn labels(o: &KalahariCluster) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("app.kubernetes.io/name".into(), "kalahari".into()),
        ("app.kubernetes.io/instance".into(), o.name_any()),
        ("app.kubernetes.io/managed-by".into(), MANAGER.into()),
    ])
}

fn owner_ref(o: &KalahariCluster) -> Value {
    serde_json::to_value(o.controller_owner_ref(&())).unwrap_or_default()
}

/// The headless Service between the nodes.
fn nodes_service(name: &str) -> String {
    format!("{name}-nodes")
}

/// A node's host (`id` from 1).
fn node_host(name: &str, namespace: &str, id: i32) -> String {
    format!("{name}-{}.{}.{namespace}.svc", id - 1, nodes_service(name))
}

/// A node's name in the cluster: its pod's (`id` from 1).
pub fn node_name(name: &str, id: i32) -> String {
    format!("{name}-{}", id - 1)
}

/// The names the certificate covers: the Service, every node.
pub fn dns_names(name: &str, namespace: &str) -> Vec<String> {
    let nodes = nodes_service(name);
    vec![
        name.to_owned(),
        format!("{name}.{namespace}"),
        format!("{name}.{namespace}.svc"),
        format!("{name}.{namespace}.svc.cluster.local"),
        format!("*.{nodes}.{namespace}.svc"),
        format!("*.{nodes}.{namespace}.svc.cluster.local"),
    ]
}

/// One node's `kalahari.toml`: what the operator sets, then the spec's own.
/// Clients connect with TLS; the plain listeners only with
/// `plainListeners`.
pub fn node_config(o: &KalahariCluster, id: i32, nodes: i32) -> String {
    let name = o.name_any();
    let namespace = ns(o);
    let plain = if o.spec.plain_listeners {
        format!(
            r#"
# spec.plainListeners: without TLS.
[[listeners]]
name = "amqp"
bind = "0.0.0.0:{AMQP_PORT}"
allow_plain_without_tls = true

[[listeners]]
name = "mqtt"
bind = "0.0.0.0:{MQTT_PORT}"
protocol = "mqtt"
allow_plain_without_tls = true
"#
        )
    } else {
        String::new()
    };
    let mut t = format!(
        r##"# Written by the Kalahari operator for {namespace}/{name}, node {id}: changes are overwritten.
[broker]
data_dir = "{DATA}"

[[listeners]]
name = "amqps"
bind = "0.0.0.0:{AMQPS_PORT}"
tls = {{ cert = "{TLS}/tls.crt", key = "{TLS}/tls.key" }}

[[listeners]]
name = "mqtts"
bind = "0.0.0.0:{MQTTS_PORT}"
protocol = "mqtt"
tls = {{ cert = "{TLS}/tls.crt", key = "{TLS}/tls.key" }}
{plain}
[admin]
bind = "0.0.0.0:{ADMIN_PORT}"
tls = {{ cert = "{TLS}/tls.crt", key = "{TLS}/tls.key" }}

# The operator's user (KALAHARI_USER) and the administrators: everything.
[[security]]
match = "#"
all = ["admin"]
"##
    );
    if o.spec.replicas.unwrap_or(1) >= 3 {
        let partitions = o
            .spec
            .partitions
            .map(|p| format!("partitions = {p}\n"))
            .unwrap_or_default();
        // The nodes by their pods' names, each at its cluster listener; each
        // announces its client ports to the others.
        let members: Vec<String> = (1..=nodes)
            .map(|n| {
                format!(
                    "\"{}\" = \"{}:{RAFT_PORT}\"",
                    node_name(&name, n),
                    node_host(&name, &namespace, n)
                )
            })
            .collect();
        t.push_str(&format!(
            "\n# Between the nodes: mutual TLS, the cluster's CA.\n[[listeners]]\nname = \"cluster\"\nprotocol = \"cluster\"\nbind = \"0.0.0.0:{RAFT_PORT}\"\ntls = {{ cert = \"{TLS}/tls.crt\", key = \"{TLS}/tls.key\", ca = \"{TLS}/ca.crt\", client_auth = \"required\" }}\n\n[cluster]\nnode = \"{}\"\n{partitions}members = {{ {} }}\n",
            node_name(&name, id),
            members.join(", ")
        ));
    }
    if let Some(extra) = &o.spec.config {
        t.push_str("\n# From the KalahariCluster's spec.config.\n");
        t.push_str(extra);
        t.push('\n');
    }
    t
}

fn text(s: &Secret, k: &str) -> Option<String> {
    s.data
        .as_ref()
        .and_then(|d| d.get(k))
        .and_then(|ByteString(b)| String::from_utf8(b.clone()).ok())
}

async fn apply_json<K>(api: &Api<K>, name: &str, v: &Value) -> Result<(), Error>
where
    K: Resource + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    api.patch(name, &PatchParams::apply(MANAGER).force(), &Patch::Apply(v))
        .await?;
    Ok(())
}

/// The operator's admin credentials (kept once made).
async fn ensure_admin_secret(o: &KalahariCluster, ctx: &Ctx) -> Result<(), Error> {
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), &ns(o));
    let name = admin_secret(&o.name_any());
    if let Some(s) = secrets.get_opt(&name).await?
        && text(&s, "password").is_some()
    {
        return Ok(());
    }
    apply_json(
        &secrets,
        &name,
        &json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "type": "Opaque",
            "stringData": { "username": "kalahari-operator", "password": password() },
        }),
    )
    .await
}

/// A CA and a certificate for every name of the cluster, signed by it.
pub fn generate_tls(names: Vec<String>) -> anyhow::Result<BTreeMap<String, String>> {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer,
        KeyPair, KeyUsagePurpose,
    };
    let ca_key = KeyPair::generate()?;
    let mut ca = CertificateParams::new(Vec::<String>::new())?;
    ca.distinguished_name
        .push(DnType::CommonName, "Kalahari cluster CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca.not_after = rcgen::date_time_ymd(2046, 1, 1);
    let ca_cert = ca.self_signed(&ca_key)?;
    let issuer = Issuer::new(ca, ca_key);
    let key = KeyPair::generate()?;
    let mut leaf = CertificateParams::new(names.clone())?;
    leaf.distinguished_name
        .push(DnType::CommonName, names[0].clone());
    leaf.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    leaf.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ServerAuth,
        ExtendedKeyUsagePurpose::ClientAuth,
    ];
    leaf.not_after = rcgen::date_time_ymd(2036, 1, 1);
    let cert = leaf.signed_by(&key, &issuer)?;
    Ok(BTreeMap::from([
        ("ca.crt".into(), ca_cert.pem()),
        ("tls.crt".into(), cert.pem()),
        ("tls.key".into(), key.serialize_pem()),
    ]))
}

/// The certificates: a cert-manager `Certificate`, or generated once.
async fn ensure_tls(o: &KalahariCluster, ctx: &Ctx) -> Result<(), Error> {
    let name = tls_secret(&o.name_any());
    let names = dns_names(&o.name_any(), &ns(o));
    if let Some(issuer) = o.spec.tls.as_ref().and_then(|t| t.issuer_ref.as_ref()) {
        let gvk = GroupVersionKind::gvk("cert-manager.io", "v1", "Certificate");
        let api: Api<DynamicObject> =
            Api::namespaced_with(ctx.client.clone(), &ns(o), &ApiResource::from_gvk(&gvk));
        let cert = json!({
            "apiVersion": "cert-manager.io/v1", "kind": "Certificate",
            "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "spec": {
                "secretName": name,
                "commonName": names[2],
                "dnsNames": names,
                "usages": ["server auth", "client auth", "digital signature", "key encipherment"],
                "issuerRef": { "name": issuer.name, "kind": issuer.kind.clone().unwrap_or_else(|| "Issuer".into()), "group": "cert-manager.io" },
            },
        });
        return api
            .patch(
                &name,
                &PatchParams::apply(MANAGER).force(),
                &Patch::Apply(&cert),
            )
            .await
            .map(|_| ())
            .map_err(|e| Error::NotReady(format!("cert-manager Certificate {name}: {e}")));
    }
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), &ns(o));
    if let Some(s) = secrets.get_opt(&name).await?
        && text(&s, "ca.crt").is_some()
        && text(&s, "tls.crt").is_some()
    {
        return Ok(());
    }
    let data = generate_tls(names).map_err(|e| Error::Invalid(e.to_string()))?;
    apply_json(
        &secrets,
        &name,
        &json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "type": "kubernetes.io/tls",
            "stringData": data,
        }),
    )
    .await
}

async fn ensure_config(o: &KalahariCluster, ctx: &Ctx, nodes: i32) -> Result<(), Error> {
    let cms: Api<ConfigMap> = Api::namespaced(ctx.client.clone(), &ns(o));
    let name = format!("{}-config", o.name_any());
    let data: BTreeMap<String, String> = (1..=nodes.max(1))
        .map(|id| (format!("node-{id}.toml"), node_config(o, id, nodes)))
        .collect();
    apply_json(
        &cms,
        &name,
        &json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "data": data,
        }),
    )
    .await
}

async fn ensure_services(o: &KalahariCluster, ctx: &Ctx) -> Result<(), Error> {
    let api: Api<Service> = Api::namespaced(ctx.client.clone(), &ns(o));
    let name = o.name_any();
    let port = |n: &str, p: u16| json!({ "name": n, "port": p, "targetPort": p });
    let svc = o.spec.service.clone().unwrap_or_default();
    let mut ports = vec![port("amqps", AMQPS_PORT), port("mqtts", MQTTS_PORT)];
    if o.spec.plain_listeners {
        ports.extend([port("amqp", AMQP_PORT), port("mqtt", MQTT_PORT)]);
    }
    let mut service_ports = ports.clone();
    service_ports.push(port("admin", ADMIN_PORT));
    let mut node_ports = vec![port("cluster", RAFT_PORT), port("admin", ADMIN_PORT)];
    node_ports.extend(ports);
    apply_json(
        &api,
        &name,
        &json!({
            "apiVersion": "v1", "kind": "Service",
            "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "annotations": svc.annotations, "ownerReferences": [owner_ref(o)] },
            "spec": {
                "type": svc.r#type.unwrap_or_else(|| "ClusterIP".into()),
                "selector": labels(o),
                "ports": service_ports,
            },
        }),
    )
    .await?;
    let nodes = nodes_service(&name);
    apply_json(
        &api,
        &nodes,
        &json!({
            "apiVersion": "v1", "kind": "Service",
            "metadata": { "name": nodes, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "spec": {
                "clusterIP": "None",
                "publishNotReadyAddresses": true,
                "selector": labels(o),
                "ports": node_ports,
            },
        }),
    )
    .await
}

/// The `KalahariBroker` of the cluster, for `brokerRef`.
async fn ensure_broker(o: &KalahariCluster, ctx: &Ctx) -> Result<(), Error> {
    let api: Api<crate::crd::KalahariBroker> = Api::namespaced(ctx.client.clone(), &ns(o));
    apply_json(
        &api,
        &o.name_any(),
        &json!({
            "apiVersion": "kalahari.softwarity.io/v1alpha1", "kind": "KalahariBroker",
            "metadata": { "name": o.name_any(), "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
            "spec": broker_spec(&o.name_any(), &ns(o), o.spec.tenancy.clone()),
        }),
    )
    .await
}

/// The pod's ports: the plain listeners' only with `plainListeners`.
fn container_ports(plain: bool) -> Vec<Value> {
    let mut ports = vec![("amqps", AMQPS_PORT), ("mqtts", MQTTS_PORT)];
    if plain {
        ports.extend([("amqp", AMQP_PORT), ("mqtt", MQTT_PORT)]);
    }
    ports.extend([("admin", ADMIN_PORT), ("cluster", RAFT_PORT)]);
    ports
        .into_iter()
        .map(|(name, p)| json!({ "name": name, "containerPort": p }))
        .collect()
}

/// The volumes and mounts the operator makes: the extra ones may not take
/// their names or paths.
const OWN_VOLUMES: [&str; 3] = ["config", "tls", "data"];

/// Why `spec.extraVolumes` / `spec.extraVolumeMounts` cannot be applied,
/// if they cannot.
pub fn extra_volumes_refused(o: &KalahariCluster) -> Option<String> {
    let s = &o.spec;
    let mut names = std::collections::BTreeSet::new();
    for v in &s.extra_volumes {
        if OWN_VOLUMES.contains(&v.name.as_str()) {
            return Some(format!(
                "spec.extraVolumes: {} is the operator's volume",
                v.name
            ));
        }
        if !names.insert(v.name.as_str()) {
            return Some(format!("spec.extraVolumes: {} is named twice", v.name));
        }
    }
    for m in &s.extra_volume_mounts {
        if !names.contains(m.name.as_str()) {
            return Some(format!(
                "spec.extraVolumeMounts: {} is not in spec.extraVolumes",
                m.name
            ));
        }
        let path = m.mount_path.trim_end_matches('/');
        for own in [CONFIG, TLS, DATA] {
            if path == own
                || path.starts_with(&format!("{own}/"))
                || own.starts_with(&format!("{path}/"))
            {
                return Some(format!(
                    "spec.extraVolumeMounts: {} overlaps the operator's {own}",
                    m.mount_path
                ));
            }
        }
    }
    None
}

/// The StatefulSet, at `replicas` pods.
fn statefulset(o: &KalahariCluster, image: &str, replicas: i32) -> Value {
    let name = o.name_any();
    let s = &o.spec;
    let storage = s.storage.clone().unwrap_or_default();
    let probe = |delay: i32, failures: i32| {
        json!({
            "httpGet": { "path": "/health", "port": ADMIN_PORT, "scheme": "HTTPS" },
            "initialDelaySeconds": delay, "periodSeconds": 5, "failureThreshold": failures,
        })
    };
    let mut volumes = vec![
        json!({ "name": "config", "configMap": { "name": format!("{name}-config") } }),
        json!({ "name": "tls", "secret": { "secretName": tls_secret(&name) } }),
    ];
    volumes.extend(
        s.extra_volumes
            .iter()
            .map(|v| serde_json::to_value(v).unwrap_or_default()),
    );
    let mut claims = Vec::new();
    if storage.ephemeral {
        volumes.push(json!({ "name": "data", "emptyDir": {} }));
    } else {
        let mut spec = json!({
            "accessModes": ["ReadWriteOnce"],
            "resources": { "requests": { "storage": storage.size.clone().unwrap_or_else(|| "1Gi".into()) } },
        });
        if let Some(c) = &storage.storage_class_name {
            spec["storageClassName"] = c.clone().into();
        }
        claims.push(json!({ "metadata": { "name": "data", "labels": labels(o) }, "spec": spec }));
    }
    let secret_env = |env: &str, key: &str| json!({ "name": env, "valueFrom": { "secretKeyRef": { "name": admin_secret(&name), "key": key } } });
    let mut pod_labels = labels(o);
    pod_labels.insert("kalahari.softwarity.io/cluster".into(), name.clone());
    let mut container = json!({
        "name": "kalahari",
        "image": image,
        "command": ["/bin/sh", "-c", format!("exec kalahari --config {CONFIG}/node-$((POD_INDEX + 1)).toml")],
        "env": [
            { "name": "POD_INDEX", "valueFrom": { "fieldRef": { "fieldPath": "metadata.labels['apps.kubernetes.io/pod-index']" } } },
            secret_env("KALAHARI_USER", "username"),
            secret_env("KALAHARI_PASSWORD", "password"),
        ],
        "ports": container_ports(s.plain_listeners),
        "readinessProbe": probe(3, 3),
        "livenessProbe": probe(30, 6),
        "volumeMounts": [
            { "name": "config", "mountPath": CONFIG, "readOnly": true },
            { "name": "tls", "mountPath": TLS, "readOnly": true },
            { "name": "data", "mountPath": DATA },
        ],
        "securityContext": {
            "allowPrivilegeEscalation": false, "readOnlyRootFilesystem": true,
            "capabilities": { "drop": ["ALL"] },
        },
    });
    if let Some(mounts) = container["volumeMounts"].as_array_mut() {
        mounts.extend(
            s.extra_volume_mounts
                .iter()
                .map(|m| serde_json::to_value(m).unwrap_or_default()),
        );
    }
    if let Some(p) = &s.image_pull_policy {
        container["imagePullPolicy"] = p.clone().into();
    }
    if let Some(r) = &s.resources {
        container["resources"] = serde_json::to_value(r).unwrap_or_default();
    }
    let mut pod = json!({
        "securityContext": {
            "runAsNonRoot": true, "runAsUser": 1000, "runAsGroup": 1000, "fsGroup": 1000,
            "seccompProfile": { "type": "RuntimeDefault" },
        },
        "terminationGracePeriodSeconds": 60,
        "containers": [container],
        "volumes": volumes,
    });
    if !s.node_selector.is_empty() {
        pod["nodeSelector"] = json!(s.node_selector);
    }
    if !s.tolerations.is_empty() {
        pod["tolerations"] = serde_json::to_value(&s.tolerations).unwrap_or_default();
    }
    if let Some(a) = &s.affinity {
        pod["affinity"] = serde_json::to_value(a).unwrap_or_default();
    }
    json!({
        "apiVersion": "apps/v1", "kind": "StatefulSet",
        "metadata": { "name": name, "namespace": ns(o), "labels": labels(o), "ownerReferences": [owner_ref(o)] },
        "spec": {
            "replicas": replicas,
            "serviceName": nodes_service(&name),
            "podManagementPolicy": "Parallel",
            "updateStrategy": { "type": "OnDelete" },
            "persistentVolumeClaimRetentionPolicy": { "whenScaled": "Delete", "whenDeleted": "Retain" },
            "selector": { "matchLabels": labels(o) },
            "template": {
                "metadata": { "labels": pod_labels, "annotations": s.pod_annotations },
                "spec": pod,
            },
            "volumeClaimTemplates": claims,
        },
    })
}

/// Why a cluster is not healthy, if it is not: each node answers, every
/// partition is led, every copy caught up.
pub fn unhealthy(statuses: &[Value], members: usize) -> Option<String> {
    if statuses.len() < members {
        return Some(format!("{} of {members} nodes answer", statuses.len()));
    }
    for s in statuses {
        for p in s
            .get("partitions")
            .and_then(|p| p.as_array())
            .into_iter()
            .flatten()
        {
            let id = p.get("partition").and_then(|x| x.as_u64()).unwrap_or(0);
            if p.get("leader").is_none_or(|l| l.is_null()) {
                return Some(format!("partition {id} has no leader"));
            }
            for (node, behind) in p
                .get("behind")
                .and_then(|b| b.as_object())
                .into_iter()
                .flatten()
            {
                if behind.as_u64().unwrap_or(u64::MAX) > 1000 {
                    return Some(format!("node {node} is behind on partition {id}"));
                }
            }
            for (node, alive) in p
                .get("alive")
                .and_then(|b| b.as_object())
                .into_iter()
                .flatten()
            {
                if alive.as_bool() == Some(false) {
                    return Some(format!("node {node} is not heard from on partition {id}"));
                }
            }
        }
    }
    None
}

/// Every node's `GET /api/v1/cluster` that answers.
async fn statuses(o: &KalahariCluster, ctx: &Ctx, nodes: i32) -> Vec<Value> {
    let mut out = Vec::new();
    for i in 0..nodes {
        let url = node_admin_url(&o.name_any(), &ns(o), i);
        if let Ok(a) = managed_admin(ctx, &o.name_any(), &ns(o), Some(&url)).await
            && let Ok(v) = a.cluster().await
        {
            out.push(v);
        }
    }
    out
}

fn ready(p: &Pod) -> bool {
    p.status
        .as_ref()
        .and_then(|s| s.conditions.as_ref())
        .is_some_and(|c| c.iter().any(|c| c.type_ == "Ready" && c.status == "True"))
}

fn ordinal(p: &Pod) -> i32 {
    p.name_any()
        .rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(-1)
}

/// What the deployment is doing, for the status.
struct Progress {
    phase: &'static str,
    outcome: Outcome,
    members: i32,
}

async fn deploy(o: &KalahariCluster, ctx: &Ctx) -> Result<Progress, Error> {
    let name = o.name_any();
    let namespace = ns(o);
    let desired = o.spec.replicas.unwrap_or(1);
    let clustered = desired >= 3;
    let image = o
        .spec
        .image
        .clone()
        .unwrap_or_else(|| ctx.default_image.clone());
    if let Some(why) = extra_volumes_refused(o) {
        return Err(Error::Invalid(why));
    }
    let sts_api: Api<StatefulSet> = Api::namespaced(ctx.client.clone(), &namespace);
    let pods_api: Api<Pod> = Api::namespaced(ctx.client.clone(), &namespace);
    ensure_admin_secret(o, ctx).await?;
    ensure_tls(o, ctx).await?;
    ensure_services(o, ctx).await?;
    ensure_broker(o, ctx).await?;
    let current = sts_api.get_opt(&name).await?;
    let running = current
        .as_ref()
        .and_then(|s| s.spec.as_ref())
        .and_then(|s| s.replicas)
        .unwrap_or(desired);
    let pods = pods_api
        .list(&ListParams::default().labels(&format!(
            "app.kubernetes.io/instance={name},app.kubernetes.io/managed-by={MANAGER}"
        )))
        .await?
        .items;
    let all_ready = |n: i32| pods.iter().filter(|p| ordinal(p) < n && ready(p)).count() as i32 == n;
    let service_admin = || managed_admin(ctx, &name, &namespace, None);
    // Scaling down: the nodes leave the cluster first, then their pods go.
    if clustered && current.is_some() && desired < running {
        let admin = service_admin().await?;
        let members = members_of(&admin).await?;
        for id in (desired + 1..=running).rev() {
            let node = node_name(&name, id);
            if members.contains(&node) {
                admin.remove_node(&node).await?;
                tracing::info!(cluster = %name, %node, "node removed from the cluster");
            }
        }
        ensure_config(o, ctx, desired).await?;
        apply_json(&sts_api, &name, &statefulset(o, &image, desired)).await?;
        return Ok(Progress {
            phase: "Scaling",
            outcome: Outcome::Failed("Scaling", format!("scaling down to {desired} nodes")),
            members: desired,
        });
    }
    // The configuration lists every node up to the larger count.
    let nodes = desired.max(running);
    ensure_config(o, ctx, nodes).await?;
    apply_json(&sts_api, &name, &statefulset(o, &image, nodes)).await?;
    if !all_ready(nodes) {
        let n = pods.iter().filter(|p| ready(p)).count();
        return Ok(Progress {
            phase: if current.is_none() {
                "Creating"
            } else {
                "Scaling"
            },
            outcome: Outcome::Failed("PodsNotReady", format!("{n} of {nodes} pods ready")),
            members: running.min(n as i32),
        });
    }
    // Scaling up: the new nodes join, one at a time.
    if clustered {
        let admin = service_admin().await?;
        let members = members_of(&admin).await?;
        for id in 1..=nodes {
            let node = node_name(&name, id);
            if !members.contains(&node) {
                let h = node_host(&name, &namespace, id);
                tracing::info!(cluster = %name, %node, "node joining the cluster");
                // By name, at its cluster listener: the node got its number
                // from the cluster when it started.
                admin
                    .add_node(&json!({
                        "name": node,
                        "address": format!("{h}:{RAFT_PORT}"),
                    }))
                    .await?;
                return Ok(Progress {
                    phase: "Scaling",
                    outcome: Outcome::Failed("Scaling", format!("{node} joined")),
                    members: members.len() as i32 + 1,
                });
            }
        }
        if let Some(why) = unhealthy(&statuses(o, ctx, nodes).await, nodes as usize) {
            return Ok(Progress {
                phase: "Degraded",
                outcome: Outcome::Failed("ClusterNotHealthy", why),
                members: members.len() as i32,
            });
        }
    }
    // Upgrading: one outdated pod at a time, once everything is healthy.
    let revision = sts_api
        .get(&name)
        .await?
        .status
        .and_then(|s| s.update_revision)
        .unwrap_or_default();
    let mut outdated: Vec<&Pod> = pods
        .iter()
        .filter(|p| {
            ordinal(p) < nodes
                && p.labels()
                    .get("controller-revision-hash")
                    .map(String::as_str)
                    != Some(revision.as_str())
        })
        .collect();
    outdated.sort_by_key(|p| -ordinal(p));
    // In a cluster, a node is drained before its pod is restarted (its
    // partitions led by the others while the cluster is whole), then
    // undrained once back with the new template.
    let drained_here = o.annotations().get(DRAINING).cloned();
    if clustered && let Some(node) = &drained_here {
        let back = pods.iter().any(|p| {
            p.name_any() == *node
                && ready(p)
                && p.labels().get("controller-revision-hash") == Some(&revision)
        });
        let gone = ordinal_of(node).is_none_or(|i| i >= nodes);
        if back || gone {
            let admin = service_admin().await?;
            if !gone {
                admin.drain(node, false).await?;
                tracing::info!(cluster = %name, %node, "upgraded: node undrained");
            }
            set_draining(o, ctx, None).await?;
            return Ok(Progress {
                phase: "Upgrading",
                outcome: Outcome::Failed("Upgrading", format!("{node} upgraded, undrained")),
                members: nodes,
            });
        }
    }
    if let Some(p) = outdated.first()
        && !revision.is_empty()
    {
        let node = p.name_any();
        if clustered {
            let admin = service_admin().await?;
            let state = admin.cluster().await?;
            match member_state(&state, &node) {
                Some((false, _)) if drained_here.is_none() => {
                    set_draining(o, ctx, Some(&node)).await?;
                    match admin.drain(&node, true).await {
                        Ok(_) => {
                            tracing::info!(cluster = %name, %node, "upgrading: node drained first");
                            return Ok(Progress {
                                phase: "Upgrading",
                                outcome: Outcome::Failed(
                                    "Upgrading",
                                    format!("draining {node} before its restart"),
                                ),
                                members: nodes,
                            });
                        }
                        // Refused (a majority drained by hand): restarted
                        // all the same, its leads handed over as it stops.
                        Err(e) => {
                            tracing::warn!(cluster = %name, %node, error = %e, "node not drained; restarted all the same");
                        }
                    }
                }
                Some((true, leads)) if leads > 0 => {
                    return Ok(Progress {
                        phase: "Upgrading",
                        outcome: Outcome::Failed(
                            "Upgrading",
                            format!("{node} draining: it still leads {leads} partition(s)"),
                        ),
                        members: nodes,
                    });
                }
                _ => {}
            }
        }
        tracing::info!(cluster = %name, pod = %node, "upgrading: pod restarted with the new template");
        pods_api
            .delete(&p.name_any(), &DeleteParams::default())
            .await?;
        return Ok(Progress {
            phase: "Upgrading",
            outcome: Outcome::Failed(
                "Upgrading",
                format!("{} restarted, {} to go", p.name_any(), outdated.len() - 1),
            ),
            members: nodes,
        });
    }
    Ok(Progress {
        phase: "Running",
        outcome: Outcome::Ready(format!("{nodes} node(s) running {image}")),
        members: nodes,
    })
}

/// The annotation naming the node the operator drained for its upgrade.
pub const DRAINING: &str = "kalahari.softwarity.io/draining";

/// Names (or forgets) the node drained for its upgrade.
async fn set_draining(o: &KalahariCluster, ctx: &Ctx, node: Option<&str>) -> Result<(), Error> {
    let api: Api<KalahariCluster> = Api::namespaced(ctx.client.clone(), &ns(o));
    api.patch(
        &o.name_any(),
        &PatchParams::default(),
        &Patch::Merge(json!({ "metadata": { "annotations": { DRAINING: node } } })),
    )
    .await?;
    Ok(())
}

/// The pod ordinal of a node's name (`<name>-<ordinal>`), as a node id
/// from 1.
fn ordinal_of(node: &str) -> Option<i32> {
    node.rsplit('-').next()?.parse::<i32>().ok().map(|o| o + 1)
}

/// A member of `GET /api/v1/cluster`: whether it is drained, and how many
/// partitions it leads.
pub fn member_state(cluster: &Value, node: &str) -> Option<(bool, usize)> {
    let m = cluster
        .get("members")?
        .as_array()?
        .iter()
        .find(|m| m.get("name").and_then(Value::as_str) == Some(node))?;
    Some((
        m.get("drained").and_then(Value::as_bool).unwrap_or(false),
        m.get("leads").and_then(Value::as_array).map_or(0, Vec::len),
    ))
}

/// The names of the cluster's nodes.
async fn members_of(admin: &Admin) -> Result<Vec<String>, Error> {
    let v = admin.cluster().await?;
    Ok(v.get("nodes")
        .and_then(|n| n.as_array())
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_owned))
        .collect())
}

pub async fn reconcile(o: Arc<KalahariCluster>, ctx: Arc<Ctx>) -> Result<Action, Error> {
    let api: Api<KalahariCluster> = Api::namespaced(ctx.client.clone(), &ns(&o));
    let generation = o.metadata.generation;
    let old = o
        .status
        .as_ref()
        .map(|s| s.common.conditions.clone())
        .unwrap_or_default();
    let (phase, outcome, members, admin_url) = if o.spec.paused {
        (
            "Paused",
            Outcome::Ready("paused: nothing changed".into()),
            o.status.as_ref().and_then(|s| s.members),
            None,
        )
    } else {
        match deploy(&o, &ctx).await {
            Ok(p) => (
                p.phase,
                p.outcome,
                Some(p.members),
                Some(admin_url(&o.name_any(), &ns(&o))),
            ),
            Err(Error::Kube(e)) => return Err(Error::Kube(e)),
            Err(e) => ("Degraded", Outcome::from(&e), None, None),
        }
    };
    let instance = match &outcome {
        Outcome::Ready(_) => match managed_admin(&ctx, &o.name_any(), &ns(&o), None).await {
            Ok(a) => a.instance().await.ok().map(|i| i.to_string()),
            Err(_) => None,
        },
        _ => None,
    };
    let mut st = json!({
        "observedGeneration": generation,
        "conditions": conditions(&old, generation, &outcome),
        "phase": phase,
    });
    if let Some(m) = members {
        st["members"] = m.into();
    }
    if let Some(u) = admin_url {
        st["adminUrl"] = u.into();
    }
    if let Some(i) = instance {
        st["instance"] = i.into();
    }
    st["service"] = format!("{}.{}.svc", o.name_any(), ns(&o)).into();
    if matches!(outcome, Outcome::Ready(_)) {
        st["image"] = o
            .spec
            .image
            .clone()
            .unwrap_or_else(|| ctx.default_image.clone())
            .into();
    }
    status::patch(&api, &o.name_any(), st).await?;
    let settled = matches!(outcome, Outcome::Ready(_));
    Ok(Action::requeue(if settled {
        Duration::from_secs(60)
    } else {
        Duration::from_secs(5)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::KalahariClusterSpec;

    fn cluster(replicas: i32) -> KalahariCluster {
        let mut c = KalahariCluster::new(
            "kb",
            KalahariClusterSpec {
                replicas: Some(replicas),
                image: None,
                image_pull_policy: None,
                partitions: Some(6),
                storage: None,
                resources: None,
                tls: None,
                plain_listeners: false,
                config: Some(
                    "[[address_settings]]\nmatch = \"#\"\nmax_delivery_attempts = 5".into(),
                ),
                service: None,
                node_selector: Default::default(),
                tolerations: vec![],
                affinity: None,
                pod_annotations: Default::default(),
                extra_volumes: vec![],
                extra_volume_mounts: vec![],
                paused: false,
                tenancy: None,
            },
        );
        c.metadata.namespace = Some("msg".into());
        c
    }

    #[test]
    fn a_node_s_drain_state_and_ordinal_are_read() {
        let v = json!({ "members": [
            { "name": "kb-0", "drained": false, "leads": [0, 3] },
            { "name": "kb-1", "drained": true, "leads": [1] },
            { "name": "kb-2", "drained": true, "leads": [] },
        ]});
        assert_eq!(member_state(&v, "kb-0"), Some((false, 2)));
        assert_eq!(member_state(&v, "kb-1"), Some((true, 1)));
        assert_eq!(member_state(&v, "kb-2"), Some((true, 0)));
        assert_eq!(member_state(&v, "kb-9"), None);
        assert_eq!(ordinal_of("my-cluster-2"), Some(3));
        assert_eq!(ordinal_of("x"), None);
    }

    #[test]
    fn each_node_gets_its_config_and_the_others_addresses() {
        let t = node_config(&cluster(3), 2, 3);
        let v: toml::Value = toml::from_str(&t).expect("valid TOML");
        // The nodes by their pods' names, at their cluster listeners.
        assert_eq!(v["cluster"]["node"].as_str(), Some("kb-1"));
        assert_eq!(v["cluster"]["partitions"].as_integer(), Some(6));
        let members = v["cluster"]["members"].as_table().unwrap();
        assert_eq!(members.keys().collect::<Vec<_>>(), ["kb-0", "kb-1", "kb-2"]);
        assert_eq!(members["kb-2"].as_str(), Some("kb-2.kb-nodes.msg.svc:7000"));
        let cl = &v["listeners"].as_array().unwrap()[2];
        assert_eq!(
            (
                cl["name"].as_str(),
                cl["protocol"].as_str(),
                cl["bind"].as_str()
            ),
            (Some("cluster"), Some("cluster"), Some("0.0.0.0:7000"))
        );
        assert_eq!(cl["tls"]["client_auth"].as_str(), Some("required"));
        assert_eq!(cl["tls"]["ca"].as_str(), Some("/etc/kalahari-tls/ca.crt"));
        assert!(v["admin"]["tls"].is_table());
        assert_eq!(
            v["address_settings"][0]["max_delivery_attempts"].as_integer(),
            Some(5)
        );
        let single: toml::Value = toml::from_str(&node_config(&cluster(1), 1, 1)).unwrap();
        assert!(single.get("cluster").is_none(), "one node: no [cluster]");
    }

    fn listeners(v: &toml::Value) -> Vec<(String, bool)> {
        v["listeners"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                (
                    l["name"].as_str().unwrap().to_owned(),
                    l.get("tls").is_some(),
                )
            })
            .collect()
    }

    #[test]
    fn listeners_are_tls_only_unless_plain_is_asked() {
        let v: toml::Value = toml::from_str(&node_config(&cluster(3), 1, 3)).unwrap();
        assert_eq!(
            listeners(&v),
            [
                ("amqps".into(), true),
                ("mqtts".into(), true),
                ("cluster".into(), true)
            ]
        );
        let names = |p: &[Value]| -> Vec<String> {
            p.iter()
                .map(|p| p["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(
            names(&container_ports(false)),
            ["amqps", "mqtts", "admin", "cluster"]
        );

        let mut c = cluster(3);
        c.spec.plain_listeners = true;
        let v: toml::Value = toml::from_str(&node_config(&c, 1, 3)).unwrap();
        let l = listeners(&v);
        assert!(l.contains(&("amqp".into(), false)) && l.contains(&("mqtt".into(), false)));
        assert!(l.contains(&("amqps".into(), true)) && l.contains(&("mqtts".into(), true)));
        assert!(
            v["listeners"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| l.get("tls").is_none())
                .all(|l| l["allow_plain_without_tls"].as_bool() == Some(true))
        );
        assert_eq!(
            names(&container_ports(true)),
            ["amqps", "mqtts", "amqp", "mqtt", "admin", "cluster"]
        );
    }

    /// Extra volumes reach the pod and its broker container, after the
    /// operator's own; one on the operator's names or paths is refused.
    #[test]
    fn extra_volumes_are_mounted_in_the_broker_pod() {
        let mut c = cluster(1);
        c.spec.extra_volumes = vec![
            serde_json::from_value(json!({
                "name": "interceptors",
                "configMap": { "name": "interceptors" },
            }))
            .unwrap(),
            serde_json::from_value(json!({
                "name": "guard",
                "image": { "reference": "registry.example.com/guard:1.0", "pullPolicy": "IfNotPresent" },
            }))
            .unwrap(),
        ];
        c.spec.extra_volume_mounts = vec![
            serde_json::from_value(json!({ "name": "interceptors", "mountPath": "/opt/interceptors", "readOnly": true }))
                .unwrap(),
            serde_json::from_value(json!({ "name": "guard", "mountPath": "/opt/guard", "readOnly": true }))
                .unwrap(),
        ];
        assert_eq!(extra_volumes_refused(&c), None);
        let sts = statefulset(&c, "kalahari:test", 1);
        let pod = &sts["spec"]["template"]["spec"];
        let names = |v: &Value| -> Vec<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(
            names(&pod["volumes"]),
            ["config", "tls", "interceptors", "guard"]
        );
        assert_eq!(pod["volumes"][2]["configMap"]["name"], "interceptors");
        assert_eq!(
            pod["volumes"][3]["image"]["reference"],
            "registry.example.com/guard:1.0"
        );
        let mounts = &pod["containers"][0]["volumeMounts"];
        assert_eq!(
            names(mounts),
            ["config", "tls", "data", "interceptors", "guard"]
        );
        assert_eq!(mounts[3]["mountPath"], "/opt/interceptors");
        assert_eq!(mounts[3]["readOnly"], true);
        // Without any: the pod as before.
        let plain = statefulset(&cluster(1), "kalahari:test", 1);
        assert_eq!(
            names(&plain["spec"]["template"]["spec"]["volumes"]),
            ["config", "tls"]
        );

        let refused = |f: &dyn Fn(&mut KalahariCluster)| {
            let mut c = c.clone();
            f(&mut c);
            extra_volumes_refused(&c).expect("refused")
        };
        assert!(
            refused(&|c| c.spec.extra_volumes[0].name = "data".into())
                .contains("operator's volume")
        );
        assert!(
            refused(&|c| c.spec.extra_volumes[1].name = "interceptors".into())
                .contains("named twice")
        );
        assert!(
            refused(&|c| c.spec.extra_volume_mounts[0].name = "x".into())
                .contains("not in spec.extraVolumes")
        );
        for path in [
            "/etc/kalahari",
            "/etc/kalahari/interceptors",
            "/var/lib",
            "/etc/kalahari-tls/",
        ] {
            let p = path.to_owned();
            assert!(
                refused(&|c| c.spec.extra_volume_mounts[0].mount_path = p.clone())
                    .contains("overlaps"),
                "{path}"
            );
        }
    }

    #[test]
    fn clients_of_a_cluster_connect_with_tls_and_get_its_ca() {
        let b = broker_spec("kb", "msg", None);
        assert_eq!((b.amqp_port, b.mqtt_port), (Some(5671), Some(8883)));
        let t = b.client_tls.expect("clients connect with TLS");
        // No CA of its own: the admin API's, the cluster's CA.
        assert_eq!(t.ca, None);
        assert_eq!(b.ca.unwrap().key, "ca.crt");
    }

    #[test]
    fn the_clusters_tenancy_is_its_brokers() {
        let t = BrokerTenancy {
            allowed_namespaces: vec!["team-*".into()],
        };
        let b = broker_spec("kb", "msg", Some(t.clone()));
        assert_eq!(b.tenancy, Some(t));
        assert_eq!(b.allowed_namespaces(), ["team-*"]);
        assert!(
            broker_spec("kb", "msg", None)
                .allowed_namespaces()
                .is_empty()
        );
    }

    #[test]
    fn the_certificate_names_every_node() {
        let names = dns_names("kb", "msg");
        let tls = generate_tls(names).unwrap();
        assert!(tls["ca.crt"].starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(tls["tls.key"].contains("PRIVATE KEY"));
    }

    #[test]
    fn health_needs_every_node_every_leader_and_caught_up_copies() {
        let ok = json!({ "partitions": [{ "partition": 0, "leader": 1, "behind": { "2": 0, "3": 4 }, "alive": { "2": true, "3": true } }] });
        assert_eq!(unhealthy(&[ok.clone(), ok.clone(), ok.clone()], 3), None);
        assert!(unhealthy(&[ok.clone(), ok.clone()], 3).is_some());
        let leaderless = json!({ "partitions": [{ "partition": 1, "leader": null }] });
        assert!(
            unhealthy(&[ok.clone(), ok.clone(), leaderless], 3)
                .unwrap()
                .contains("no leader")
        );
        let behind =
            json!({ "partitions": [{ "partition": 0, "leader": 1, "behind": { "3": 50000 } }] });
        assert!(
            unhealthy(&[ok.clone(), ok, behind], 3)
                .unwrap()
                .contains("behind")
        );
    }
}
