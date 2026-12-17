# Changelog

## Unreleased

- `KalahariBroker`: a Kalahari broker the operator declares objects in (its
  admin API, credentials, CA, the host clients connect to).
- `KalahariAddress`: an address with its queues and settings (dead letters,
  delivery attempts, redelivery, expiry, size and full policy, consumers),
  `shared` between resources, and a `deletionPolicy` (`Retain`,
  `DeleteIfEmpty` by default, `Delete`).
- `KalahariUser`: a user with a generated password written to a Secret the
  service mounts (username, password, host, ports, URLs), or a client
  certificate subject; resource limits.
- `KalahariPermission`: `send`, `consume`, `browse`, `manage` and the queue
  and address permissions on address patterns, for users of the namespace.
- `KalahariTenancyPolicy` (cluster-scoped): which namespaces may declare
  which address patterns, user names, certificate subjects and grants;
  anything outside is refused (`Error`, `PolicyRefused`).
- Every resource reports `Ready`, `Conflict` and `Error` with its
  `observedGeneration`; validation in the schema (CEL), no webhook.
- Objects are owned on the broker (`k8s:<namespace>/<kind>/<name>/<uid>`),
  declared again when the broker loses its state (its instance changes) and
  periodically; finalizers remove them; orphans are cleaned up.
- An address or user claimed by two resources stays with the older one; the
  other reports `Conflict`.
- Helm chart (`oci://registry-1.docker.io/softwarity/kalahari-operator-chart`)
  and image (`docker.io/softwarity/kalahari-operator`, linux/amd64 and
  linux/arm64, non-root, distroless).
- `KalahariCluster` (behind the `cluster` build feature and the chart's
  `cluster.enabled`, off by default): a broker deployed by the operator.
