import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-broker-chart',
  imports: [CodeComponent, RouterLink],
  template: `
    <h2>The broker's chart</h2>

    <p>
      <code>kalahari-chart</code> installs one Kalahari broker (image
      <code>docker.io/softwarity/kalahari</code>): a StatefulSet of one pod, its
      <code>kalahari.toml</code> in a ConfigMap, its secrets in Kubernetes Secrets mounted as files,
      TLS, a volume for its data, its Service, probes and, optionally, a <code>ServiceMonitor</code>.
      Its source is <a href="https://github.com/softwarity/kalahari-operator/tree/main/charts/kalahari-chart"
      target="_blank" rel="noopener">charts/kalahari-chart</a>; each release publishes it beside the
      operator's chart, as an OCI artifact and attached to the GitHub release.
    </p>

    <h3>Order of the two charts</h3>

    <p>
      With <code>operator.enabled</code>, the broker's chart creates a <code>KalahariBroker</code>: its CRD
      comes with the operator's chart, which is installed <strong>first</strong> (Helm refuses a resource
      whose kind the cluster does not know). Without the operator, the broker's chart alone is enough.
    </p>

    <app-code lang="bash" [code]="install" />

    <h3>Values</h3>

    <table>
      <thead><tr><th>Value</th><th>Default</th><th></th></tr></thead>
      <tbody>
        @for (r of values; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td><code>{{ r[1] }}</code></td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>The configuration, reloaded</h3>

    <p>
      <code>configToml</code> is the broker's <code>kalahari.toml</code> as TOML (no conversion from YAML),
      rendered through <code>tpl</code>. The default is a platform configuration: plain listeners for the
      cluster, TLS ones with <code>tls.secretName</code>, the admin API, the administrator and, with
      <code>operator.enabled</code>, the operator's user. The topology does not belong there: each
      service declares its addresses, user and permissions in its own chart
      (<a routerLink="/example">a service</a>).
    </p>

    <p>
      The ConfigMap is mounted as a directory (<code>/etc/kalahari/config</code>), never with
      <code>subPath</code>, and the pod has no checksum annotation: a <code>helm upgrade</code> with another
      <code>configToml</code> reaches the running broker (within the kubelet's sync period, about a
      minute), which reloads it without a restart. Listeners, users, grants, settings,
      <code>[admin]</code> and interceptors reload; the data directory, a cluster, bridges, federations
      and mirrors need a restart (the broker's log says so).
    </p>

    <app-code lang="yaml" [code]="valuesExample" />

    <h3>Secrets</h3>

    <p>
      No secret is written in the TOML: each secret field of Kalahari has a <code>_file</code> twin
      (<code>password_file</code>, <code>password_hash_file</code>, <code>token_file</code>,
      <code>key_file</code>, <code>remote_file</code>) naming the file it is read from. Each entry of
      <code>secrets</code> mounts a Secret at <code>/etc/kalahari/secrets/&lt;name&gt;/</code>, one file per
      key. A rotated Secret reloads the broker: a new password signs in, the old one no longer does,
      the pod stays.
    </p>

    <app-code lang="bash" [code]="rotate" />

    <p>
      The administrator's Secret (<code>&lt;release&gt;-admin</code>, keys <code>username</code> and
      <code>password</code>) is made by the chart with a random password, kept across upgrades, unless
      <code>admin.existingSecret</code> names one; the operator's (<code>&lt;release&gt;-operator</code>)
      likewise. TOML templates to start from, with <code>_file</code> secrets:
      <a href="https://softwarity.github.io/kalahari/#/downloads" target="_blank" rel="noopener">Kalahari's Downloads</a>.
    </p>

    <h3>Security</h3>

    <p>
      The pod runs as the image's user (1000), non-root, read-only root file system, no capability,
      no service account token; the broker writes only to its data directory and <code>/tmp</code> (an
      <code>emptyDir</code>). The probes call <code>/health</code> on the admin port, which needs no
      credentials and answers once the listeners are bound.
    </p>
  `,
})
export class BrokerChartComponent {
  protected readonly install = `# 1. The operator (CRDs, RBAC), when services declare through it
helm install kalahari-operator oci://registry-1.docker.io/softwarity/kalahari-operator-chart \\
  --namespace kalahari-system --create-namespace

# 2. The broker, and its KalahariBroker
helm install kalahari oci://registry-1.docker.io/softwarity/kalahari-chart \\
  --namespace messaging --create-namespace \\
  --set operator.enabled=true --set 'operator.allowedNamespaces={team-*}'

kubectl -n messaging get kalaharibroker kalahari
kubectl -n messaging get secret kalahari-admin -o jsonpath='{.data.password}' | base64 -d`;

