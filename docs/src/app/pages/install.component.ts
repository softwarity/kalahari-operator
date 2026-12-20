import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-install',
  imports: [CodeComponent, RouterLink],
  template: `
    <h2>Install</h2>

    <p>The chart is an OCI artifact on Docker Hub:</p>

    <app-code lang="bash" [code]="helm" />

    <p>
      It installs the CRDs, the operator (image <code>docker.io/softwarity/kalahari-operator</code>,
      linux/amd64 and linux/arm64, non-root, read-only root file system) and its RBAC.
    </p>

    <p>
      The operator is released with Kalahari, under the same version: operator X.Y.Z is tested against
      Kalahari X.Y.Z and deploys it by default. The broker's chart follows the same numbering.
    </p>

    <table>
      <thead><tr><th>Value</th><th>Default</th><th></th></tr></thead>
      <tbody>
        @for (r of values; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td><code>{{ r[1] }}</code></td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>Several replicas</h3>

    <p>
      The replicas elect a leader with a <code>coordination.k8s.io</code> Lease of the release's
      namespace (named like the release): only the one holding it reconciles, the others wait. The
      leader renews it every 5 seconds; a leader that dies is replaced once the lease expires (15
      seconds), one that stops (a rollout, a drain) releases it and another takes over at once. A
      leader that cannot renew it for 10 seconds stops and is restarted as a follower.
    </p>

    <app-code lang="bash" [code]="leader" />

    <h3>Its rights</h3>

    <table>
      <thead><tr><th>Resources</th><th>Verbs</th><th>Why</th></tr></thead>
      <tbody>
        @for (r of rbac; track r[0]) {
          <tr><td>{{ r[0] }}</td><td><code>{{ r[1] }}</code></td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>Point it at a broker</h3>

    <p>
      The broker must be a Kalahari release with declared objects in its admin API
      (<code>/api/v1/declared</code>). Give the operator a user with <code>manage</code> on <code>#</code>
      (or an <code>[admin] tokens</code> token), in a Secret of the broker's namespace:
    </p>

    <app-code lang="yaml" [code]="broker" />

    <div class="callout">
      <strong>The broker's own grants.</strong> A broker whose file has no <code>[[security]]</code> block
      lets every user do everything; the first grant the operator declares ends that. Give the broker's
      administrators their own block in its file (<code>match = "#"</code>, <code>all = ["admin"]</code>).
    </div>

    <p>Then check it answers:</p>

    <app-code lang="bash" [code]="check" />

    <p>
      With <code>clientTls</code>, clients connect with TLS: users' Secrets get <code>amqps://</code>
      and <code>mqtts://</code> URLs and the CA bundle as <code>ca.crt</code> &mdash; the one
      <code>clientTls.ca</code> names, else the admin API's <code>ca</code>; neither, no
      <code>ca.crt</code> (the system's roots).
    </p>

    <p>
      Install Kalahari with its own chart, which can create this Secret and the
      <code>KalahariBroker</code> for you (<a routerLink="/broker-chart">the broker's chart</a>, installed
      after this one), run it as any StatefulSet (see Kalahari's
      <a href="https://softwarity.github.io/kalahari/" target="_blank" rel="noopener">documentation</a>),
      or let the operator deploy it: <a routerLink="/cluster">deployed brokers</a>.
    </p>
  `,
})
export class InstallComponent {
  protected readonly helm = `helm install kalahari-operator \\
  oci://registry-1.docker.io/softwarity/kalahari-operator-chart \\
  --namespace kalahari-system --create-namespace`;

  protected readonly values: Row[] = [
    ['image.repository', 'docker.io/softwarity/kalahari-operator', 'The operator\u2019s image.'],
    ['image.tag', 'the chart\u2019s appVersion', ''],
    ['replicas', '1', 'The operator\u2019s replicas: one leads, the others stand by.'],
    ['leaderElection.enabled', 'true', 'The leader\u2019s Lease. Off only with one replica (the chart refuses more).'],
    ['resyncSeconds', '300', 'Every resource is declared again this often.'],
    ['logLevel', 'info,kube=warn', 'RUST_LOG filter.'],
    ['resources', '20m / 32Mi requested', 'The operator\u2019s pod.'],
    ['cluster.enabled', 'false', 'KalahariCluster: brokers deployed by the operator, and the rights they need.'],
    ['cluster.defaultImage', 'the operator\u2019s release', 'The broker image of a KalahariCluster that names none.'],
  ];

  protected readonly rbac: Row[] = [
    ['its own resources', 'get, list, watch, patch, update', 'Read them, add and remove its finalizer.'],
    ['their status', 'get, patch, update', 'Conditions.'],
    ['secrets', 'get, create, patch, delete', 'The broker\u2019s credentials (read by name), users\u2019 Secrets (written; deleted, when its KalahariUser owns it, while the user is in conflict). No list, no watch.'],
    ['namespaces', 'get', 'Labels, for the tenancy policies\u2019 namespaceSelector.'],
    ['leases (its namespace)', 'create; get, update its own', 'Leader election.'],
  ];

  protected readonly broker = `apiVersion: v1
kind: Secret
metadata: { name: kalahari-operator, namespace: messaging }
stringData:
  username: kalahari-operator      # or: token: <an [admin] tokens token>
  password: <its password>
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariBroker
metadata: { name: kalahari, namespace: messaging }
spec:
  adminUrl: https://kalahari.messaging.svc:8161
  credentialsSecret: kalahari-operator
  ca: { name: kalahari-tls, key: ca.crt }   # the admin API's CA (PEM)
  host: kalahari.messaging.svc              # written to users' Secrets
  amqpPort: 5671
  mqttPort: 8883
  clientTls: {}                             # TLS listeners: users' Secrets get ca (above) as ca.crt
  # clientTls: { ca: { name: listeners-ca, key: ca.crt } }   # when their CA is another
  tenancy:
    allowedNamespaces: ["*"]                # namespaces that declare without a policy (Tenancy page)`;

  protected readonly leader = `helm upgrade kalahari-operator oci://registry-1.docker.io/softwarity/kalahari-operator-chart \\
  --namespace kalahari-system --reuse-values --set replicas=2
kubectl -n kalahari-system get lease kalahari-operator -o jsonpath='{.spec.holderIdentity}'
# kalahari-operator-7d9c6b5f4-x2lqp`;

  protected readonly check = `kubectl -n messaging get kalaharibroker kalahari
# NAME       ADMIN                                 READY   INSTANCE
# kalahari   https://kalahari.messaging.svc:8161   True    4f13…/1`;
}
