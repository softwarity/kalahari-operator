# Kalahari operator

A Kubernetes operator for [Kalahari](https://softwarity.github.io/kalahari/),
the AMQP 1.0 and MQTT broker in the Apache Artemis dialect. Each service
declares, in its own chart, the addresses it uses, its user and its
permissions; the operator declares them in the broker, writes the user's
credentials to a Secret the service mounts, and keeps the broker in step.

**Documentation: <https://softwarity.github.io/kalahari-operator/>**

```mermaid
flowchart LR
  subgraph shop["namespace shop (a service's chart)"]
    A[KalahariAddress] & U[KalahariUser] & P[KalahariPermission]
    S[(Secret app-kalahari)]
    D[Deployment] -. mounts .-> S
  end
  T[KalahariTenancyPolicy] -. "shop may declare shop.#" .-> O
  O[operator] -- watches --> A & U & P
  O -- writes --> S
  O -- "admin API, owner k8s:shop/…" --> K[(Kalahari)]
```

## Install

```sh
helm install kalahari-operator oci://registry-1.docker.io/softwarity/kalahari-operator-chart \
  --namespace kalahari-system --create-namespace
```

The chart installs the CRDs, the operator (non-root, read-only root file
system) and its RBAC: its own resources, Secrets by name (no list or watch),
namespaces' labels, the Lease of its namespace.

`--set replicas=2` (or more) for high availability: the replicas elect a
leader with a `coordination.k8s.io` Lease, and only the leader reconciles; a
leader that dies is replaced within about 15 seconds, one that stops releases
the lease at once.

### The broker

Kalahari itself has its own chart, `kalahari-chart` ([charts/kalahari-chart](charts/kalahari-chart)):
one broker, its `kalahari.toml` in a ConfigMap reloaded without a restart
(`configToml`, raw TOML through `tpl`), its secrets in Kubernetes Secrets
mounted as files and read through the TOML's `*_file` fields, TLS, a
persistent volume, probes, an optional `ServiceMonitor`. With
`operator.enabled` it also creates the operator's user and Secret and a
`KalahariBroker` for this broker: install the operator's chart first (it
brings the CRDs).

```sh
helm install kalahari oci://registry-1.docker.io/softwarity/kalahari-chart \
  --namespace messaging --create-namespace --set operator.enabled=true
```

## Use

The platform team points the operator at a broker, and says which
namespaces may declare in it (see Tenancy below):

```yaml
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariBroker
metadata: { name: kalahari, namespace: messaging }
spec:
  adminUrl: https://kalahari.messaging.svc:8161
  credentialsSecret: kalahari-operator        # username/password, or token
  ca: { name: kalahari-tls, key: ca.crt }
  host: kalahari.messaging.svc
  amqpPort: 5671
  mqttPort: 8883
  clientTls: {}                               # users' Secrets: amqps/mqtts URLs, ca.crt
  tenancy:
    allowedNamespaces: ["team-*"]             # these declare anything, no policy needed
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariTenancyPolicy
metadata: { name: shop }
spec:
  namespaces: [shop]
  addresses: ["shop.#"]
  users: ["shop-*"]
  grants:
    - addresses: ["shop.#"]
      permissions: [send, consume, browse]
```

A service's chart declares what it uses:

```yaml
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: orders }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.orders
  routing: [anycast]
  queues: [{ name: shop.orders, maxConsumers: 4 }]
  settings: { deadLetterAddress: shop.dla, maxDeliveryAttempts: 5 }
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: api }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  username: shop-api                           # Secret api-kalahari
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariPermission
metadata: { name: api }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  users: [api]
  rules:
    - addresses: [shop.orders]
      permissions: [send, consume]
```

```sh
kubectl get kalahariaddresses,kalahariusers,kalaharipermissions
```

Each resource reports `Ready`, `Conflict` (another resource, or the broker's
own file, holds it) and `Error` (`PolicyRefused`, `BrokerNotFound`,
`BrokerUnreachable`…).

A `KalahariDivert` copies (or, `exclusive`, moves) what reaches one address
to another, the messages its `filter` selector matches; a namespace declares
one only if it may declare both addresses:

```yaml
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariDivert
metadata: { name: invoices, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.inbound
  forwardingAddress: shop.invoices
  exclusive: true
  filter: "kind = 'invoice'"
```

The user's Secret holds `username`, `password`, `host`, the ports and the
URLs; with the broker's `clientTls`, `amqps://` and `mqtts://` URLs and the
CA bundle (`ca.crt`) to verify the broker with.

In a Kalahari cluster of several nodes, `Ready` means the node that answered
the operator accepted the object; the other nodes apply it asynchronously,
shortly after, and a client connected to one of them may be refused until
then (it succeeds on reconnecting): the documentation's Deployed brokers
page, Declared objects across nodes.

### Tenancy

**A resource is declared if it is in the broker's own namespace, in a
namespace the broker's `tenancy.allowedNamespaces` names, or within a
`KalahariTenancyPolicy` of its namespace; anything else is refused**
(`Error`, reason `PolicyRefused`) and nothing of it reaches the broker.

