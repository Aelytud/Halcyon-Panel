<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { AccessManager, PageHeader, PageLayout } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { canManageAccess } from '$lib/state/session.svelte.js';

  $effect(() => {
    const tab = page.url.searchParams.get('tab');
    if (tab === 'quotas' || tab === 'network') {
      void goto(`/settings?tab=${encodeURIComponent(tab)}`, { replaceState: true });
    }
  });
</script>

<PageLayout>
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'System' }]}
      title="Access & groups"
      description="Map Authentik groups to Halcyon permissions."
    />
  {/snippet}

  <AccessManager {api} canManage={canManageAccess()} />
</PageLayout>
