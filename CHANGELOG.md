# Changelog

## Unreleased

- Released with Kalahari, under its version: Kalahari's release starts the
  operator's, which runs the end-to-end tests (now `KalahariCluster` too)
  against that broker image, then publishes the operator and both charts
  as the same X.Y.Z. The broker's chart runs the Kalahari version it was
  released with unless `image.tag` names another.
- `KalahariCluster`: each node's configuration follows the broker's named
  cluster: `[cluster] node` is the pod's name (`<name>-0`, `<name>-1`…),
  `members` every node's cluster listener on the headless Service, and the
  port between the nodes is a listener of protocol `cluster` (mutual TLS,
  `client_auth = "required"`). Nodes join and leave by name
  (`POST /api/v1/cluster/nodes` with `name` and `address`,
  `DELETE /api/v1/cluster/nodes/<name>`); their client addresses are those
  they announce. The pods' and Services' port `raft` is named `cluster`.
  Needs a broker that names its cluster nodes.
- `KalahariCluster`: a rolling upgrade drains each node before restarting
  its pod (`POST /api/v1/cluster/nodes/<name>/drain`): its partitions are
  led by the others while the cluster is whole, and its pod is restarted
  once it leads none. Back with the new template and ready, it is
  undrained before the next pod. The node being drained is named in the
  annotation `kalahari.softwarity.io/draining`; a node drained by hand is
  never undrained by the operator. A drain the broker refuses (a majority
  drained already) restarts the pod all the same.
- `kalahari-chart`, the broker's Helm chart
  (`oci://registry-1.docker.io/softwarity/kalahari-chart`, and its package
  attached to each GitHub release): one Kalahari broker, `configToml` (raw
  TOML through `tpl`) or `existingConfigMap` or `brokerXml`, mounted as a
  directory so that `helm upgrade` reloads it without a restart; `secrets`
  mounted at `/etc/kalahari/secrets/<name>/` for the TOML's `*_file`
  fields; the administrator's Secret generated and kept across upgrades;
  `tls`, `persistence`, `service`, `probes` on `/health`,
  `metrics.serviceMonitor`, `extraVolumes`; non-root, read-only root file
  system. `operator.enabled` (off by default) adds the operator's user, its
  Secret and a `KalahariBroker` for the release, after the operator's
  chart.
- `KalahariCluster`: `spec.extraVolumes` and `spec.extraVolumeMounts`
  (standard pod volumes and container mounts) added to each broker pod,
  for the components of interceptors (a ConfigMap, an image volume…). The
  operator's volume names and paths are refused (`Invalid`).
- `KalahariBroker`: a Kalahari broker the operator declares objects in (its
  admin API, credentials, CA, the host clients connect to).
- `KalahariAddress`: an address with its queues and settings (dead letters,
  delivery attempts, redelivery, expiry, size and full policy, consumers),
  `shared` between resources, and a `deletionPolicy` (`Retain`,
  `DeleteIfEmpty` by default, `Delete`).
- `KalahariUser`: a user with a generated password written to a Secret the
  service mounts (username, password, host, ports, URLs), or a client
  certificate subject; resource limits. With the broker's `clientTls`, the
  Secret holds `amqps://` and `mqtts://` URLs and the CA bundle (`ca.crt`)
  clients verify the broker with.
- `KalahariPermission`: `send`, `consume`, `browse`, `manage` and the queue
  and address permissions on address patterns, for users of the namespace.
- `KalahariDivert`: a divert on its broker (`address`,
  `forwardingAddress`, `exclusive`, a selector `filter`), named
  `<namespace>.<name>`, removed with the resource. A namespace declares
  one only if it may declare both addresses (`PolicyRefused` otherwise);
  a divert of that name in the broker's file is a `Conflict`. Needs a
  broker with declared diverts (`/api/v1/declared/diverts`).
- `KalahariTenancyPolicy` (cluster-scoped): which namespaces may declare
  which address patterns, user names, certificate subjects and grants;
  anything outside is refused (`Error`, `PolicyRefused`).
- A `KalahariUser`'s Secret is written once the broker has applied the user,
  never for a user in `Conflict` (the broker's file or an older resource
  holds the name; a Secret written before is removed): a pod using it waits
  in `CreateContainerConfigError` instead of signing in with credentials the
  broker refuses.
- `KalahariBroker` and `KalahariCluster`: `spec.tenancy.allowedNamespaces`,
  the namespaces (globs, `["*"]` every one) that declare anything in the
  broker without a policy. Absent: only the broker's own namespace; any
  other, what a `KalahariTenancyPolicy` allows. A change checks every
  resource again within seconds.
- Every resource reports `Ready`, `Conflict` and `Error` with its
  `observedGeneration`; validation in the schema (CEL), no webhook.
- Objects are owned on the broker (`k8s:<namespace>/<kind>/<name>/<uid>`),
  declared again when the broker loses its state (its instance changes) and
  periodically; finalizers remove them; orphans are cleaned up.
- An address or user claimed by two resources stays with the older one; the
  other reports `Conflict`.
- Leader election: several replicas of the operator (the chart's
  `replicas`), only the holder of a `coordination.k8s.io` Lease reconciling;
  a follower takes over when the leader dies (15 s) or stops (at once).
- In a Kalahari cluster, declared objects reach the other nodes
  asynchronously: `Ready` means the broker accepted them (documented).
- Helm chart (`oci://registry-1.docker.io/softwarity/kalahari-operator-chart`)
  and image (`docker.io/softwarity/kalahari-operator`, linux/amd64 and
  linux/arm64, non-root, distroless).
- `KalahariCluster` (behind the `cluster` build feature and the chart's
  `cluster.enabled`, off by default): a broker deployed by the operator. Its
  listeners are TLS only (AMQPS 5671, MQTTS 8883) unless `plainListeners`
  adds the plain ones; its users' Secrets carry the cluster's CA.
