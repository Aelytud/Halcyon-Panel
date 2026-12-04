<script setup lang="ts">
import type { AuthMe, NodesResponse } from '~/composables/useHalcyonApi'

const route = useRoute()
const router = useRouter()
const { apiFetch, logout } = useHalcyonApi()
const { initTheme, applyTheme } = useTheme()
const { pushToast } = useToast()

const me = useState<AuthMe | null>('halcyon-me', () => null)
const clusterSummary = useState<string>('halcyon-cluster-summary', () => 'k8s')
const clusterAlert = useState<string | undefined>('halcyon-cluster-alert', () => undefined)
const oidcEnabled = useState<boolean>('halcyon-oidc-enabled', () => false)

onMounted(async () => {
  initTheme()
  try {
    const cfg = await apiFetch<{ oidc_enabled?: boolean }>('/api/v1/auth/config')
    oidcEnabled.value = Boolean(cfg.oidc_enabled)
  } catch {
    oidcEnabled.value = false
  }
  try {
    me.value = await apiFetch<AuthMe>('/api/v1/auth/me')
  } catch {
    me.value = null
  }
  try {
    const nodes = await apiFetch<NodesResponse>('/api/v1/nodes')
    if (nodes.cluster_connected) {
      const ready = nodes.nodes.filter(n => n.ready).length
      clusterSummary.value = `${ready}/${nodes.nodes.length} nodes ready`
      clusterAlert.value = ready < nodes.nodes.length ? 'node degraded' : undefined
    } else {
      clusterSummary.value = 'cluster offline'
      clusterAlert.value = undefined
    }
  } catch {
    clusterSummary.value = 'api unreachable'
  }
})

useHotkeys([
  { combo: 'g s', label: 'Servers', group: 'Navigation', handler: () => router.push('/') },
  { combo: 'g n', label: 'New server', group: 'Navigation', handler: () => router.push('/servers/new') },
  { combo: 'g t', label: 'Templates & eggs', group: 'Navigation', handler: () => router.push('/templates') },
  { combo: 'g c', label: 'Cluster nodes', group: 'Navigation', handler: () => router.push('/nodes') },
  { combo: 'g a', label: 'Access & RBAC', group: 'Navigation', handler: () => router.push('/access') }
])

const railItems = computed(() => [
  { icon: 'server', label: 'Servers', to: '/', active: route.path === '/' || route.path.startsWith('/servers') },
  { icon: 'box', label: 'Templates', to: '/templates', active: route.path.startsWith('/templates') },
  { icon: 'home', label: 'Nodes', to: '/nodes', active: route.path.startsWith('/nodes') },
  { icon: 'shield', label: 'Access & RBAC', to: '/access', active: route.path.startsWith('/access') }
])

const statusLeft = computed(() => [
  { text: '1:servers', to: '/', active: route.path === '/' || route.path.startsWith('/servers') },
  { text: '2:templates', to: '/templates', active: route.path.startsWith('/templates') },
  { text: '3:nodes', to: '/nodes', active: route.path.startsWith('/nodes') },
  { text: '4:access', to: '/access', active: route.path.startsWith('/access') }
])

const statusRight = computed(() => {
  const segs: Array<{ text: string; tone?: 'success' | 'warning' | 'danger' | 'info' }> = []
  if (clusterAlert.value) {
    segs.push({ text: clusterAlert.value, tone: 'warning' })
  }
  segs.push({ text: clusterSummary.value, tone: clusterSummary.value.includes('offline') ? 'warning' : 'success' })
  if (me.value) {
    segs.push({ text: me.value.username })
  }
  return segs
})

const commandGroups = computed(() => [
  {
    title: 'Go to',
    items: [
      { label: 'Servers', shortcut: 'g s', run: () => router.push('/') },
      { label: 'Deploy new server', shortcut: 'g n', run: () => router.push('/servers/new') },
      { label: 'Templates & eggs', shortcut: 'g t', run: () => router.push('/templates') },
      { label: 'Cluster nodes', shortcut: 'g c', run: () => router.push('/nodes') },
      { label: 'Access, RBAC & Appearance', shortcut: 'g a', run: () => router.push('/access') }
    ]
  },
  {
    title: 'Theme',
    items: (['graphite', 'ink', 'coal', 'paper', 'ash', 'frost'] as const).map(t => ({
      label: `Theme: ${t}`,
      run: () => applyTheme(t)
    }))
  }
])

function openCommandMenu() {
  window.dispatchEvent(new Event('kronos:command'))
}

