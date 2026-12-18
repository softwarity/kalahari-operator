import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { CodeComponent } from '../code/code.component';
import type { Row } from './table';

@Component({
  selector: 'app-tenancy',
  imports: [CodeComponent, RouterLink],
  template: `
    <h2>Tenancy</h2>

    <p>
      Tenancy decides which namespaces may declare what in a broker. The rule, in one sentence:
      <strong>a resource is declared if it is in the broker's own namespace, in a namespace the
      broker's <code>tenancy.allowedNamespaces</code> names, or within a
      <code>KalahariTenancyPolicy</code> of its namespace; anything else is refused</strong>
      (<code>Error</code>, reason <code>PolicyRefused</code>) and nothing of it reaches the broker.
    </p>

    <p>
      With nothing configured, only the broker's own namespace may declare. A trusted cluster opens
      every namespace with one line, <code>allowedNamespaces: ["*"]</code>; policies are only for
      namespaces that must be kept to their own addresses and users.
    </p>

    <h3 id="who">Who declares what, and where</h3>

    <table>
      <thead><tr><th>What</th><th>Where</th><th>Who</th><th>Declares</th></tr></thead>
      <tbody>
        @for (r of who; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td><td>{{ r[2] }}</td><td>{{ r[3] }}</td></tr>
        }
      </tbody>
    </table>

    <p>The platform team's side: the broker, and which namespaces may declare in it.</p>

    <app-code lang="yaml" [code]="broker" />

    <p>A service's side, in its own chart: what it uses, naming the broker.</p>

    <app-code lang="yaml" [code]="service" />

    <h3 id="cases">What is allowed, case by case</h3>

    <table>
      <thead><tr><th>The platform team configured</th><th>The broker's namespace</th><th>Any other namespace</th></tr></thead>
      <tbody>
        @for (r of cases; track r[0]) {
          <tr><td>{{ r[0] }}</td><td>{{ r[1] }}</td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <p>
      <code>allowedNamespaces</code> and policies add up: a namespace the broker names is allowed
      everything, whatever a policy says of it; a policy only opens, it never restricts. Names are
      globs: <code>*</code> matches any run of characters (<code>team-*</code>), and
      <code>["*"]</code> every namespace. <code>allowedNamespaces</code> belongs to one broker; a
      policy applies to the brokers its <code>brokers</code> names, every broker when empty.
    </p>

    <h3 id="setups">Recommended setups</h3>

    <table>
      <thead><tr><th>Your cluster</th><th>Configure</th><th>Developers</th></tr></thead>
      <tbody>
        @for (r of setups; track r[0]) {
          <tr><td>{{ r[0] }}</td><td>{{ r[1] }}</td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <app-code lang="yaml" [code]="setupsYaml" />

    <p>
      A broker the operator deploys (<a routerLink="/cluster">KalahariCluster</a>) takes the same field,
      <code>spec.tenancy.allowedNamespaces</code>, and writes it to the <code>KalahariBroker</code> it
      generates.
    </p>

    <h3 id="policies">Policies</h3>

    <p>
      A <code>KalahariTenancyPolicy</code>, cluster-scoped, is the platform team's: it says what the
      namespaces it selects may declare, address by address, user by user, grant by grant, on which
      brokers.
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

    <h4>What a policy checks</h4>

    <table>
      <thead><tr><th>Resource</th><th>Within a policy of its namespace</th></tr></thead>
      <tbody>
        @for (r of checks; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <h4>Patterns</h4>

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

    <h3 id="changes">When the rules change</h3>

    <div class="callout">
      <strong>A policy added, edited or removed, or a broker's <code>allowedNamespaces</code>
      changed</strong>: every resource is checked again within seconds. What is now allowed is
      declared; what is no longer allowed reports <code>PolicyRefused</code>, and what the broker
      already holds of it stays until the resource is deleted (its deletion removes it as usual).
    </div>

    <h3 id="refused">What a refusal looks like</h3>

    <p>
      The developer sees it on the resource, with <code>kubectl get</code> (its <code>READY</code> and
      <code>REASON</code> columns) and in its status:
    </p>

    <app-code lang="bash" [code]="refusedGet" />

    <app-code lang="yaml" [code]="refusedStatus" />

    <table>
      <thead><tr><th>Refused</th><th>Message</th></tr></thead>
      <tbody>
        @for (r of messages; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <p>
      A <code>KalahariUser</code>'s Secret is written only once the broker has applied the user: a
      refused one gets none, and a pod that reads its credentials from it does not start, staying in
      <code>CreateContainerConfigError</code>. A user refused after it was applied (a policy narrowed)
      keeps its Secret: the broker keeps the user, whose credentials still sign in, until the resource
      is deleted.
    </p>

    <app-code lang="bash" [code]="refusedPod" />

    <table>
      <thead><tr><th>To fix it</th><th>Who</th></tr></thead>
      <tbody>
        @for (r of fixes; track r[0]) {
          <tr><td>{{ r[0] }}</td><td>{{ r[1] }}</td></tr>
        }
      </tbody>
    </table>

    <p>
      Nothing is to be done on the resource itself: once allowed, it is declared within seconds, its
      Secret written, and the waiting pod starts.
    </p>

    <h3 id="file">The broker's configuration file</h3>

    <p>
      The broker's <code>kalahari.toml</code> keeps working as it always does. It is the broker's base
      configuration, the platform team's (a ConfigMap, or a <code>KalahariCluster</code>'s
      <code>config</code>), and <strong>tenancy does not apply to it</strong>: its addresses, queues,
      users, <code>[[security]]</code> and <code>[[address_settings]]</code> are the broker's whatever
      the namespaces and policies. What the resources declare is added to it.
    </p>

    <p>
      <strong>On a conflict, the file wins.</strong> A resource declaring what the file already
      declares is refused by the broker (<code>409</code>); the file's object stays untouched, and the
      resource reports the conflict with the broker's reason:
    </p>

    <table>
      <thead><tr><th>The file declares</th><th>A resource declaring</th><th>Its status message</th></tr></thead>
      <tbody>
        @for (r of fileConflicts; track r[0]) {
          <tr><td><code>{{ r[0] }}</code></td><td>{{ r[1] }}</td><td>{{ r[2] }}</td></tr>
        }
      </tbody>
    </table>

    <app-code lang="bash" [code]="conflictGet" />

    <app-code lang="yaml" [code]="conflictStatus" />

    <p>
      <code>Conflict</code> is not <code>Error</code>: the resource is valid and allowed, the name is
      taken. For the developer it looks like a refusal: a <code>KalahariUser</code> in conflict (with
      the file, or with an older resource holding the user name) gets no Secret, and a Secret the
      operator wrote for it before is removed, since its credentials would not sign in as the file's
      user. A pod using it stays in <code>CreateContainerConfigError</code>, as above.
    </p>

    <p>
      To fix it, give the resource another name, or have the platform team remove the object from the
      file: the resource is declared within seconds, its Secret written, and the waiting pod starts.
    </p>
  `,
})
export class TenancyComponent {
  protected readonly who: Row[] = [
    ['Operator chart', 'its release namespace (kalahari-system)', 'cluster administrators', 'The operator and the CRDs. No tenancy rule: it opens no namespace.'],
    ['KalahariBroker', 'the broker\u2019s namespace (messaging)', 'platform team', 'The broker the operator declares in, and spec.tenancy.allowedNamespaces: the namespaces allowed everything in it.'],
    ['KalahariTenancyPolicy', 'cluster-scoped', 'platform team', 'Optional: what a namespace the broker does not name may declare (addresses, user names, certificate subjects, grants).'],
    ['KalahariAddress, KalahariUser, KalahariPermission, KalahariDivert', 'each service\u2019s namespace', 'each service\u2019s chart', 'What the service uses; brokerRef names the broker.'],
    ['kalahari.toml', 'the broker\u2019s ConfigMap, or a KalahariCluster\u2019s config', 'platform team', 'The broker\u2019s base configuration. Not subject to tenancy; it wins on a conflict.'],
  ];

