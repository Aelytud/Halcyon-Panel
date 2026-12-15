import { redirect } from '@sveltejs/kit';
import { session } from '$lib/state/session.svelte.js';
import type { LayoutLoad } from './$types';

export const ssr = false;

/*
 * Nothing of the app is drawn before the session is known. Anonymous visitors go to /login
 * before the first paint, so the shell never flashes up for someone who is not signed in.
 */
export const load: LayoutLoad = async ({ url }) => {
  if (url.pathname.startsWith('/login')) return {};
  let user = session.user;
  try {
    user ??= await session.load();
  } catch {
    // Server unreachable: render, and let the page show the error it gets.
    return {};
  }
  if (!user) redirect(307, `/login?return_to=${encodeURIComponent(url.pathname + url.search)}`);
  return {};
};
