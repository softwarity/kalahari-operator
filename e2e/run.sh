#!/usr/bin/env bash
# End-to-end test of the operator on a Kubernetes cluster (k3d in CI).
#
#   OPERATOR_IMAGE=kalahari-operator:e2e KALAHARI_IMAGE=softwarity/kalahari:x e2e/run.sh
#
# Both images must be pullable by the cluster (k3d image import). Uses the
# current KUBECONFIG: run it on a cluster made for it.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${OPERATOR_IMAGE:?}" "${KALAHARI_IMAGE:?}"
T=180s
step() { printf '\n=== %s\n' "$*"; }
fail() { echo "FAILED: $*" >&2; diagnose; exit 1; }
diagnose() {
  kubectl get kalaharibrokers,kalahariaddresses,kalahariusers,kalaharipermissions -A -o wide || true
  kubectl -n kalahari-system logs -l app.kubernetes.io/name=kalahari-operator --tail=80 --prefix || true
}
cond() { # kind/name namespace condition reason-or-empty
  local q='{.status.conditions[?(@.type=="'"$3"'")].status}'
  kubectl wait -n "$2" "$1" --for=jsonpath="$q"=True --timeout=$T >/dev/null || fail "$1 in $2: $3 not True"
  if [ -n "${4:-}" ]; then
    local r; r=$(kubectl get -n "$2" "$1" -o jsonpath='{.status.conditions[?(@.type=="'"$3"'")].reason}')
    [ "$r" = "$4" ] || fail "$1 in $2: $3 reason $r, not $4"
  fi
  echo "ok: $1 ($2) $3${4:+ $4}"
}
admin() { # GET a path of the broker's admin API
  kubectl -n messaging exec kalahari-0 -- sh -c \
    'wget -qO- --header "Authorization: Basic $(printf %s operator:e2e-admin-password | base64)" http://127.0.0.1:8161'"$1"
}
declared() { admin /api/v1/declared; }
client() { # a service's pod: subscribes, publishes, receives with the generated user
  sed "s/JOB_NAME/$1/" e2e/client-job.yaml | kubectl apply -f - >/dev/null
  kubectl -n shop wait job/"$1" --for=condition=Complete --timeout=$T >/dev/null \
    || { kubectl -n shop logs job/"$1" || true; fail "client $1"; }
  echo "ok: $1 sent and received $(kubectl -n shop logs job/"$1" | tail -1 | tr -d '\n' | head -c 40)"
}

step "install: the chart (CRDs, RBAC, operator)"
repo=${OPERATOR_IMAGE%:*}; tag=${OPERATOR_IMAGE##*:}
helm upgrade --install kalahari-operator charts/kalahari-operator-chart -n kalahari-system --create-namespace \
  --set image.repository="$repo" --set image.tag="$tag" --set image.pullPolicy=IfNotPresent \
  --set resyncSeconds=3600 --set replicas=2 --wait --timeout 3m

step "leader election: one replica of two leads"
leader() { kubectl -n kalahari-system get lease kalahari-operator -o jsonpath='{.spec.holderIdentity}'; }
for _ in $(seq 1 30); do [ -n "$(leader)" ] && break; sleep 2; done
first=$(leader)
kubectl -n kalahari-system get pod "$first" >/dev/null || fail "the lease's holder ($first) is no pod"
echo "ok: $first leads"

step "a broker, and its KalahariBroker"
sed "s#KALAHARI_IMAGE#$KALAHARI_IMAGE#" e2e/broker.yaml | kubectl apply -f -
kubectl -n messaging rollout status statefulset/kalahari --timeout=$T
cond kalaharibroker/kalahari messaging Ready

step "declare: a service's address, user and permission"
kubectl apply -f e2e/shop.yaml
for r in kalahariaddress/events kalahariaddress/orders kalahariuser/app kalaharipermission/app; do cond "$r" shop Ready; done
kubectl -n shop get secret app-kalahari -o jsonpath='{.data.password}' | grep -q . || fail "no generated password"
declared | grep -q '"name":"shop.orders"' || fail "shop.orders not on the broker"
declared | grep -q '"max_consumers":4' || fail "its queue's maxConsumers not on the broker"

step "send and receive with the generated user"
client send-receive-1

step "conflict: another resource claims shop.events"
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: events-again, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.events
  routing: [multicast]
YAML
cond kalahariaddress/events-again shop Conflict
cond kalahariaddress/events shop Ready

step "policy: a namespace without one is refused"
kubectl create namespace rogue --dry-run=client -o yaml | kubectl apply -f -
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: steal, namespace: rogue }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.orders
  routing: [anycast]
YAML
cond kalahariaddress/steal rogue Error PolicyRefused
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: outside, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: billing.invoices
  routing: [anycast]
YAML
cond kalahariaddress/outside shop Error PolicyRefused
declared | grep -q billing.invoices && fail "a refused address reached the broker"

step "broker restart, its data lost: everything declared again"
# The periodic resync is an hour away: only the instance's change brings
# the objects back.
before=$(admin /api/v1/config | sed 's/.*"instance":{\([^}]*\)}.*/\1/')
kubectl -n messaging delete pod kalahari-0 --wait
kubectl -n messaging rollout status statefulset/kalahari --timeout=$T
back() { local d; d=$(declared 2>/dev/null) || return 1
  for n in shop-app shop.orders shop.events shop.app.0.0; do
    echo "$d" | grep -q "\"name\":\"$n\"" || return 1; done; }
for i in $(seq 1 60); do back && break; sleep 2; done
back || fail "not everything declared again after the broker's loss: $(declared)"
after=$(admin /api/v1/config | sed 's/.*"instance":{\([^}]*\)}.*/\1/')
[ "$before" != "$after" ] || fail "the broker's instance did not change"
echo "ok: instance $before -> $after, declared again"
client send-receive-2

step "leader election: the leader's pod goes, the other replica takes over"
kubectl -n kalahari-system delete pod "$first" --wait
for _ in $(seq 1 30); do l=$(leader); [ -n "$l" ] && [ "$l" != "$first" ] && break; sleep 2; done
[ -n "$l" ] && [ "$l" != "$first" ] || fail "no replica took the lease over from $first"
echo "ok: $l leads"

step "delete: the resources go, and so do their objects on the broker"
kubectl -n shop delete kalahariaddress events-again outside --wait --timeout=$T
kubectl -n rogue delete kalahariaddress steal --wait --timeout=$T
kubectl -n shop delete kalaharipermission app --wait --timeout=$T
kubectl -n shop delete kalahariuser app --wait --timeout=$T
kubectl -n shop delete kalahariaddress events orders --wait --timeout=$T
out=$(declared)
echo "$out" | grep -q '"owner"' && fail "objects left on the broker: $out"
kubectl -n shop get secret app-kalahari >/dev/null 2>&1 && {
  sleep 5; kubectl -n shop get secret app-kalahari >/dev/null 2>&1 && fail "the user's Secret is left"; }
echo "ok: nothing left on the broker"

printf '\nE2E PASSED\n'
