import { Component } from '@angular/core';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-tenancy',
  imports: [CodeComponent],
  template: `
    <h2>Tenancy</h2>

    <p>
      A <code>KalahariTenancyPolicy</code>, cluster-scoped, is the platform team's: it says which
      namespaces may declare which addresses, user names and grants, on which brokers.
      <strong>Anything outside every policy is refused</strong>: the resource reports
      <code>Error</code>, reason <code>PolicyRefused</code>, and nothing reaches the broker. The broker's
      own namespace is the exception: its administrators may declare anything there.
    </p>

    <app-code lang="yaml" [code]="policy" />

    <table>
      <thead><tr><th>Field</th><th>Allows</th></tr></thead>
      <tbody>
        @for (r of fields; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>What is checked</h3>

    <table>
      <thead><tr><th>Resource</th><th>Within a policy of its namespace</th></tr></thead>
      <tbody>
        @for (r of checks; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <h3>Patterns</h3>

    <p>
      Address patterns are Kalahari's: words separated by <code>.</code>, <code>*</code> for one word,
      <code>#</code> for any number. A requested pattern falls within a policy's when every address it
      matches, the policy's matches too.
    </p>

    <table>
      <thead><tr><th>Policy</th><th>Requested</th><th></th></tr></thead>
      <tbody>
        @for (r of patterns; track r[0] + r[1]) {
          <tr><td><code>{{ r[0] }}</code></td><td><code>{{ r[1] }}</code></td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <div class="callout">
      <strong>A policy changed</strong> (added, edited, removed): every resource is checked again
      within seconds. What a policy no longer allows is reported as refused; what the broker already
      holds of it stays until the resource is deleted.
    </div>
  `,
})
export class TenancyComponent {
  protected readonly policy = `apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariTenancyPolicy
metadata: { name: shop }
spec:
  namespaces: [shop, shop-*]              # names, * matches any run
  # namespaceSelector: { matchLabels: { team: shop } }
  brokers: [{ name: kalahari, namespace: messaging }]   # every broker when empty
  addresses: ["shop.#"]
  users: ["shop-*"]
  certificateSubjects: ["CN=*,OU=shop,O=Example"]
  grants:
    - addresses: ["shop.#"]
      permissions: [send, consume, browse, createNonDurableQueue]
    - addresses: [catalog.events]          # another team's topic, read only
      permissions: [consume, createNonDurableQueue]`;

  protected readonly fields: Row[] = [
    ['namespaces', 'Namespaces by name; * matches any run of characters.'],
    ['namespaceSelector', 'Namespaces by label (matchLabels, matchExpressions).'],
    ['brokers', 'The KalahariBrokers it applies to; all when empty.'],
    ['addresses', 'Address patterns a KalahariAddress may declare.'],
    ['users', 'User names a KalahariUser may take (* globs).'],
    ['certificateSubjects', 'Certificate subjects a KalahariUser may sign in with (* globs).'],
    ['grants', 'Permissions a KalahariPermission may grant, and on which address patterns.'],
  ];

  protected readonly checks: Row[] = [
    ['KalahariAddress', 'Its address, each of its queues, its deadLetterAddress and expiryAddress: in addresses.'],
    ['KalahariUser', 'Its username in users; its certificateSubject in certificateSubjects.'],
    ['KalahariPermission', 'Each permission on each pattern: in a grants rule with that permission.'],
  ];

  protected readonly patterns: Row[] = [
    ['shop.#', 'shop.orders', 'allowed'],
    ['shop.#', 'shop.events.#', 'allowed'],
    ['shop.*', 'shop.orders', 'allowed'],
    ['shop.*', 'shop.orders.eu', 'refused: two words'],
    ['shop.*', 'shop.#', 'refused: # may be many words'],
    ['shop.#', 'shopping.cart', 'refused'],
  ];
}
