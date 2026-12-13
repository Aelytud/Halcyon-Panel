<script lang="ts">
  import { installKeyNav } from '@aelytud/kronos-ui';
  import '../app.css';
  import type { Snippet } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Callout,
    EmptyState,
    KronosShell,
    Status,
    ToastViewport,
    DataSourceBanner,
    registerHotkey,
    type CommandGroup,
    type NavGroupDef,
    type NavItemDef
  } from '@aelytud/kronos-ui';
  import {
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
        label: 'Access & permissions',
        group: 'Navigation'
      })
    ];
    return () => {
      for (const off of unsubs) off();
    };
  });

  const clusterSummary = $derived(getClusterSummary());
  const clusterAlert = $derived(getClusterAlert());
  const currentPath = $derived(page.url.pathname);

  const hasAnyPermission = $derived(
    session.isAdmin ||
      session.canAny(
        'server.view',
        'server.create',
        'server.power',
        'template.manage',
        'node.select',
        'rbac.read',
        'rbac.manage'
      )
  );

  const navGroups = $derived.by<NavGroupDef[]>(() => {
    const gameItems: NavItemDef[] = [
      {
        label: 'Servers',
        icon: 'server',
        href: '/',
        active:
          currentPath === '/' ||
          (currentPath.startsWith('/servers') && currentPath !== '/servers/new'),
        shortcut: 'g s'
      }
    ];
    if (session.can('server.create')) {
      gameItems.push({
        label: 'Create server',
        icon: 'plus',
        href: '/servers/new',
        active: currentPath === '/servers/new',
        shortcut: 'g n'
      });
    }
    gameItems.push({
      label: 'Templates & eggs',
      icon: 'box',
      href: '/templates',
      active: currentPath.startsWith('/templates'),
      shortcut: 'g t'
    });

    const infraItems: NavItemDef[] = [
      {
        label: 'Nodes',
        icon: 'cpu',
        href: '/nodes',
        active: currentPath.startsWith('/nodes'),
        shortcut: 'g c'
      }
    ];
    if (session.canViewAccess) {
      infraItems.push({
        label: 'Access & Groups',
        icon: 'shield',
        href: '/access',
        active: currentPath.startsWith('/access'),
        shortcut: 'g a'
      });
    }

    return [
      { title: 'Game Servers', items: gameItems },
      { title: 'Cluster & Access', items: infraItems }
    ];
  });

  const commandGroups = $derived<CommandGroup[]>([
    {
      title: 'Navigate',
      items: navGroups.flatMap((g) =>
        g.items.map((i) => ({
          id: i.href ?? i.label,
          label: i.label,
          shortcut: i.shortcut,
          onRun: () => {
            if (i.href) void goto(i.href);
          }
        }))
      )
    }
  ]);

  // Arrows or WASD move, E or Enter presses, Q closes or goes back.
  $effect(() => installKeyNav({ onQuit: () => { if (location.pathname !== '/') history.back(); } }));
</script>

<DataSourceBanner />

{#if onLogin}
  {@render children()}
{:else}
  <KronosShell
    appId="halcyon"
    appName="Halcyon"
    appSub="Game servers"
    showRail={false}
    {navGroups}
    {commandGroups}
    principal={session.shellPrincipal}
    accessHref={session.canViewAccess ? '/access' : undefined}
    onSignOut={() => void session.logout()}
  >
    {#snippet logo()}<img src="/logo.svg" alt="" width="24" height="24" />{/snippet}
    {#snippet topbar()}
      <Status tone={clusterAlert ? 'warning' : clusterSummary.includes('offline') ? 'warning' : 'success'}>
        {clusterAlert || clusterSummary}
      </Status>
    {/snippet}

    {#if session.user && !hasAnyPermission}
      <div style="padding: var(--space-6); display: flex; flex-direction: column; gap: var(--space-4)">
        <Callout tone="warning" word="No permissions assigned">
          Signed in as <strong>{session.user.displayName ?? session.user.username}</strong> with groups
          <code>{(session.user.groups ?? []).join(', ') || '(none)'}</code>.
          Matching <code>grp-halcyon-*</code> Authentik groups are auto-discovered and start empty until an administrator grants permissions on the Access page.
        </Callout>
        <EmptyState
          title="Waiting for server permissions"
          description="Ask a Halcyon administrator to configure permissions for your group."
        />
      </div>
    {:else}
      {@render children()}
    {/if}
  </KronosShell>
{/if}

{#if onLogin}<ToastViewport />{/if}
