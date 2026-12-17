import { Component } from '@angular/core';
import { CRDS } from './reference-data';

@Component({
  selector: 'app-reference',
  template: `
    <h2>Reference</h2>

    <p>
      Every field of every resource of <code>kalahari.softwarity.io/v1alpha1</code>, from their schemas.
      What the API server checks (types, bounds, CEL rules) is in the last column: a resource breaking
      one is refused when applied.
    </p>

    <nav class="toc" aria-label="Resources">
      @for (c of crds; track c.kind) {
        <a [href]="'#' + c.kind" (click)="jump($event, c.kind)">{{ c.kind }}</a>
      }
    </nav>

    @for (c of crds; track c.kind) {
      <h3 [id]="c.kind">{{ c.kind }}</h3>
      <p>
        <span class="tag">{{ c.scope }}</span>
        @if (c.short) { <span class="tag">kubectl get {{ c.short }}</span> }
        {{ c.description }}
      </p>
      @if (c.rules.length) {
        <ul>
          @for (r of c.rules; track r) { <li>{{ r }}</li> }
        </ul>
      }
      <table>
        <thead><tr><th>Field</th><th>Type</th><th>Default</th><th>Description</th><th>Checked</th></tr></thead>
        <tbody>
          @for (f of c.fields; track f[0]) {
            <tr>
              <td><code>{{ f[0] }}</code>@if (f[2]) { <span class="req" title="required">*</span> }</td>
              <td><code>{{ f[1] }}</code></td>
              <td>@if (f[3]) { <code>{{ f[3] }}</code> }</td>
              <td>{{ f[4] }}</td>
              <td>{{ f[5] }}</td>
            </tr>
          }
        </tbody>
      </table>
    }
    <p><span class="req">*</span> required.</p>
  `,
  styles: [
    `
      .toc { display: flex; flex-wrap: wrap; gap: 0.5rem 1rem; margin: 1rem 0; }
      .tag { display: inline-block; font-size: 0.8em; padding: 0 0.4em; margin-right: 0.4em; border-radius: 4px; background: rgba(127,127,127,0.15); }
      .req { color: #d14; font-weight: bold; }
    `,
  ],
})
export class ReferenceComponent {
  protected readonly crds = CRDS;

  /** Scrolls to a resource without changing the route (hash routing). */
  protected jump(event: Event, id: string): void {
    event.preventDefault();
    document.getElementById(id)?.scrollIntoView({ behavior: 'smooth' });
  }
}
