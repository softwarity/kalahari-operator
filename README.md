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

## Use

The platform team points the operator at a broker, and says what a
namespace may declare:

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

The user's Secret holds `username`, `password`, `host`, the ports and the
URLs; with the broker's `clientTls`, `amqps://` and `mqtts://` URLs and the
CA bundle (`ca.crt`) to verify the broker with.

In a Kalahari cluster of several nodes, `Ready` means the node that answered
the operator accepted the object; the other nodes apply it asynchronously,
shortly after, and a client connected to one of them may be refused until
then (it succeeds on reconnecting): the documentation's Deployed brokers
page, Declared objects across nodes.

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
