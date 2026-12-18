#!/usr/bin/env bash
# The broker chart (charts/kalahari-chart) rendered with several values
# (charts/kalahari-chart/ci/*.yaml): lint, and what each must hold.
#
#   e2e/kalahari-chart-template.sh
set -euo pipefail
cd "$(dirname "$0")/../charts/kalahari-chart"
fails=0
render() { helm template t . -n ns "$@"; }
has() { # what rendered pattern
  if ! grep -qE -- "$3" <<<"$2"; then echo "FAILED ($1): no /$3/"; fails=$((fails + 1)); fi
}
hasnt() {
  if grep -qE -- "$3" <<<"$2"; then echo "FAILED ($1): /$3/ found"; fails=$((fails + 1)); fi
}
refused() { # what message helm-args...
  local what=$1 said=$2; shift 2
  local out
  if out=$(render "$@" 2>&1); then echo "FAILED ($what): rendered"; fails=$((fails + 1)); return; fi
  grep -q -- "$said" <<<"$out" || { echo "FAILED ($what): $out"; fails=$((fails + 1)); }
}

helm lint . >/dev/null
for f in ci/*.yaml; do helm lint . -f "$f" >/dev/null; done

d=$(render)
has default "$d" 'kalahari.toml: \|'
has default "$d" 'password_file = "/etc/kalahari/secrets/admin/password"'
has default "$d" 'mountPath: /etc/kalahari/config, readOnly: true'
has default "$d" 'command: \["kalahari", "--config", "/etc/kalahari/config"\]'
has default "$d" 'readOnlyRootFilesystem: true'
has default "$d" 'runAsNonRoot: true'
has default "$d" 'volumeClaimTemplates:'
has default "$d" 'httpGet: \{ path: /health, port: admin, scheme: HTTP \}'
has default "$d" 'name: t-admin'
has default "$d" 'auto_create_addresses = false'
has default "$d" 'auto_create_queues = false'
hasnt default "$d" 'subPath'
hasnt default "$d" 'checksum/'
hasnt default "$d" 'kind: KalahariBroker'
hasnt default "$d" 'kind: ServiceMonitor'
hasnt default "$d" 'name: amqps'
hasnt default "$d" 'kalahari-operator'

t=$(render -f ci/tls-values.yaml)
has tls "$t" 'name = "amqps"'
has tls "$t" 'name = "mqtt-ws"'
has tls "$t" 'cert = "/etc/kalahari/tls/tls.crt"'
has tls "$t" 'secretName: kalahari-tls'
has tls "$t" 'port: 5671'
has tls "$t" 'port: 8080'
has tls "$t" 'scheme: HTTPS'
has tls "$t" 'kind: ServiceMonitor'
has tls "$t" 'type: LoadBalancer'

o=$(render -f ci/operator-values.yaml)
has operator "$o" 'kind: KalahariBroker'
has operator "$o" 'adminUrl: http://t.ns.svc:8161'
has operator "$o" 'credentialsSecret: t-operator'
has operator "$o" 'host: t.ns.svc'
has operator "$o" '- team-\*'
has operator "$o" 'name = "kalahari-operator"'
has operator "$o" 'password_file = "/etc/kalahari/secrets/operator/password"'
has operator "$o" 'mountPath: /etc/kalahari/secrets/operator'
c=$(render -f ci/operator-values.yaml --set tls.secretName=k-tls --set operator.clientTls=true)
has operator-tls "$c" 'amqpPort: 5671'
has operator-tls "$c" 'ca: \{ name: k-tls, key: ca.crt \}'

s=$(render -f ci/secrets-values.yaml)
has secrets "$s" 'mountPath: /etc/kalahari/secrets/bridge'
has secrets "$s" 'secretName: bridge-credentials'
has secrets "$s" 'secretName: my-admin'
has secrets "$s" 'remote_file = "/etc/kalahari/secrets/bridge/remote"'
has secrets "$s" 'mountPath: /etc/kalahari/components'
has secrets "$s" 'emptyDir: \{\}'
hasnt secrets "$s" 'name: t-admin$'
hasnt secrets "$s" 'volumeClaimTemplates'

a=$(render -f ci/artemis-values.yaml)
has artemis "$a" 'broker.xml: \|'
hasnt artemis "$a" 'kalahari.toml: \|'
e=$(render --set existingConfigMap=mine)
has existing "$e" 'configMap: \{ name: mine \}'
hasnt existing "$e" 'kind: ConfigMap'

refused "a secret named admin" "the chart's own name" --set 'secrets[0].name=admin' --set 'secrets[0].secretName=x'
refused "clientTls without tls" "needs tls.secretName" --set operator.enabled=true --set operator.clientTls=true
refused "a port that is no number" "amqp" --set service.ports.amqp=x

[ "$fails" = 0 ] && echo "kalahari-chart: every rendering as expected" || exit 1
