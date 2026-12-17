<script lang="ts">
  import { ApiTokenManager, PageHeader, PageLayout } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { session } from '$lib/state/session.svelte.js';
</script>

<PageLayout>
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'System' }]}
      title="API tokens"
      description="Create scoped, expiring Bearer tokens for scripts, automation, and AI integrations."
    />
  {/snippet}

  <ApiTokenManager
    {api}
    userPermissions={session.user?.permissions ?? []}
    isAdmin={session.isAdmin}
    samplePath="/api/v1/servers"
  />
</PageLayout>
