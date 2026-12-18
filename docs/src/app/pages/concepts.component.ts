import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import type { Row } from './table';

@Component({
  selector: 'app-concepts',
  imports: [RouterLink],
  template: `
    <h2>Concepts</h2>

    <p>
      A broker shared by many services is usually configured by one team, in one file, and every
      service waits for that team. With the operator, <strong>each service declares what it uses in its
      own chart</strong>: its addresses and queues, its user, its permissions. The operator declares them
      in the broker, writes the user's credentials to a Secret the service mounts, and keeps the broker
      in step with the cluster.
    </p>

    <pre class="diagram" aria-label="How the operator works">{{ diagram }}</pre>

    <h3>The resources</h3>

    <table>
      <thead><tr><th>Resource</th><th>Scope</th><th>Declares</th></tr></thead>
      <tbody>
        @for (r of resources; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>What the operator guarantees</h3>

    <ul>
      <li><strong>Owned objects.</strong> Each object it declares carries its resource as owner,
        <code>k8s:&lt;namespace&gt;/&lt;kind&gt;/&lt;name&gt;/&lt;uid&gt;</code>. It changes and removes only
        its own, never what the broker's configuration file declares.</li>
      <li><strong>Durable.</strong> The broker keeps declared objects across restarts. When it loses them
        anyway (a new volume, a restore), its <em>instance</em> changes and the operator declares
        everything again; it also does so periodically.</li>
      <li><strong>No silent loss.</strong> An address whose queues hold messages is not deleted unless its
        resource says so (<a routerLink="/deletion">deletion</a>).</li>
      <li><strong>Tenancy.</strong> Besides the broker's own namespace, a namespace declares only if
        the broker's <code>tenancy.allowedNamespaces</code> names it (<code>["*"]</code>: every
        namespace), or what a cluster-wide policy allows it (<a routerLink="/tenancy">tenancy</a>).
        The broker's own configuration file is not subject to it, and wins on a conflict.</li>
      <li><strong>One claimant.</strong> Two resources claiming the same address or user name: the older
        keeps it, the other reports <code>Conflict</code>. An address may be shared only if every
        resource declaring it says <code>shared: true</code>.</li>
      <li><strong>Validated before it is stored.</strong> Each resource's schema carries its rules
        (CEL): an invalid resource is refused by the API server itself, no webhook involved.</li>
    </ul>

    <h3>Status</h3>

    <table>
      <thead><tr><th>Condition</th><th>True when</th></tr></thead>
      <tbody>
        @for (r of conditions; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <p>Each carries the <code>observedGeneration</code> it describes, a reason and a message.</p>
  `,
})
export class ConceptsComponent {
  protected readonly diagram = `  namespace shop (a service's chart)              namespace messaging
  ┌──────────────────────────────────────┐        ┌────────────────────┐
  │ KalahariAddress  KalahariUser         │        │ KalahariBroker     │
  │ KalahariPermission                    │        │  admin API, creds  │
  │ Deployment ──mounts──▶ Secret         │        └─────────┬──────────┘
  └───────────────┬──────────────▲───────┘                  │
                  │ watches       │ writes                   │ names
                  ▼               │                          ▼
            ┌───────────────────────────┐   PUT /api/v1/declared/…    ┌──────────┐
            │ operator                   │ ───────────────────────────▶ │ Kalahari │
            │  checks KalahariTenancyPolicy  owner k8s:shop/…          └──────────┘
            └───────────────────────────┘`;

  protected readonly resources: Row[] = [
    ['KalahariBroker', 'namespace', 'A broker: its admin API, the operator\u2019s credentials, the host clients connect to.'],
    ['KalahariAddress', 'namespace', 'An address with its queues and settings, and what happens to it on deletion.'],
    ['KalahariUser', 'namespace', 'A user: a generated password in a Secret, or a client certificate subject; its limits.'],
    ['KalahariPermission', 'namespace', 'send, consume, browse, manage\u2026 on address patterns, for users of the namespace.'],
    ['KalahariDivert', 'namespace', 'A copy, or a move, of the messages of one address to another, filtered by a selector.'],
    ['KalahariTenancyPolicy', 'cluster', 'Which namespaces may declare which addresses, users and grants.'],
  ];

  protected readonly conditions: Row[] = [
    ['Ready', 'Declared in the broker as the resource says.'],
    ['Conflict', 'Another resource, or the broker\u2019s own file, holds it.'],
    ['Error', 'Not declared: PolicyRefused, BrokerNotFound, BrokerUnreachable, Waiting, DeletionWaiting\u2026'],
  ];
}
