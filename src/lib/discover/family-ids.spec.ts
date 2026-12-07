import { describe, expect, it } from 'vitest';

import { isDiscoverFamilyId } from './family-ids';

describe('isDiscoverFamilyId', () => {
	it('recognises a catalogue family', () => {
		expect(isDiscoverFamilyId('gf:inter')).toBe(true);
		expect(isDiscoverFamilyId('gf:source-serif-4')).toBe(true);
	});

	it('does not take a family on this computer for one', () => {
		expect(isDiscoverFamilyId('family:0123456789abcdef0123456789abcdef')).toBe(false);
	});

	it('does not take one of a family’s files for the family', () => {
		expect(isDiscoverFamilyId('gf:inter:0123456789ab')).toBe(false);
	});

	it('refuses anything Rust would refuse as a provider ID', () => {
		expect(isDiscoverFamilyId('gf:')).toBe(false);
		expect(isDiscoverFamilyId('gf:Inter')).toBe(false);
		expect(isDiscoverFamilyId('gf:inter/../x')).toBe(false);
		expect(isDiscoverFamilyId('gf:inter tight')).toBe(false);
		expect(isDiscoverFamilyId(`gf:${'a'.repeat(157)}`)).toBe(true);
		expect(isDiscoverFamilyId(`gf:${'a'.repeat(158)}`)).toBe(false);
	});
});
