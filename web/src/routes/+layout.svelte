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
    pushToast,
    registerHotkey,
    type AelytudAppEntry,
    type AelytudPrincipal,
    type CommandGroup,
    type NavGroupDef,
    type StatusLineSegment
  } from '@aelytud/kronos-ui';
  import { logout } from '$lib/api/halcyon.js';
  import {
    clearMeState,
    getClusterAlert,
    getClusterSummary,
    getMeState,
    isOidcEnabled,
    loadShellState
  } from '$lib/state/session.svelte.js';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();

  $effect(() => {
    void loadShellState();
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

  const me = $derived(getMeState());
  const oidcEnabled = $derived(isOidcEnabled());
  const clusterSummary = $derived(getClusterSummary());
  const clusterAlert = $derived(getClusterAlert());
  const currentPath = $derived(page.url.pathname);

  const apps: AelytudAppEntry[] = [
    { id: 'autoland', name: 'Autoland', href: '#autoland', icon: 'home', description: 'Portal' },
    { id: 'keto', name: 'Keto', href: '#keto', icon: 'terminal', description: 'Workspaces' },
    { id: 'halcyon', name: 'Halcyon', href: '/', icon: 'server', description: 'Game panel' },
    { id: 'homemanager', name: 'Homemanager', href: '#homemanager', icon: 'activity', description: 'Smart home' }
  ];

  const shellPrincipal = $derived<AelytudPrincipal | null>(
    me
      ? {
          uid: me.user_id,
          username: me.username,
          email: me.email ?? undefined,
          groups: me.group_names,
          isAdmin: me.is_admin
        }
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
    if (me) {
      segs.push({ text: me.username });
    }
    return segs;
  });

  async function handleLogout(): Promise<void> {
    try {
      await logout();
      clearMeState();
      pushToast({ title: 'Signed out', tone: 'info' });
      window.location.reload();
    } catch (err) {
      pushToast({
        title: 'Sign out failed',
        description: err instanceof Error ? err.message : 'Unable to clear session',
        tone: 'danger'
      });
    }
  }
</script>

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
    {#if me}
      <div class="user-box">
        <UserRow
          name={me.username}
          email={me.role_names.join(', ') || 'member'}
          onclick={() => void goto('/access')}
        />
        <div class="user-meta">
          {#if me.is_admin}
            <Status tone="info" quiet>Admin</Status>
          {/if}
          <Button size="sm" variant="ghost" onclick={handleLogout}>Sign out</Button>
        </div>
      </div>
    {:else if oidcEnabled}
      <div class="user-box">
        <Status tone="warning">Not signed in</Status>
        <Button href="/api/v1/auth/oidc/login" size="sm" variant="secondary" block>
          Sign in with Authentik
        </Button>
      </div>
    {:else}
      <div class="user-box">
        <span class="u-user-name">Unauthenticated</span>
        <span class="u-user-sub">Outpost / OIDC required</span>
      </div>
    {/if}
  {/snippet}

  {@render children()}
</KronosShell>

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
