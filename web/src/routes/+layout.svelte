<script lang="ts">
  import '../app.css';
  import type { Snippet } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Button,
    KronosShell,
    Status,
    UserRow,
    registerHotkey,
    type AelytudAppEntry,
    type AelytudPrincipal,
    type CommandGroup,
    type NavGroupDef,
    type StatusLineSegment
  } from '@aelytud/kronos-ui';
  import {
    getAccess,
    getClusterAlert,
    getClusterSummary,
    loadShellState,
    session
  } from '$lib/state/session.svelte.js';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();

  const onLogin = $derived(page.url.pathname.startsWith('/login'));

  // Anonymous users are redirected to /login by the API client (401 handler).
  $effect(() => {
    if (!onLogin) void loadShellState();
  });

  $effect(() => {
    const unsubs = [
      registerHotkey('g s', () => void goto('/'), { label: 'Servers', group: 'Navigation' }),
      registerHotkey('g n', () => void goto('/servers/new'), {
        label: 'New server',
        group: 'Navigation'
      }),
      registerHotkey('g t', () => void goto('/templates'), {
        label: 'Templates & eggs',
        group: 'Navigation'
      }),
      registerHotkey('g c', () => void goto('/nodes'), {
        label: 'Cluster nodes',
        group: 'Navigation'
      }),
      registerHotkey('g a', () => void goto('/access'), {
        label: 'Access & RBAC',
        group: 'Navigation'
      })
    ];
    return () => {
      for (const off of unsubs) off();
    };
  });

  const access = $derived(getAccess());
  const clusterSummary = $derived(getClusterSummary());
  const clusterAlert = $derived(getClusterAlert());
  const currentPath = $derived(page.url.pathname);

  const apps: AelytudAppEntry[] = [
    { id: 'autoland', name: 'Autoland', href: '#autoland', icon: 'home', description: 'Portal' },
    { id: 'keto', name: 'Keto', href: '#keto', icon: 'terminal', description: 'Workspaces' },
    { id: 'halcyon', name: 'Halcyon', href: '/', icon: 'server', description: 'Game panel' },
    { id: 'homemanager', name: 'Homemanager', href: '#homemanager', icon: 'activity', description: 'Smart home' }
  ];

  // Admin in Halcyon = the `admin.rbac` permission from the database role mappings.
  const shellPrincipal = $derived<AelytudPrincipal | null>(
    session.shellPrincipal
      ? { ...session.shellPrincipal, isAdmin: access?.isAdmin ?? false }
      : null
  );

  const navGroups = $derived<NavGroupDef[]>([
    {
      items: [
        {
          label: 'Command menu',
          shortcut: 'mod+k',
          onClick: () => window.dispatchEvent(new Event('kronos:command'))
        },
        {
          label: 'Servers',
          href: '/',
          active:
            currentPath === '/' ||
            (currentPath.startsWith('/servers') && currentPath !== '/servers/new'),
          shortcut: 'g s'
        },
        {
          label: 'New server',
          href: '/servers/new',
          active: currentPath === '/servers/new',
          shortcut: 'g n'
        },
        {
          label: 'Templates & eggs',
          href: '/templates',
          active: currentPath.startsWith('/templates'),
          shortcut: 'g t'
        }
      ]
    },
    {
      title: 'Cluster',
      items: [
        {
          label: 'Nodes',
          href: '/nodes',
          active: currentPath.startsWith('/nodes'),
          shortcut: 'g c'
        },
        {
          label: 'Access & Settings',
          href: '/access',
          active: currentPath.startsWith('/access'),
          shortcut: 'g a'
        }
      ]
    }
  ]);

  const commandGroups = $derived<CommandGroup[]>([
    {
      title: 'Go to',
      items: [
        { label: 'Servers', shortcut: 'g s', onRun: () => void goto('/') },
        { label: 'Deploy new server', shortcut: 'g n', onRun: () => void goto('/servers/new') },
        { label: 'Templates & eggs', shortcut: 'g t', onRun: () => void goto('/templates') },
        { label: 'Cluster nodes', shortcut: 'g c', onRun: () => void goto('/nodes') },
        { label: 'Access, RBAC & Appearance', shortcut: 'g a', onRun: () => void goto('/access') }
      ]
    }
  ]);

  const statusLeft = $derived<StatusLineSegment[]>([
    {
      text: '1:servers',
      href: '/',
      active: currentPath === '/' || currentPath.startsWith('/servers')
    },
    {
      text: '2:templates',
      href: '/templates',
      active: currentPath.startsWith('/templates')
    },
    {
      text: '3:nodes',
      href: '/nodes',
      active: currentPath.startsWith('/nodes')
    },
    {
      text: '4:access',
      href: '/access',
      active: currentPath.startsWith('/access')
    }
  ]);

  const statusRight = $derived.by<StatusLineSegment[]>(() => {
    const segs: StatusLineSegment[] = [];
    if (clusterAlert) {
      segs.push({ text: clusterAlert, tone: 'warning' });
    }
    segs.push({
      text: clusterSummary,
      tone: clusterSummary.includes('offline') ? 'warning' : 'success'
    });
    if (session.user) {
      segs.push({ text: session.user.username });
    }
    return segs;
  });
</script>

{#if onLogin}
  {@render children()}
{:else}
  <KronosShell
    appId="halcyon"
    appName="halcyon"
    appSub="k8s"
    {apps}
    {navGroups}
    {commandGroups}
    principal={shellPrincipal}
    settingsHref="/access"
    {statusLeft}
    {statusRight}
  >
    {#snippet sidebarFooter()}
      {#if session.user}
        <div class="user-box">
          <UserRow
            name={session.name}
            email={access?.roleNames.join(', ') || 'member'}
            onclick={() => void goto('/access')}
          />
          <div class="user-meta">
            {#if access?.isAdmin}
              <Status tone="info" quiet>Admin</Status>
            {/if}
            {#if session.user.method !== 'dev'}
              <Button size="sm" variant="ghost" onclick={() => void session.logout()}>Sign out</Button>
            {/if}
          </div>
        </div>
      {/if}
    {/snippet}

    {@render children()}
  </KronosShell>
{/if}

<style>
  .user-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .user-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 10px;
  }
</style>
