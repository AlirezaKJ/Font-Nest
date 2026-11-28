import { describe, expect, it } from 'vitest';

import { currentVersion, isNewerThanSeen } from './loader';

describe('isNewerThanSeen', () => {
	it('is true only for a version older than the one running', () => {
		expect(currentVersion).toBeTruthy();
		expect(isNewerThanSeen('0.0.1')).toBe(true);
		expect(isNewerThanSeen(currentVersion)).toBe(false);
		expect(isNewerThanSeen('999.0.0')).toBe(false);
	});

	// Nothing seen yet is a first launch, which is not an update to announce.
	it('treats nothing seen as a first launch', () => {
		expect(isNewerThanSeen(null)).toBe(false);
	});
});
