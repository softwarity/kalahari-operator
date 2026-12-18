import { Routes } from '@angular/router';

export const routes: Routes = [
  {
    path: '',
    title: 'Concepts · Kalahari operator',
    pathMatch: 'full',
    loadComponent: () => import('./pages/concepts.component').then((m) => m.ConceptsComponent),
  },
  {
    path: 'install',
    title: 'Install · Kalahari operator',
    loadComponent: () => import('./pages/install.component').then((m) => m.InstallComponent),
  },
  {
    path: 'broker-chart',
    title: 'The broker\'s chart · Kalahari operator',
    loadComponent: () => import('./pages/broker-chart.component').then((m) => m.BrokerChartComponent),
  },
  {
    path: 'example',
    title: 'A service · Kalahari operator',
    loadComponent: () => import('./pages/example.component').then((m) => m.ExampleComponent),
  },
  {
    path: 'reference',
    title: 'Reference · Kalahari operator',
    loadComponent: () => import('./pages/reference.component').then((m) => m.ReferenceComponent),
  },
  {
    path: 'tenancy',
    title: 'Tenancy · Kalahari operator',
    loadComponent: () => import('./pages/tenancy.component').then((m) => m.TenancyComponent),
  },
  {
    path: 'deletion',
    title: 'Deletion · Kalahari operator',
    loadComponent: () => import('./pages/deletion.component').then((m) => m.DeletionComponent),
  },
  {
    path: 'cluster',
    title: 'Deployed brokers · Kalahari operator',
    loadComponent: () => import('./pages/cluster.component').then((m) => m.ClusterComponent),
  },
  {
    path: 'troubleshooting',
    title: 'Troubleshooting · Kalahari operator',
    loadComponent: () => import('./pages/troubleshooting.component').then((m) => m.TroubleshootingComponent),
  },
  { path: '**', redirectTo: '' },
];
