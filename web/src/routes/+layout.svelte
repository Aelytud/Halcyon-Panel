<script lang="ts">
  import { pollVisible } from '$lib/poll.js';
  import { env as publicEnv } from '$env/dynamic/public';
  import { goto, onNavigate } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Callout,
    EmptyState,
    KronosShell,
    ToastViewport,
    keyboardActions, installKeyNav,
    kronosApps,
    pageTransition,
    registerHotkey,
    type CommandGroup,
    type NavGroupDef,
    type NavItemDef,
    type NotificationItem
  } from '@aelytud/kronos-ui';
  import { untrack, type Snippet } from 'svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import '../app.css';
  import {
    canViewAccess,
    getAccess,
    getAlertServerCount,
    getShellAlerts,
    getShellPrincipal,
    hasAnyPerm,
    hasPerm,
    isAccessLoaded,
    isAdmin,
    loadShellState,
    refreshShellAlerts,
    session
  } from '$lib/state/session.svelte.js';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();

  const kronosAppList = kronosApps(publicEnv.PUBLIC_KRONOS_APPS);
  const onLogin = $derived(page.url.pathname.startsWith('/login'));

  $effect(() => {
    if (!onLogin) void untrack(loadShellState);
  });

  $effect(() => {
    if (onLogin || !session.authenticated) return;
    // The dashboard and node list supply both alert feeds themselves.
    if (page.url.pathname === '/' || page.url.pathname === '/nodes') return;
    return pollVisible(refreshShellAlerts, 30_000);
  });

  $effect(() => {
    const unsubs = [
      registerHotkey('g s', () => void goto('/'), { label: 'Servers', group: 'Navigation' }),
      registerHotkey('g n', () => void goto('/servers/new'), {
        label: 'Create server',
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
        label: 'Access & groups',
        group: 'Navigation'
      }),
      registerHotkey('g k', () => void goto('/tokens'), {
        label: 'API tokens',
        group: 'Navigation'
      })
    ];
    return () => {
      for (const off of unsubs) off();
    };
  });

  const alertTimes = new SvelteMap<string, number>();
  const readIds = new SvelteSet<string>();
  const dismissedIds = new SvelteSet<string>();

  $effect(() => {
    const active = new Set(getShellAlerts().map((a) => a.id));
    const now = Date.now();
    for (const id of active) {
      if (!alertTimes.has(id)) alertTimes.set(id, now);
    }
    for (const id of [...alertTimes.keys()]) {
      if (!active.has(id)) alertTimes.delete(id);
    }
    for (const id of [...readIds]) {
      if (!active.has(id)) readIds.delete(id);
    }
    for (const id of [...dismissedIds]) {
      if (!active.has(id)) dismissedIds.delete(id);
    }
  });

  const shellNotes = $derived<NotificationItem[]>(
    getShellAlerts()
      .filter((a) => !dismissedIds.has(a.id))
      .map((a) => ({
        ...a,
        time: alertTimes.get(a.id) ?? Date.now(),
        read: readIds.has(a.id)
      }))
  );

  const currentPath = $derived(page.url.pathname);

  const hasAnyAccess = $derived(
    isAdmin() ||
      hasAnyPerm(
        'server.view',
        'server.create',
        'server.power',
        'template.manage',
        'egg.import',
        'node.select',
        'tokens.manage',
        'rbac.read',
        'rbac.manage',
        'admin.cluster',
        'admin.rbac'
      ) ||
      Boolean(getAccess()?.hasServerGrants) ||
      getAlertServerCount() > 0
  );

  const canViewSettings = $derived(isAdmin() || hasAnyPerm('quota.manage', 'network.manage'));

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
    if (hasPerm('server.create')) {
      gameItems.push({
        label: 'Create server',
        icon: 'plus',
        href: '/servers/new',
        active: currentPath === '/servers/new',
        shortcut: 'g n'
      });
    }
    if (hasAnyPerm('server.view', 'server.create', 'template.manage', 'egg.import')) {
      gameItems.push({
        label: 'Templates & eggs',
        icon: 'box',
        href: '/templates',
        active: currentPath.startsWith('/templates'),
        shortcut: 'g t'
      });
    }

    const infraItems: NavItemDef[] = [
      {
        label: 'Nodes',
        icon: 'cpu',
        href: '/nodes',
        active: currentPath.startsWith('/nodes'),
        shortcut: 'g c'
      }
    ];

    const systemItems: NavItemDef[] = [];
    if (canViewAccess()) {
      systemItems.push({
        label: 'Access & groups',
        icon: 'shield',
        href: '/access',
        active: currentPath.startsWith('/access'),
        shortcut: 'g a'
      });
    }
    if (isAdmin() || hasPerm('tokens.manage')) {
      systemItems.push({
        label: 'API tokens',
        icon: 'key',
        href: '/tokens',
        active: currentPath.startsWith('/tokens'),
        shortcut: 'g k'
      });
    }
    if (canViewSettings) {
      systemItems.push({
        label: 'Settings',
        icon: 'settings',
        href: '/settings',
        active: currentPath.startsWith('/settings'),
        shortcut: 'g e'
      });
    }

    return [
      { title: 'Game servers', items: gameItems },
      { title: 'Infrastructure', items: infraItems },
      ...(systemItems.length > 0 ? [{ title: 'System', items: systemItems }] : [])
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

  $effect(() => keyboardActions([
    ['R', 'Restart focused server'],
    ['X', 'Review deletion in server settings or file selection']
  ]));
  $effect(() => installKeyNav({ wasd: true, when: () => !document.activeElement?.closest('iframe, [data-nav=off], .xterm, .cm-editor'), onQuit: () => { if (location.pathname !== '/') history.back(); } }));

  // Pages rise in softly instead of popping (kit motion helper).
  onNavigate(pageTransition);
</script>

{#if onLogin}
  {@render children()}
{:else}
  <KronosShell
    appId="halcyon"
    apps={kronosAppList}
    notifications={shellNotes}
    onNotificationsRead={(ids) => {
      for (const id of ids) readIds.add(id);
    }}
    onNotificationsUnread={(id) => {
      readIds.delete(id);
    }}
    onNotificationsDismiss={(ids) => {
      for (const id of ids) dismissedIds.add(id);
    }}
    appName="Halcyon"
    brandLinks={[]}
    showRail={false}
    {navGroups}
    {commandGroups}
    principal={getShellPrincipal()}
    accessHref={canViewAccess() ? '/access' : undefined}
    settingsHref={canViewSettings ? '/settings' : undefined}
    onSignOut={() => void session.logout()}
  >
    {#snippet logo()}<img src="/logo.svg" alt="" width="32" height="32" />{/snippet}

    {#if session.user && isAccessLoaded() && !hasAnyAccess}
      <div class="u-main-col">
        <div class="u-main-body">
          <Callout tone="warning" word="No permissions assigned">
            Signed in as <strong>{session.user.displayName ?? session.user.username}</strong> with groups
            <code>{(session.user.groups ?? []).join(', ') || '(none)'}</code>.
            Matching <code>grp-halcyon-*</code> Authentik groups are auto-discovered and start empty until an administrator grants permissions on the Access page.
          </Callout>
          <EmptyState
            title="Waiting for server permissions"
            description="Ask a Halcyon administrator to configure permissions for your group or share a server with you."
          />
        </div>
      </div>
    {:else}
      {@render children()}
    {/if}
  </KronosShell>
{/if}

{#if onLogin}<ToastViewport />{/if}