  protected readonly broker = `apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariBroker
metadata: { name: kalahari, namespace: messaging }
spec:
  adminUrl: https://kalahari.messaging.svc:8161
  credentialsSecret: kalahari-operator
  tenancy:
    allowedNamespaces: [shop, "team-*"]    # these declare anything, no policy needed
    # allowedNamespaces: ["*"]             # every namespace (a trusted cluster)
    # absent: only messaging; elsewhere, what a KalahariTenancyPolicy allows`;

  protected readonly service = `apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: orders, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  address: shop.orders
  routing: [anycast]
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: api, namespace: shop }
spec:
  brokerRef: { name: kalahari, namespace: messaging }
  username: shop-api                       # its Secret: api-kalahari`;

  protected readonly cases: Row[] = [
    ['Nothing: no allowedNamespaces, no policy (the default)', 'Everything', 'Refused: PolicyRefused'],
    ['allowedNamespaces: ["*"] (a trusted cluster)', 'Everything', 'Everything'],
    ['allowedNamespaces: [shop, "team-*"]', 'Everything', 'shop, team-a, team-b\u2026: everything. The others: refused, unless a policy allows them'],
    ['A KalahariTenancyPolicy for billing', 'Everything', 'billing: what the policy allows, the rest refused. The others: refused, unless named by allowedNamespaces'],
  ];

  protected readonly setups: Row[] = [
    ['A development cluster, or a single team', 'allowedNamespaces: ["*"]', 'Declare anything, in any namespace.'],
    ['Several teams that trust each other', 'allowedNamespaces: their namespaces (or a prefix, "team-*")', 'Declare anything in those namespaces.'],
    ['Teams that must be kept apart', 'Not in allowedNamespaces; a KalahariTenancyPolicy each', 'Declare their own addresses, user names and grants only.'],
  ];