Who declares what, and where:

| What | Where | Who | Declares |
|---|---|---|---|
| Operator chart | its release namespace (`kalahari-system`) | cluster administrators | The operator and the CRDs. No tenancy rule: it opens no namespace. |
| `KalahariBroker` | the broker's namespace (`messaging`) | platform team | The broker, and `spec.tenancy.allowedNamespaces`: the namespaces allowed everything in it. |
| `KalahariTenancyPolicy` | cluster-scoped | platform team | Optional: what a namespace the broker does not name may declare (addresses, user names, certificate subjects, grants). |
| `KalahariAddress`, `KalahariUser`, `KalahariPermission`, `KalahariDivert` | each service's namespace | each service's chart | What the service uses; `brokerRef` names the broker. |
| `kalahari.toml` | the broker's ConfigMap, or a `KalahariCluster`'s `config` | platform team | The broker's base configuration. Not subject to tenancy; it wins on a conflict. |

What is allowed, case by case:

| The platform team configured | The broker's namespace | Any other namespace |
|---|---|---|
| Nothing: no `allowedNamespaces`, no policy (the default) | everything | refused (`PolicyRefused`) |
| `allowedNamespaces: ["*"]` (a trusted cluster) | everything | everything |
| `allowedNamespaces: [shop, "team-*"]` | everything | `shop`, `team-a`…: everything; the others refused, unless a policy allows them |
| A `KalahariTenancyPolicy` for `billing` | everything | `billing`: what the policy allows; the others refused, unless named by `allowedNamespaces` |

`allowedNamespaces` and policies add up: a policy only opens, it never
restricts a namespace the broker names. Names are globs (`*` matches any run
of characters). A `KalahariCluster` takes the same `spec.tenancy` and writes
it to its `KalahariBroker`.

| Your cluster | Configure |
|---|---|
| A development cluster, or a single team | `allowedNamespaces: ["*"]` |
| Several teams that trust each other | `allowedNamespaces`: their namespaces, or a prefix (`"team-*"`) |
| Teams that must be kept apart | not in `allowedNamespaces`; a `KalahariTenancyPolicy` each |

A policy or `allowedNamespaces` changed: every resource is checked again
within seconds; what is no longer allowed reports `PolicyRefused`, and what
the broker already holds of it stays until the resource is deleted.

What a refusal looks like for the service's developer:

```console
$ kubectl -n billing get kalahariaddress
NAME       ADDRESS            READY   REASON          AGE
invoices   billing.invoices   False   PolicyRefused   2m
$ kubectl -n billing get kalahariaddress invoices -o jsonpath='{.status.conditions[?(@.type=="Error")].message}'
billing.invoices is outside the addresses the tenancy policies allow this namespace
```

A `KalahariUser`'s Secret is written only once the broker has applied the
user: a refused one gets none, and a pod reading its credentials from it stays
in `CreateContainerConfigError` (`secret "api-kalahari" not found`). A user
refused after it was applied keeps its Secret, as the broker keeps the user.
The fix is the platform team's: add the namespace to the broker's
`allowedNamespaces`, or a policy that allows it; or the developer picks what
the namespace's policy covers. Once allowed, the resource is declared within
seconds, nothing to re-apply.

The broker's own `kalahari.toml` keeps working: it is the broker's base
configuration and tenancy does not apply to it. On a conflict the file wins:
a resource declaring an address, queue, address settings, user or
certificate subject the file declares is refused by the broker (`409`), the
file's object stays untouched, and the resource reports `Conflict` (`Ready`
`False`, reason `Conflict`) with the broker's reason, such as `address
shop.orders is declared in the configuration file`. As with a refusal, a
`KalahariUser` in conflict gets no Secret (one written before is removed), so
a pod using it stays in `CreateContainerConfigError` until the conflict
clears: another name in the resource, or the object removed from the file.

The broker must be a Kalahari release whose admin API has declared objects
(`/api/v1/declared`).

## Build and test

```sh
cargo test                                    # unit tests
cargo clippy --all-targets -- -D warnings
cargo run -- crds --core                      # the CRDs, as in the chart
docker build -t kalahari-operator:dev .       # the image
OPERATOR_IMAGE=… KALAHARI_IMAGE=… e2e/run.sh  # end to end, on a cluster made for it (k3d)
OPERATOR_IMAGE=… KALAHARI_IMAGE=… KALAHARI_IMAGE_NEXT=… e2e/cluster.sh  # KalahariCluster end to end
```

`cargo build --no-default-features` builds the operator without
`KalahariCluster` (brokers deployed by the operator, off in the chart by
default: `cluster.enabled`). A `KalahariCluster`'s listeners are TLS only,
AMQPS on 5671 and MQTTS on 8883; `plainListeners: true` adds plain AMQP and
MQTT, for a network nothing untrusted reaches.

## Licence

MIT OR Apache-2.0, at your option.
