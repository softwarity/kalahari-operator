#!/usr/bin/env bash
# End-to-end test of KalahariCluster (the `cluster` feature, off in the
# chart by default): one node; three nodes; scaled to four and back; a
# rolling upgrade one node at a time; objects declared in it over HTTPS.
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
nodes() {
  kubectl -n kc exec three-0 -- sh -c 'wget -qO- --no-check-certificate --header "Authorization: Basic $(printf %s $KALAHARI_USER:$KALAHARI_PASSWORD | base64)" https://127.0.0.1:8161/api/v1/cluster' \
    | grep -o '"nodes":\[[0-9,]*\]'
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
[ "$(nodes)" = '"nodes":[1,2,3,4]' ] || fail "four members: $(nodes)"
kubectl -n kc patch kalaharicluster three --type merge -p '{"spec":{"replicas":3}}'
phase three Running/3/True
[ "$(nodes)" = '"nodes":[1,2,3]' ] || fail "three members: $(nodes)"
kubectl -n kc patch kalaharicluster three --type merge -p "{\"spec\":{\"image\":\"$KALAHARI_IMAGE_NEXT\"}}"
for _ in $(seq 1 100); do
  imgs=$(kubectl -n kc get pods -l app.kubernetes.io/instance=three -o jsonpath='{.items[*].spec.containers[0].image}')
  ok=$(echo "$imgs" | tr ' ' '\n' | grep -c "^$KALAHARI_IMAGE_NEXT$" || true)
  [ "$ok" = 3 ] && break; sleep 6
done
[ "$ok" = 3 ] || fail "upgrade: $imgs"
phase three Running/3/True
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: jobs, namespace: kc }
spec:
  brokerRef: { name: three }
  routing: [anycast]
YAML
kubectl -n kc wait kalahariaddress/jobs --for=condition=Ready --timeout=120s
kubectl -n kc delete kalahariaddress jobs --wait --timeout=120s
printf '\nCLUSTER E2E PASSED\n'
