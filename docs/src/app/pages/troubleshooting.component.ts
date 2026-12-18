import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-troubleshooting',
  imports: [CodeComponent, RouterLink],
  template: `
    <h2>Troubleshooting</h2>

    <app-code lang="bash" [code]="look" />

    <table>
      <thead><tr><th>Reason</th><th>Means</th><th>Do</th></tr></thead>
      <tbody>
        @for (r of reasons; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>What the broker holds</h3>

    <p>The broker lists what is declared, by owner, with what it set aside and why:</p>

    <app-code lang="bash" [code]="broker" />

    <h3>Questions</h3>

    <dl>
      <dt>The broker restarted: are my addresses still there?</dt>
      <dd>Yes: the broker keeps declared objects in its data directory. If it lost them (a new volume),
        its instance changed: the operator declares everything again within seconds.</dd>
      <dt>Can I edit a declared object with the broker's console or API?</dt>
      <dd>The operator puts it back as its resource says at the next resync (5 minutes by default).</dd>
      <dt>Can the broker's file declare the same address?</dt>
      <dd>The file wins: the resource reports <code>Conflict</code> until one of them goes.</dd>
      <dt>Can I run two operators?</dt>
      <dd>One release per cluster, with as many replicas as you like (<code>replicas</code>): they elect
        a leader with a Lease and only the leader reconciles. Two releases would declare the same
        objects twice over.</dd>
      <dt>The resource is Ready, yet a client is refused (unknown user, not authorized, no such address).</dt>
      <dd>In a cluster of several nodes, the node that answered the operator has the object; the others
        apply it shortly after. A client on another node meanwhile is refused, and succeeds once it
        reconnects. See <a routerLink="/cluster" fragment="consistency">declared objects across nodes</a>.</dd>
    </dl>
  `,
})
export class TroubleshootingComponent {
  protected readonly look = `kubectl get kalahari -A                      # every resource of the category
kubectl -n shop describe kalahariaddress orders  # its conditions, with messages
kubectl -n kalahari-system logs deploy/kalahari-operator
kubectl -n kalahari-system get lease kalahari-operator         # which replica leads`;

  protected readonly reasons: Row[] = [
    ['PolicyRefused', 'Outside every tenancy policy of the namespace.', 'Ask for a policy, or change the address, user or pattern.'],
    ['Conflict', 'An older resource holds the address or user name, or the broker\u2019s file declares it.', 'Rename, say shared: true on both, or remove the other.'],
    ['BrokerNotFound', 'No KalahariBroker of that name in that namespace.', 'Check brokerRef (namespace defaults to the resource\u2019s).'],
    ['BrokerUnreachable', 'The admin API does not answer.', 'Check adminUrl, the CA, network policies.'],
    ['BrokerRefused', 'The broker refused the declaration (401, 403, 400).', 'Check the credentials (manage on #), the message.'],
    ['Waiting', 'Something needed is not there yet: a Secret, a KalahariUser named in users.', 'Create it; the operator tries again.'],
    ['Invalid', 'The resource cannot be declared as written (a Secret not its own\u2026).', 'Read the message.'],
    ['DeletionWaiting', 'DeleteIfEmpty, and a queue holds messages.', 'Consume them, or set deletionPolicy: Delete.'],
  ];

  protected readonly broker = `kubectl -n messaging port-forward svc/kalahari 8161 &
curl -sk -u admin https://localhost:8161/api/v1/declared?owner_prefix=k8s:shop/
# { "instance": { "id": "…", "epoch": 3 },
#   "addresses": [ { "name": "shop.orders", "owner": "k8s:shop/KalahariAddress/orders/…",
#                    "status": "applied", … } ], "users": [ … ], "grants": [ … ] }`;
}
