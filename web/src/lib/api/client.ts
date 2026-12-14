import { createApiClient } from "@aelytud/kronos-ui";

/** The one HTTP client of the app (problem+json errors, 401 -> /login). */
export const api = createApiClient();
