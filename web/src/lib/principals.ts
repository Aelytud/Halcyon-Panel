import type { AccessPrincipalOption } from '@aelytud/kronos-ui';
import type { Group, UserSummary } from '$lib/types/halcyon.js';

/** People and groups of Authentik as choices for sharing and contingents. */
export function principalOptions(users: UserSummary[], groups: Group[]): AccessPrincipalOption[] {
  return [
    ...users.map((u) => ({
      id: u.id,
      label: u.displayName || u.username,
      kind: 'user' as const,
      hint: u.access === false ? `${u.username}, cannot open Halcyon yet` : u.username,
      email: u.email ?? undefined
    })),
    ...groups.map((g) => ({
      id: g.id,
      label: g.authentikGroupName,
      kind: 'group' as const,
      hint: typeof g.members === 'number' ? (g.members === 1 ? '1 member' : `${g.members} members`) : undefined
    }))
  ];
}
