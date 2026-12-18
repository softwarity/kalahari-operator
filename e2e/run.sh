#!/usr/bin/env bash
# End-to-end test of the operator on a Kubernetes cluster (k3d in CI).
#
#   OPERATOR_IMAGE=kalahari-operator:e2e KALAHARI_IMAGE=softwarity/kalahari:x e2e/run.sh
#
# Both images must be pullable by the cluster (k3d image import); the
# clients' images (eclipse-mosquitto, node) are pulled. Uses the current
# KUBECONFIG: run it on a cluster made for it. Needs openssl.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${OPERATOR_IMAGE:?}" "${KALAHARI_IMAGE:?}"
T=180s
step() { printf '\n=== %s\n' "$*"; }
fail() { echo "FAILED: $*" >&2; diagnose; exit 1; }
diagnose() {
  kubectl get kalaharibrokers,kalahariaddresses,kalahariusers,kalaharipermissions,kalaharidiverts -A -o wide || true
  kubectl -n messaging logs kalahari-0 --tail=30 || true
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

amqps_client() { # job secret address: AMQP over TLS, the broker checked with the Secret's ca.crt
  sed -e "s/__JOB__/$1/" -e "s/__NS__/shop/" -e "s/__SECRET__/$2/" -e "s/__ADDRESS__/$3/" -e "s/__TARGET__//" \
    e2e/amqps-job.yaml | kubectl apply -f - >/dev/null
  kubectl -n shop wait job/"$1" --for=condition=Complete --timeout=$T >/dev/null \
    || { kubectl -n shop logs job/"$1" || true; fail "client $1"; }
  echo "ok: $1: $(kubectl -n shop logs job/"$1" | tail -1)"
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

step "a broker, and its KalahariBrokers: clients without TLS, and with"
# The TLS listeners' certificate, signed by a private CA.
tls=$(mktemp -d); trap 'rm -rf "$tls"' EXIT
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=e2e-ca -keyout "$tls/ca.key" -out "$tls/ca.crt" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj /CN=kalahari.messaging.svc -keyout "$tls/tls.key" -out "$tls/tls.csr" 2>/dev/null
printf 'subjectAltName=DNS:kalahari.messaging.svc,DNS:kalahari.messaging.svc.cluster.local\nextendedKeyUsage=serverAuth\n' > "$tls/ext"
openssl x509 -req -in "$tls/tls.csr" -CA "$tls/ca.crt" -CAkey "$tls/ca.key" -CAcreateserial -days 2 \
  -extfile "$tls/ext" -out "$tls/tls.crt" 2>/dev/null
kubectl create namespace messaging --dry-run=client -o yaml | kubectl apply -f -
kubectl -n messaging create secret generic kalahari-tls --from-file="$tls/ca.crt" --from-file="$tls/tls.crt" \
  --from-file="$tls/tls.key" --dry-run=client -o yaml | kubectl apply -f -
sed "s#KALAHARI_IMAGE#$KALAHARI_IMAGE#" e2e/broker.yaml | kubectl apply -f -
kubectl -n messaging rollout status statefulset/kalahari --timeout=$T
cond kalaharibroker/kalahari messaging Ready
cond kalaharibroker/kalahari-tls messaging Ready

step "declare: a service's address, user and permission"
kubectl apply -f e2e/shop.yaml
for r in kalahariaddress/events kalahariaddress/orders kalahariuser/app kalaharipermission/app; do cond "$r" shop Ready; done
kubectl -n shop get secret app-kalahari -o jsonpath='{.data.password}' | grep -q . || fail "no generated password"
declared | grep -q '"name":"shop.orders"' || fail "shop.orders not on the broker"
declared | grep -q '"max_consumers":4' || fail "its queue's maxConsumers not on the broker"

step "send and receive with the generated user"
client send-receive-1

step "a divert: what reaches shop.events is copied to shop.audit; one outside the namespace's addresses is refused"
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: audit, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.audit
  routing: [anycast]
  deletionPolicy: Delete
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariDivert
metadata: { name: copy-events, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.events
  forwardingAddress: shop.audit
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariDivert
metadata: { name: leak, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.events
  forwardingAddress: billing.audit
YAML
for r in kalahariaddress/audit kalaharidivert/copy-events; do cond "$r" shop Ready; done
cond kalaharidivert/leak shop Error PolicyRefused
declared | grep -q '"name":"shop.copy-events"' || fail "the divert is not on the broker"
declared | grep -q '"name":"shop.leak"' && fail "a refused divert reached the broker"
client send-receive-divert
audited() { admin /api/v1/queues/shop.audit | grep -q '"messages":[1-9]'; }
for _ in $(seq 1 15); do audited && break; sleep 2; done
audited || fail "the divert copied nothing to shop.audit: $(admin /api/v1/queues/shop.audit)"
echo "ok: a message to shop.events copied to shop.audit; billing.audit refused"
kubectl -n shop delete kalaharidivert leak --wait --timeout=$T

step "a user of the TLS KalahariBroker: its Secret, and a client connecting with it"
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: tls-app, namespace: shop }
spec:
  brokerRef: { name: kalahari-tls, namespace: messaging }
  username: shop-tls
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariPermission
metadata: { name: tls-app, namespace: shop }
spec:
  brokerRef: { name: kalahari-tls, namespace: messaging }
  users: [tls-app]
  rules:
    - addresses: ["shop.#"]
      permissions: [send, consume]
YAML
for r in kalahariuser/tls-app kalaharipermission/tls-app; do cond "$r" shop Ready; done
sk() { kubectl -n shop get secret "$1" -o jsonpath="{.data.${2//./\\.}}" | base64 -d; }
[ "$(sk tls-app-kalahari tls)" = true ] || fail "the TLS user's Secret: tls is not true"
sk tls-app-kalahari amqpUrl | grep -q '^amqps://shop-tls:.*@kalahari.messaging.svc:5671$' || fail "the TLS user's amqpUrl"
sk tls-app-kalahari mqttUrl | grep -q '^mqtts://shop-tls:.*@kalahari.messaging.svc:8883$' || fail "the TLS user's mqttUrl"
[ "$(sk tls-app-kalahari ca.crt)" = "$(cat "$tls/ca.crt")" ] || fail "the TLS user's Secret: ca.crt is not the CA"
[ "$(sk app-kalahari tls)" = false ] || fail "the plain user's Secret: tls is not false"
sk app-kalahari ca.crt | grep -q . && fail "the plain user's Secret has a ca.crt"
echo "ok: the TLS user's Secret has amqps://, mqtts:// and the CA; the plain user's has neither"
amqps_client amqps-1 tls-app-kalahari shop.orders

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

step "conflict with the broker's file: a user it declares gets no Secret, until the conflict clears"
kubectl apply -f - <<'YAML'
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: legacy, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  username: shop-legacy
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: late, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  username: shop-late
YAML
cond kalahariuser/legacy shop Conflict
msg=$(kubectl -n shop get kalahariuser legacy -o jsonpath='{.status.conditions[?(@.type=="Conflict")].message}')
echo "$msg" | grep -q "configuration file" || fail "the conflict's reason: $msg"
kubectl -n shop get secret legacy-kalahari >/dev/null 2>&1 && fail "a user in conflict with the file got a Secret"
cond kalahariuser/late shop Ready
kubectl -n shop get secret late-kalahari >/dev/null || fail "an applied user has no Secret"
echo "ok: shop-legacy in Conflict ($msg), no Secret; shop-late Ready, its Secret written"
restart_broker() { # the broker's kalahari.toml given on stdin; its data lost, everything declared again
  kubectl -n messaging create configmap kalahari --from-file=kalahari.toml=/dev/stdin --dry-run=client -o yaml \
    | kubectl apply -f - >/dev/null
  kubectl -n messaging delete pod kalahari-0 --wait >/dev/null
  kubectl -n messaging rollout status statefulset/kalahari --timeout=$T >/dev/null
}
toml=$(kubectl -n messaging get configmap kalahari -o jsonpath='{.data.kalahari\.toml}')
printf '%s\n\n[[users]]\nname = "shop-late"\npassword = "the-files-password"\nroles = ["legacy"]\n' "$toml" | restart_broker
cond kalahariuser/late shop Conflict
for _ in $(seq 1 15); do kubectl -n shop get secret late-kalahari >/dev/null 2>&1 || break; sleep 2; done
kubectl -n shop get secret late-kalahari >/dev/null 2>&1 && fail "a user now in conflict with the file kept its Secret"
kubectl -n shop apply -f - <<'YAML' >/dev/null
apiVersion: v1
kind: Pod
metadata: { name: late-app, namespace: shop }
spec:
  restartPolicy: Never
  containers:
    - name: app
      image: eclipse-mosquitto:2
      command: [sh, -c, 'echo "$username"; sleep 3600']
      envFrom: [{ secretRef: { name: late-kalahari } }]
YAML
kubectl -n shop wait pod/late-app --timeout=$T \
  --for=jsonpath='{.status.containerStatuses[0].state.waiting.reason}'=CreateContainerConfigError >/dev/null \
  || fail "the pod using the Secret of a user in conflict is not in CreateContainerConfigError"
echo "ok: the file took shop-late: Conflict, its Secret removed, the pod in CreateContainerConfigError"
printf '%s\n' "$toml" | restart_broker
cond kalahariuser/late shop Ready
kubectl -n shop wait pod/late-app --for=jsonpath='{.status.phase}'=Running --timeout=$T >/dev/null \
  || fail "the pod did not start once the conflict cleared"
echo "ok: the file let shop-late go: Ready, its Secret written, the pod started"
kubectl -n shop delete pod late-app --wait=false >/dev/null
kubectl -n shop delete kalahariuser legacy late --wait --timeout=$T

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

step "tenancy: namespaces refused, then allowed by the broker's allowedNamespaces, then by *"
for n in team-b other; do
  kubectl create namespace $n --dry-run=client -o yaml | kubectl apply -f - >/dev/null
  kubectl apply -f - <<YAML
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: jobs, namespace: $n }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: $n.jobs
  routing: [anycast]
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: worker, namespace: $n }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  username: $n-worker
YAML
done
for n in team-b other; do cond kalahariaddress/jobs $n Error PolicyRefused; cond kalahariuser/worker $n Error PolicyRefused; done
kubectl -n team-b get secret worker-kalahari >/dev/null 2>&1 && fail "a refused user got its Secret"
kubectl -n messaging patch kalaharibroker kalahari --type=merge -p '{"spec":{"tenancy":{"allowedNamespaces":["team-*"]}}}'
for r in kalahariaddress/jobs kalahariuser/worker; do cond $r team-b Ready; done
kubectl -n team-b get secret worker-kalahari >/dev/null || fail "an allowed user has no Secret"
declared | grep -q '"name":"team-b.jobs"' || fail "team-b.jobs not on the broker"
[ "$(kubectl -n other get kalahariaddress jobs -o jsonpath='{.status.conditions[?(@.type=="Error")].reason}')" = PolicyRefused ] \
  || fail "other is not in team-*, yet not refused"
kubectl -n messaging patch kalaharibroker kalahari --type=merge -p '{"spec":{"tenancy":{"allowedNamespaces":["*"]}}}'
for r in kalahariaddress/jobs kalahariuser/worker; do cond $r other Ready; done
declared | grep -q '"name":"other.jobs"' || fail "other.jobs not on the broker"
echo "ok: refused, allowed by team-*, every namespace allowed by *"

step "tenancy: allowedNamespaces removed, those namespaces are refused again; the broker keeps what it holds"
kubectl -n messaging patch kalaharibroker kalahari --type=json -p '[{"op":"remove","path":"/spec/tenancy"}]'
# Ready resources are not due before the resync (an hour): only the
# tenancy's change checks them again.
for n in team-b other; do cond kalahariaddress/jobs $n Error PolicyRefused; done
declared | grep -q '"name":"team-b.jobs"' || fail "a refused address was removed from the broker"
for n in team-b other; do kubectl -n $n delete kalahariaddress/jobs kalahariuser/worker --wait --timeout=$T; done
declared | grep -q '\.jobs"' && fail "a deleted resource's address is left on the broker"
echo "ok: refused again, kept on the broker until deleted, then removed"

step "broker restart, its data lost: everything declared again"
# The periodic resync is an hour away: only the instance's change brings
# the objects back.
before=$(admin /api/v1/config | sed 's/.*"instance":{\([^}]*\)}.*/\1/')
kubectl -n messaging delete pod kalahari-0 --wait
kubectl -n messaging rollout status statefulset/kalahari --timeout=$T
back() { local d; d=$(declared 2>/dev/null) || return 1
  for n in shop-app shop-tls shop.orders shop.events shop.app.0.0 shop.copy-events; do
    echo "$d" | grep -q "\"name\":\"$n\"" || return 1; done; }
for i in $(seq 1 60); do back && break; sleep 2; done
back || fail "not everything declared again after the broker's loss: $(declared)"
after=$(admin /api/v1/config | sed 's/.*"instance":{\([^}]*\)}.*/\1/')
[ "$before" != "$after" ] || fail "the broker's instance did not change"
echo "ok: instance $before -> $after, declared again"
client send-receive-2
amqps_client amqps-2 tls-app-kalahari shop.orders

step "leader election: the leader's pod goes, the other replica takes over"
kubectl -n kalahari-system delete pod "$first" --wait
for _ in $(seq 1 30); do l=$(leader); [ -n "$l" ] && [ "$l" != "$first" ] && break; sleep 2; done
[ -n "$l" ] && [ "$l" != "$first" ] || fail "no replica took the lease over from $first"
echo "ok: $l leads"

step "delete: the resources go, and so do their objects on the broker"
kubectl -n shop delete kalahariaddress events-again outside --wait --timeout=$T
kubectl -n rogue delete kalahariaddress steal --wait --timeout=$T
kubectl -n shop delete kalaharidivert copy-events --wait --timeout=$T
kubectl -n shop delete kalaharipermission app tls-app --wait --timeout=$T
kubectl -n shop delete kalahariuser app tls-app --wait --timeout=$T
kubectl -n shop delete kalahariaddress events orders audit --wait --timeout=$T
out=$(declared)
echo "$out" | grep -q '"owner"' && fail "objects left on the broker: $out"
for u in app tls-app; do kubectl -n shop get secret $u-kalahari >/dev/null 2>&1 && {
  sleep 5; kubectl -n shop get secret $u-kalahari >/dev/null 2>&1 && fail "the user's Secret $u-kalahari is left"; }; done
echo "ok: nothing left on the broker"

printf '\nE2E PASSED\n'
