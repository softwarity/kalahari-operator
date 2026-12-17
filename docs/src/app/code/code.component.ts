import { Component, computed, input } from '@angular/core';
import Prism from 'prismjs';
// Side-effect imports register the languages on the global Prism instance.
import 'prismjs/components/prism-yaml';
import 'prismjs/components/prism-toml';
import 'prismjs/components/prism-bash';

// No automatic highlighting of the whole page: each block renders its own.
Prism.manual = true;

export type CodeLang = 'yaml' | 'toml' | 'bash';

/**
 * A Prism-highlighted code block with the Catppuccin Mocha theme.
 *
 * ```html
 * <app-code lang="yaml" [code]="snippet" />
 * ```
 *
 * Snippets live in fields: YAML and shell are full of `{` and `<`, which a
 * template would have to escape. The highlighted HTML is computed from the
 * inputs, so it follows them; Prism escapes the code it highlights.
 */
@Component({
  selector: 'app-code',
  template: `
    <pre class="code-block" tabindex="0" [class]="'language-' + lang()"><code
      [class]="'language-' + lang()" [innerHTML]="html()"></code></pre>
  `,
  styles: [
    `
      :host {
        display: block;
      }
    `,
  ],
})
export class CodeComponent {
  readonly lang = input<CodeLang>('yaml');
  readonly code = input('');

  protected readonly html = computed(() =>
    Prism.highlight(this.code(), Prism.languages[this.lang()], this.lang()),
  );
}
