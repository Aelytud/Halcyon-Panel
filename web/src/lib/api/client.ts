import { createApiClient, createMockFetch, isMockData } from "@aelytud/kronos-ui";
import { halcyonMock } from "../mock/halcyon.js";

/**
 * The one HTTP client of the app (problem+json errors, 401 → /login).
 * TEMPORARY: on mock data (DataSourceBanner) requests are answered in the browser.
 */
export const api = createApiClient(isMockData() ? { fetch: createMockFetch(halcyonMock) } : {});