  protected readonly setupsYaml = `# A development cluster, or a single team
spec:
  tenancy: { allowedNamespaces: ["*"] }
---
# Several teams that trust each other
spec:
  tenancy: { allowedNamespaces: [shop, billing, "team-*"] }
---
# Teams kept apart: no allowedNamespaces, a policy for each (below)
spec: {}`;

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
    ['addresses', 'Address patterns a KalahariAddress, or a KalahariDivert (both its addresses), may declare.'],
    ['users', 'User names a KalahariUser may take (* globs).'],
    ['certificateSubjects', 'Certificate subjects a KalahariUser may sign in with (* globs).'],
    ['grants', 'Permissions a KalahariPermission may grant, and on which address patterns.'],
  ];

  protected readonly checks: Row[] = [
    ['KalahariAddress', 'Its address, each of its queues, its deadLetterAddress and expiryAddress: in addresses.'],
    ['KalahariUser', 'Its username in users; its certificateSubject in certificateSubjects.'],
    ['KalahariPermission', 'Each permission on each pattern: in a grants rule with that permission.'],
    ['KalahariDivert', 'Its address and its forwardingAddress, both: in addresses (of one policy or two).'],
  ];

  protected readonly patterns: Row[] = [
    ['shop.#', 'shop.orders', 'allowed'],
    ['shop.#', 'shop.events.#', 'allowed'],
    ['shop.*', 'shop.orders', 'allowed'],
    ['shop.*', 'shop.orders.eu', 'refused: two words'],
    ['shop.*', 'shop.#', 'refused: # may be many words'],
    ['shop.#', 'shopping.cart', 'refused'],
  ];

  protected readonly refusedGet = `$ kubectl -n billing get kalahariaddress
NAME       ADDRESS            READY   REASON          AGE
invoices   billing.invoices   False   PolicyRefused   2m

$ kubectl -n billing get kalahariuser
NAME   USERNAME      SECRET           READY   AGE
api    billing-api   api-kalahari     False   2m`;

  protected readonly refusedStatus = `# kubectl -n billing get kalahariaddress invoices -o yaml
status:
  address: billing.invoices
  observedGeneration: 1
  conditions:
    - type: Ready
      status: "False"
      reason: PolicyRefused
      message: billing.invoices is outside the addresses the tenancy policies allow this namespace
    - type: Conflict
      status: "False"
      reason: NoConflict
    - type: Error
      status: "True"
      reason: PolicyRefused
      message: billing.invoices is outside the addresses the tenancy policies allow this namespace`;

  protected readonly messages: Row[] = [
    ['KalahariAddress', '<address> is outside the addresses the tenancy policies allow this namespace'],
    ['KalahariUser', 'user name <name> is outside the users the tenancy policies allow this namespace'],
    ['KalahariUser (certificate)', 'certificate subject <subject> is outside those the tenancy policies allow this namespace'],
    ['KalahariPermission', '<Permission> on <pattern> is outside what the tenancy policies let this namespace grant'],
    ['KalahariDivert', '<address> is outside the addresses the tenancy policies allow this namespace (the first of its two refused)'],
  ];

  protected readonly refusedPod = `$ kubectl -n billing get pods
NAME                   READY   STATUS                       RESTARTS   AGE
api-6c9f7d8b5c-4xk2p   0/1     CreateContainerConfigError   0          2m

$ kubectl -n billing describe pod api-6c9f7d8b5c-4xk2p | grep Error
  Warning  Failed  …  Error: secret "api-kalahari" not found`;

  protected readonly fixes: Row[] = [
    ['Add the namespace to the broker\u2019s spec.tenancy.allowedNamespaces', 'platform team'],
    ['Or add a KalahariTenancyPolicy that allows the namespace this address, user name or grant', 'platform team'],
    ['Or change the address, user name or pattern into what the namespace\u2019s policy already allows', 'the service\u2019s developers'],
  ];

  protected readonly fileConflicts: Row[] = [
    ['an address', 'that address', 'address <name> is declared in the configuration file'],
    ['a queue', 'an address with that queue', 'queue <name> is declared in the configuration file'],
    ['[[address_settings]] match = "<address>"', 'that address with settings', '[[address_settings]] match = "<address>" is in the configuration file'],
    ['a user', 'a KalahariUser with that username', 'user <name> is declared in the configuration file'],
    ['a certificate user', 'a KalahariUser with that certificateSubject', 'certificate subject <subject> is in the configuration file'],
  ];

  protected readonly conflictGet = `$ kubectl -n shop get kalahariaddress
NAME     ADDRESS       READY   REASON     AGE
orders   shop.orders   False   Conflict   1m`;

  protected readonly conflictStatus = `status:
  address: shop.orders
  conditions:
    - type: Ready
      status: "False"
      reason: Conflict
      message: address shop.orders is declared in the configuration file
    - type: Conflict
      status: "True"
      reason: Conflict
      message: address shop.orders is declared in the configuration file
    - type: Error
      status: "False"
      reason: NoError`;
}
