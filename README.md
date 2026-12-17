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

The chart installs the CRDs, the operator (one replica, non-root, read-only
root file system) and its RBAC: its own resources, Secrets by name (no list
or watch), namespaces' labels.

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

The broker must be a Kalahari release whose admin API has declared objects
(`/api/v1/declared`).

## Build and test

```sh
cargo test                                    # unit tests
cargo clippy --all-targets -- -D warnings
cargo run -- crds --core                      # the CRDs, as in the chart
docker build -t kalahari-operator:dev .       # the image
OPERATOR_IMAGE=… KALAHARI_IMAGE=… e2e/run.sh  # end to end, on a cluster made for it (k3d)
```

`cargo build --no-default-features` builds the operator without
`KalahariCluster` (brokers deployed by the operator, off in the chart by
default).

## Licence

MIT OR Apache-2.0, at your option.
