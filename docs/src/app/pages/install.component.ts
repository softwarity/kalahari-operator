import { Component } from '@angular/core';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-install',
  imports: [CodeComponent],
  template: `
    <h2>Install</h2>

    <p>The chart is an OCI artifact on Docker Hub:</p>

    <app-code lang="bash" [code]="helm" />

    <p>
      It installs the CRDs, one replica of the operator (image
      <code>docker.io/softwarity/kalahari-operator</code>, linux/amd64 and linux/arm64, non-root, read-only
      root file system) and its RBAC.
    </p>

    <table>
      <thead><tr><th>Value</th><th>Default</th><th></th></tr></thead>
      <tbody>
        @for (r of values; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td><code>{{ r[1] }}</code></td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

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
      Deploying the broker itself with the operator is coming later; until then, run Kalahari as any
      StatefulSet (see Kalahari's <a href="https://softwarity.github.io/kalahari/" target="_blank" rel="noopener">documentation</a>).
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
    ['resyncSeconds', '300', 'Every resource is declared again this often.'],
    ['logLevel', 'info,kube=warn', 'RUST_LOG filter.'],
    ['resources', '20m / 32Mi requested', 'The operator\u2019s pod.'],
  ];

  protected readonly rbac: Row[] = [
    ['its own resources', 'get, list, watch, patch, update', 'Read them, add and remove its finalizer.'],
    ['their status', 'get, patch, update', 'Conditions.'],
    ['secrets', 'get, create, patch', 'The broker\u2019s credentials (read by name), users\u2019 Secrets (written). No list, no watch.'],
    ['namespaces', 'get', 'Labels, for the tenancy policies\u2019 namespaceSelector.'],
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
  amqpPort: 5672
  mqttPort: 1883`;

  protected readonly check = `kubectl -n messaging get kalaharibroker kalahari
# NAME       ADMIN                                 READY   INSTANCE
# kalahari   https://kalahari.messaging.svc:8161   True    4f13…/1`;
}
