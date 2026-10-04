import { afterEach, vi } from 'vitest';
import { cleanup } from '@testing-library/svelte';

// Every rendered component leaves the document between tests, so one test cannot find an element
// another one mounted.
afterEach(cleanup);

// jsdom has no matchMedia, and the app asks it about colour scheme and reduced motion as it
// starts. Without this a mount throws before anything renders. Reduced motion is reported as on,
// so transitions settle immediately instead of leaving tests to race them.
vi.stubGlobal('matchMedia', (query: string) => ({
	matches: query.includes('prefers-reduced-motion'),
	media: query,
	onchange: null,
	addEventListener: () => {},
	removeEventListener: () => {},
	addListener: () => {},
	removeListener: () => {},
	dispatchEvent: () => false
}));
