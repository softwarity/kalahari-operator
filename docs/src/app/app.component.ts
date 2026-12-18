import { Component, CUSTOM_ELEMENTS_SCHEMA, DestroyRef, inject } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { filter, skip } from 'rxjs';
import { NavigationEnd, Router, RouterOutlet, RouterLink, RouterLinkActive } from '@angular/router';
import { MatIconModule } from '@angular/material/icon';

interface DocLink {
  path: string;
  label: string;
  icon: string;
}

@Component({
  selector: 'app-root',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, MatIconModule],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  templateUrl: './app.component.html',
  styleUrl: './app.component.scss',
})
export class AppComponent {
  constructor() {
    // After a navigation (not the first page load), the content takes the
    // focus, so that a screen reader reads the new page.
    inject(Router)
      .events.pipe(
        filter((e) => e instanceof NavigationEnd),
        skip(1),
        takeUntilDestroyed(inject(DestroyRef)),
      )
      .subscribe(() => document.getElementById('content')?.focus({ preventScroll: true }));
  }

  /** The skip link: focus the content without changing the route. */
  protected skipToContent(event: Event): void {
    event.preventDefault();
    document.getElementById('content')?.focus();
  }

  protected readonly links: DocLink[] = [
    { path: '/', label: 'Concepts', icon: 'hub' },
    { path: '/install', label: 'Install', icon: 'download' },
    { path: '/broker-chart', label: 'The broker\'s chart', icon: 'inventory_2' },
    { path: '/example', label: 'A service', icon: 'deployed_code' },
    { path: '/reference', label: 'Reference', icon: 'list_alt' },
    { path: '/tenancy', label: 'Tenancy', icon: 'shield' },
    { path: '/deletion', label: 'Deletion', icon: 'delete_sweep' },
    { path: '/cluster', label: 'Deployed brokers', icon: 'dns' },
    { path: '/troubleshooting', label: 'Troubleshooting', icon: 'build' },
  ];
}
