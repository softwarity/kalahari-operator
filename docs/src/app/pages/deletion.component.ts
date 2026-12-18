import { Component } from '@angular/core';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-deletion',
  imports: [CodeComponent],
  template: `
    <h2>Deletion</h2>

    <p>
      Every resource carries the finalizer <code>kalahari.softwarity.io/declared</code>: deleting it
      first removes what it declared in the broker, then lets it go.
    </p>

    <table>
      <thead><tr><th>Resource</th><th>On deletion</th></tr></thead>
      <tbody>
        @for (r of resources; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>An address's deletionPolicy</h3>

    <table>
      <thead><tr><th>deletionPolicy</th><th>The address and its queues</th></tr></thead>
      <tbody>
        @for (r of policies; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <app-code lang="bash" [code]="waiting" />

    <div class="callout">
      <strong>Shared addresses.</strong> A resource of a shared address removes only its own queues; the
      address goes with the last resource declaring it.
    </div>

    <h3>Changes that remove</h3>

    <p>
      A queue removed from <code>spec.queues</code> is deleted the same way: refused while it holds
      messages, unless the policy is <code>Delete</code>. A queue whose routing, filter or durability
      changes is deleted and created again (empty, or with <code>Delete</code>).
    </p>

    <h3>Leftovers</h3>

    <ul>
      <li>A finalizer removed by hand leaves the objects in the broker: the operator finds declarations
        whose resource no longer exists (by uid) and removes them (an address only if empty).</li>
      <li>A <code>KalahariBroker</code> deleted first: the resources pointing at it let go at once,
        nothing being left to remove.</li>
    </ul>
  `,
})
export class DeletionComponent {
  protected readonly resources: Row[] = [
    ['KalahariAddress', 'As its deletionPolicy says (below).'],
    ['KalahariUser', 'The user is removed from the broker; its Secret goes with it (owner reference).'],
    ['KalahariPermission', 'Its grants are removed.'],
    ['KalahariDivert', 'The divert is removed; the messages already copied stay where they went.'],
    ['KalahariTenancyPolicy', 'Nothing is removed; resources it allowed are refused from then on (the broker keeps what they declared until they are deleted).'],
  ];

  protected readonly policies: Row[] = [
    ['Retain', 'Stay in the broker as they are, no longer declared (no owner; the broker\u2019s file may then take them).'],
    ['DeleteIfEmpty (default)', 'Deleted once every queue is empty. Until then the resource waits, Error DeletionWaiting, naming the queue and its count.'],
    ['Delete', 'Deleted with whatever the queues hold.'],
  ];

  protected readonly waiting = `kubectl -n shop delete kalahariaddress orders --wait=false
kubectl -n shop get kalahariaddress orders
# NAME     ADDRESS       READY   REASON
# orders   shop.orders   False   DeletionWaiting
#   queue shop.orders holds 42 message(s): ?force=true deletes them, ?retain=true keeps it`;
}