  protected readonly values: Row[] = [
    ['image', 'docker.io/softwarity/kalahari:<chart version>', 'The Kalahari version released with the chart.'],
    ['configToml', 'a platform configuration', 'kalahari.toml as TOML, through tpl.'],
    ['existingConfigMap', '', 'A ConfigMap of your own (kalahari.toml or broker.xml).'],
    ['brokerXml', '', 'An Artemis broker.xml, mounted as broker.xml instead.'],
    ['admin.username / existingSecret', 'admin / made by the chart', 'The administrator of the default configToml.'],
    ['secrets', '[]', 'Secrets mounted at /etc/kalahari/secrets/<name>/ for the _file fields.'],
    ['tls.secretName / tls.admin', '"" / false', 'tls.crt, tls.key, ca.crt: the TLS listeners (5671, 8883); the admin API over HTTPS.'],
    ['persistence', 'on, 8Gi', 'The data directory\u2019s PVC (size, storageClass, accessModes); off: an emptyDir.'],
    ['service', 'ClusterIP', 'type, annotations, ports: amqp 5672, amqps 5671, mqtt 1883, mqtts 8883, ws (MQTT over WebSocket, off), admin 8161.'],
    ['resources', '100m / 128Mi requested, 1Gi limit', ''],
    ['probes', 'liveness, readiness on /health', 'Their timings, or off.'],
    ['metrics.serviceMonitor.enabled', 'false', 'A Prometheus Operator ServiceMonitor on /metrics, with the administrator\u2019s credentials.'],
    ['extraVolumes / extraVolumeMounts', '[]', 'The components of interceptors (a ConfigMap, an image volume\u2026).'],
    ['env', '[]', 'KALAHARI_LOG\u2026'],
    ['podSecurityContext / securityContext', 'non-root, read-only root', ''],
    ['operator.enabled', 'false', 'The operator\u2019s user and Secret, and a KalahariBroker for this broker.'],
    ['operator.allowedNamespaces', '[]', 'Namespaces that declare in it without a policy (the release\u2019s alone when empty).'],
    ['operator.clientTls', 'false', 'Services connect with TLS: amqps:// and mqtts:// in their Secrets, with ca.crt.'],
  ];

  protected readonly valuesExample = `tls:
  secretName: kalahari-tls          # cert-manager, for instance
secrets:
  - name: legacy                    # /etc/kalahari/secrets/legacy/remote
    secretName: legacy-broker
configToml: |
  [broker]
  data_dir = "/var/lib/kalahari"

  [[listeners]]
  name = "amqps"
  bind = "0.0.0.0:5671"
  tls = { cert = "/etc/kalahari/tls/tls.crt", key = "/etc/kalahari/tls/tls.key" }

  [admin]
  bind = "0.0.0.0:8161"
  allow_plain_without_tls = true

  [[users]]
  name = {{ .Values.admin.username | quote }}
  password_file = "/etc/kalahari/secrets/admin/password"
  roles = ["admin"]

  [[security]]
  match = "#"
  all = ["admin"]

  [[bridges]]
  name = "legacy"
  direction = "import"
  remote_file = "/etc/kalahari/secrets/legacy/remote"
  remote_address = "orders"
  local_address = "orders"`;

  protected readonly rotate = `kubectl -n messaging create secret generic kalahari-admin \\
  --from-literal=username=admin --from-literal=password='a new one' \\
  --dry-run=client -o yaml | kubectl apply -f -
kubectl -n messaging logs kalahari-0 | grep 'secret file changed'`;
}
