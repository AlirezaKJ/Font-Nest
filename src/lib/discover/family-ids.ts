/**
 * The shape a Discover family's ID takes: the provider's prefix and the family's slug. These are
 * the characters Rust accepts for a provider ID (`google_fonts::is_safe_id`), within its length
 * limit, and with no second colon, which is what tells a family from one of its files.
 */
const DISCOVER_FAMILY_ID = /^gf:[a-z0-9-]{1,157}$/;

/**
 * Whether an ID names a family in the Discover catalogue rather than one on this computer.
 *
 * Saved previews hold both kinds in one list, and the list is read back from a file a person can
 * edit, so the shape is checked before an ID is looked up or handed to Rust.
 */
export function isDiscoverFamilyId(value: string): boolean {
	return DISCOVER_FAMILY_ID.test(value);
}
