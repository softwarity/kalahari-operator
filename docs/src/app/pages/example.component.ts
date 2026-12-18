import { Component } from '@angular/core';
import { CodeComponent } from '../code/code.component';

@Component({
  selector: 'app-example',
  imports: [CodeComponent],
  template: `
    <h2>A service</h2>

    <p>
      An order service in namespace <code>shop</code> consumes the queue <code>shop.orders</code> and
      publishes on the topic <code>shop.events</code>. Its chart holds, beside its Deployment:
    </p>

    <h3>templates/kalahari.yaml</h3>

    <app-code lang="yaml" [code]="kalahari" />

    <h3>templates/deployment.yaml</h3>

    <p>The generated Secret is mounted as the service's environment:</p>

    <app-code lang="yaml" [code]="deployment" />

    <table>
      <thead><tr><th>Key of the Secret</th><th>Holds</th></tr></thead>
      <tbody>
        <tr><td><code>username</code>, <code>password</code></td><td>The credentials (32 random letters and digits, kept as long as the Secret is).</td></tr>
        <tr><td><code>host</code>, <code>amqpPort</code>, <code>mqttPort</code></td><td>Where to connect, from the <code>KalahariBroker</code>.</td></tr>
        <tr><td><code>amqpUrl</code>, <code>mqttUrl</code></td><td><code>amqp://user:password&#64;host:port</code> (<code>amqps://</code>, <code>mqtts://</code> with TLS), ready for a client.</td></tr>
        <tr><td><code>tls</code></td><td><code>true</code> when clients connect with TLS (the broker's <code>clientTls</code>).</td></tr>
        <tr><td><code>ca.crt</code></td><td>With TLS, the CA bundle (PEM) to verify the broker with; mount it as a file.</td></tr>
      </tbody>
    </table>

    <h3>values.yaml</h3>

    <app-code lang="yaml" [code]="values" />

    <p>Once installed:</p>

    <app-code lang="bash" [code]="status" />

    <h3>A divert</h3>

    <p>
      Invoices published to <code>shop.inbound</code> move to <code>shop.invoices</code>; every other
      message stays. A <code>KalahariDivert</code> copies (or, <code>exclusive</code>, moves) what reaches
      <code>address</code> to <code>forwardingAddress</code>, the messages its <code>filter</code> (a JMS
      selector) matches. It is declared on the broker as the divert <code>&lt;namespace&gt;.&lt;name&gt;</code>
      (here <code>shop.invoices</code>), removed with the resource. Both addresses must be within what the
      namespace may declare (<a href="tenancy">tenancy</a>).
    </p>

    <app-code lang="yaml" [code]="divert" />

    <table>
      <thead><tr><th>Condition</th><th>When</th></tr></thead>
      <tbody>
        <tr><td><code>Ready</code></td><td>The broker applies the divert.</td></tr>
        <tr><td><code>Conflict</code></td><td>The broker's file declares a divert of that name.</td></tr>
        <tr><td><code>Error</code> <code>PolicyRefused</code></td><td>One of its two addresses is outside the namespace's.</td></tr>
        <tr><td><code>Error</code> <code>BrokerRefused</code></td><td>The broker refused it, with why (a filter that does not parse, say).</td></tr>
      </tbody>
    </table>

    <div class="callout">
      <strong>The broker never sees the password twice.</strong> The operator sends it once per
      declaration; the broker keeps only SCRAM verifiers and keeps them while the password is the same.
      Delete the Secret to get a new password: the operator declares a new one, then writes it. The
      Secret is written only once the broker has applied the user.
    </div>
  `,
})
export class ExampleComponent {
  protected readonly kalahari = `apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: {{ .Release.Name }}-orders }
spec:
  brokerRef: {{ toYaml .Values.kalahari.broker | nindent 4 }}
  address: shop.orders
  routing: [anycast]
  queues:
    - { name: shop.orders, maxConsumers: 8 }
  settings:
    deadLetterAddress: shop.dla
    maxDeliveryAttempts: 5
    redeliveryDelayMs: 1000
    redeliveryMultiplier: 2
  deletionPolicy: DeleteIfEmpty
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariAddress
metadata: { name: {{ .Release.Name }}-events }
spec:
  brokerRef: {{ toYaml .Values.kalahari.broker | nindent 4 }}
  address: shop.events
  routing: [multicast]
  shared: true          # other services' charts declare their own subscriptions on it
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariUser
metadata: { name: {{ .Release.Name }} }
spec:
  brokerRef: {{ toYaml .Values.kalahari.broker | nindent 4 }}
  username: shop-orders
  limits: { maxConnections: 20 }
---
apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariPermission
metadata: { name: {{ .Release.Name }} }
spec:
  brokerRef: {{ toYaml .Values.kalahari.broker | nindent 4 }}
  users: [{{ .Release.Name }}]
  rules:
    - addresses: [shop.orders]
      permissions: [consume]
    - addresses: [shop.events]
      permissions: [send]`;

  protected readonly deployment = `spec:
  template:
    spec:
      containers:
        - name: orders
          image: example/orders:1.4.2
          envFrom:
            - secretRef: { name: {{ .Release.Name }}-kalahari }
          # The service reads username, password, host, amqpPort (or amqpUrl).`;

  protected readonly divert = `apiVersion: kalahari.softwarity.io/v1alpha1
kind: KalahariDivert
metadata:
  name: invoices
spec:
  brokerRef:
    name: {{ .Values.kalahari.broker.name }}
    namespace: {{ .Values.kalahari.broker.namespace }}
  address: shop.inbound
  forwardingAddress: shop.invoices
  exclusive: true                  # moved; false (default): copied
  filter: "kind = 'invoice'"       # optional: only what it matches`;

  protected readonly values = `kalahari:
  broker: { name: kalahari, namespace: messaging }`;

  protected readonly status = `kubectl -n shop get kalahariaddresses,kalahariusers,kalaharipermissions
# NAME                                      ADDRESS       READY   REASON
# kalahariaddress/orders-orders             shop.orders   True    Applied
# kalahariaddress/orders-events             shop.events   True    Applied
# NAME                  USERNAME      SECRET            READY
# kalahariuser/orders   shop-orders   orders-kalahari   True
# NAME                        READY   REASON
# kalaharipermission/orders   True    Applied`;
}
