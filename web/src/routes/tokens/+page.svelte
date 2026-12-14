<script lang="ts">
  import { ApiTokenManager, PageHeader } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { session } from '$lib/state/session.svelte.js';
</script>

<div class="u-main-col">
  <PageHeader
    breadcrumbs={[{ label: 'Cluster & Access' }]}
    title="API tokens"
    description="Create scoped, expiring Bearer tokens for scripts, automation, and AI integrations."
  />

  <div class="u-main-body" style="padding: 0 var(--space-6) var(--space-8)">
    <ApiTokenManager
      {api}
      userPermissions={session.user?.permissions ?? []}
      isAdmin={session.isAdmin}
      samplePath="/api/v1/servers"
    />
  </div>
</div>
