#!/usr/bin/env bash
# End-to-end test of KalahariCluster (the `cluster` feature, off in the
# chart by default): one node; three nodes; scaled to four and back; a
# rolling upgrade one node at a time; clients on TLS only by default;
# objects declared in it over HTTPS reach every node, where a user signs in
# with its generated Secret (AMQP over TLS, the cluster's CA).
#
#   OPERATOR_IMAGE=… KALAHARI_IMAGE=… KALAHARI_IMAGE_NEXT=… e2e/cluster.sh
#
# KALAHARI_IMAGE_NEXT: another tag (it may be the same image retagged).
set -euo pipefail
cd "$(dirname "$0")/.."
: "${OPERATOR_IMAGE:?}" "${KALAHARI_IMAGE:?}" "${KALAHARI_IMAGE_NEXT:?}"
fail() { echo "FAILED: $*" >&2; kubectl -n kc get kalahariclusters,pods -o wide || true; exit 1; }
phase() { # cluster expected-phase/members/ready, within 6 minutes
  for _ in $(seq 1 60); do
    p=$(kubectl -n kc get kalaharicluster "$1" -o jsonpath='{.status.phase}/{.status.members}/{.status.conditions[?(@.type=="Ready")].status}')
    [ "$p" = "$2" ] && { echo "ok: $1 $p"; return; }
    sleep 6
  done
  fail "$1: $p, not $2"
}
node_get() { # pod path: GET from that node's admin API
  kubectl -n kc exec "$1" -- sh -c 'wget -qO- --no-check-certificate --header "Authorization: Basic $(printf %s $KALAHARI_USER:$KALAHARI_PASSWORD | base64)" https://127.0.0.1:8161'"$2"
}
nodes() { node_get three-0 /api/v1/cluster | grep -o '"name":"[^"]*"' | cut -d'"' -f4 | sort | paste -sd, -; }
amqps_client() { # job target-host: AMQP over TLS with kc's user Secret, to jobs
  sed -e "s/__JOB__/$1/" -e "s/__NS__/kc/" -e "s/__SECRET__/app-kalahari/" -e "s/__ADDRESS__/jobs/" -e "s/__TARGET__/${2:-}/" \
    e2e/amqps-job.yaml | kubectl apply -f - >/dev/null
  kubectl -n kc wait job/"$1" --for=condition=Complete --timeout=180s >/dev/null \
    || { kubectl -n kc logs job/"$1" || true; fail "client $1"; }
  echo "ok: $1${2:+ ($2)}: $(kubectl -n kc logs job/"$1" | tail -1)"
}
repo=${OPERATOR_IMAGE%:*}; tag=${OPERATOR_IMAGE##*:}
helm upgrade --install kalahari-operator charts/kalahari-operator-chart -n kalahari-system --create-namespace \
  --set image.repository="$repo" --set image.tag="$tag" --set cluster.enabled=true \
  --set cluster.defaultImage="$KALAHARI_IMAGE" --wait --timeout 3m
kubectl create namespace kc --dry-run=client -o yaml | kubectl apply -f -
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariCluster
metadata: { name: one, namespace: kc }
spec:
  replicas: 1
  storage: { ephemeral: true }
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariCluster
metadata: { name: three, namespace: kc }
spec:
  replicas: 3
  storage: { size: 256Mi }
YAML
phase one Running/1/True
phase three Running/3/True
kubectl -n kc patch kalaharicluster three --type merge -p '{"spec":{"replicas":4}}'
phase three Running/4/True
[ "$(nodes)" = three-0,three-1,three-2,three-3 ] || fail "four members: $(nodes)"
kubectl -n kc patch kalaharicluster three --type merge -p '{"spec":{"replicas":3}}'
phase three Running/3/True
[ "$(nodes)" = three-0,three-1,three-2 ] || fail "three members: $(nodes)"
kubectl -n kc patch kalaharicluster three --type merge -p "{\"spec\":{\"image\":\"$KALAHARI_IMAGE_NEXT\"}}"
for _ in $(seq 1 100); do
  imgs=$(kubectl -n kc get pods -l app.kubernetes.io/instance=three -o jsonpath='{.items[*].spec.containers[0].image}')
  ok=$(echo "$imgs" | tr ' ' '\n' | grep -c "^$KALAHARI_IMAGE_NEXT$" || true)
  [ "$ok" = 3 ] && break; sleep 6
done
[ "$ok" = 3 ] || fail "upgrade: $imgs"
phase three Running/3/True
# Clients connect with TLS only: no plain listener, no plain port.
ports=$(kubectl -n kc get service three -o jsonpath='{.spec.ports[*].name}')
[ "$ports" = "amqps mqtts admin" ] || fail "the Service's ports: $ports"
kubectl -n kc get configmap three-config -o jsonpath='{.data.node-1\.toml}' | grep -q allow_plain_without_tls \
  && fail "a plain listener in node 1's configuration"
echo "ok: TLS only (ports: $ports)"
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: jobs, namespace: kc }
spec:
  brokerRef: { name: three }
  routing: [anycast]
  queues: [{ name: jobs }]
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: app, namespace: kc }
spec:
  brokerRef: { name: three }
  username: kc-app
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariPermission
metadata: { name: app, namespace: kc }
spec:
  brokerRef: { name: three }
  users: [app]
  rules:
    - addresses: [jobs]
      permissions: [send, consume]
YAML
for r in kalahariaddress/jobs kalahariuser/app kalaharipermission/app; do
  kubectl -n kc wait "$r" --for=condition=Ready --timeout=120s
done
[ "$(kubectl -n kc get secret app-kalahari -o jsonpath='{.data.ca\.crt}')" = \
  "$(kubectl -n kc get secret three-tls -o jsonpath='{.data.ca\.crt}')" ] || fail "the user's ca.crt is not the cluster's CA"
# Declared through the Service (one node), on every node.
for i in 0 1 2; do
  ok=0
  for _ in $(seq 1 30); do
    d=$(node_get three-$i /api/v1/declared || true)
    echo "$d" | grep -q '"name":"kc-app"' && echo "$d" | grep -q '"name":"jobs"' && { ok=1; break; }
    sleep 2
  done
  [ $ok = 1 ] || fail "three-$i: the user or the address not declared there: $d"
done
echo "ok: the address and the user on every node"
amqps_client amqps-service
for i in 0 1 2; do amqps_client amqps-node-$i three-$i.three-nodes.kc.svc; done
kubectl -n kc delete kalaharipermission app --wait --timeout=120s
kubectl -n kc delete kalahariuser app --wait --timeout=120s
kubectl -n kc delete kalahariaddress jobs --wait --timeout=120s
printf '\nCLUSTER E2E PASSED\n'