async function handleLogout() {
  try {
    await logout()
    me.value = null
    pushToast({ title: 'Signed out', tone: 'info' })
    window.location.reload()
  } catch (err) {
    pushToast({
      title: 'Sign out failed',
      detail: err instanceof Error ? err.message : 'Unable to clear session',
      tone: 'danger'
    })
  }
}
</script>

<template>
  <div class="u-app">
    <nav class="u-rail" aria-label="Primary rail">
      <NuxtLink to="/" class="u-rail-logo" aria-label="Halcyon">
        <svg class="u-logo" viewBox="0 0 22 22" aria-hidden="true">
          <rect x="2" y="2" width="18" height="18" rx="4" fill="none" stroke="currentColor" stroke-width="1.5" />
          <rect x="2" y="17" width="7" height="3" rx="1" fill="var(--accent)" />
          <path d="M7.5 14 11 6.5 14.5 14M8.7 11.8h4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </NuxtLink>

      <div class="u-rail-items">
        <NuxtLink
          v-for="item in railItems"
          :key="item.to"
          :to="item.to"
          class="u-rail-item"
          :class="{ 'is-active': item.active }"
          :title="item.label"
          :aria-label="item.label"
        >
          <KIcon :name="item.icon" />
        </NuxtLink>
      </div>

      <div class="u-rail-foot">
        <NuxtLink to="/access" class="u-rail-item" title="Access & Appearance" aria-label="Access">
          <KIcon name="settings" />
        </NuxtLink>
      </div>
    </nav>

    <aside class="u-sidebar">
      <div class="u-sidebar-head">
        <button type="button" class="u-switcher" @click="openCommandMenu">
          <span class="u-wordmark">halcyon</span>
          <span class="u-switcher-sub">k8s</span>
          <KIcon name="chevrons-up-down" />
        </button>
      </div>

      <div class="u-sidebar-body">
        <div class="u-nav-group">
          <button type="button" class="u-nav-item" style="border: 0; background: transparent; cursor: pointer" @click="openCommandMenu">
            <span class="u-nav-label">Command menu</span>
            <span class="u-kbd">⌘K</span>
          </button>
          <NuxtLink to="/" class="u-nav-item" :class="{ 'is-active': route.path === '/' || (route.path.startsWith('/servers') && route.path !== '/servers/new') }">
            <span class="u-nav-label">Servers</span>
          </NuxtLink>
          <NuxtLink to="/servers/new" class="u-nav-item" :class="{ 'is-active': route.path === '/servers/new' }">
            <span class="u-nav-label">New server</span>
          </NuxtLink>
          <NuxtLink to="/templates" class="u-nav-item" :class="{ 'is-active': route.path.startsWith('/templates') }">
            <span class="u-nav-label">Templates &amp; eggs</span>
          </NuxtLink>
        </div>

        <div class="u-nav-group">
          <div class="u-nav-group-title">Cluster</div>
          <NuxtLink to="/nodes" class="u-nav-item" :class="{ 'is-active': route.path.startsWith('/nodes') }">
            <span class="u-nav-label">Nodes</span>
          </NuxtLink>
          <NuxtLink to="/access" class="u-nav-item" :class="{ 'is-active': route.path.startsWith('/access') }">
            <span class="u-nav-label">Access &amp; Settings</span>
          </NuxtLink>
        </div>
      </div>

      <div class="u-sidebar-foot">
        <div v-if="me" style="display: flex; align-items: center; justify-content: space-between; gap: 8px; width: 100%">
          <div class="u-user">
            <span class="u-user-name">{{ me.username }}</span>
            <span class="u-user-sub">{{ me.role_names.join(', ') || 'member' }}</span>
          </div>
          <KButton size="sm" variant="ghost" title="Sign out" @click="handleLogout">
            Sign out
          </KButton>
        </div>
        <a v-else-if="oidcEnabled" href="/api/v1/auth/oidc/login" class="u-btn u-btn-secondary u-btn-sm u-btn-block" style="text-decoration: none;">
          Sign in with Authentik
        </a>
        <div v-else class="u-user">
          <span class="u-user-name">Unauthenticated</span>
          <span class="u-user-sub">Outpost / OIDC required</span>
        </div>
      </div>
    </aside>

    <main class="u-main">
      <slot />
    </main>

    <KStatusLine session="halcyon" :left="statusLeft" :right="statusRight" />
    <KCommandMenu :groups="commandGroups" />
  </div>
</template>
