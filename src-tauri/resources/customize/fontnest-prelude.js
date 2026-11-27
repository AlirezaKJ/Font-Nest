// The `fontnest` module every mod can import. Each helper returns a plain object describing part
// of a panel; FontNest checks the whole tree before anything is drawn, so a helper never touches
// the window itself. See fontnest.d.ts in the customization folder for every option.

const isChild = (value) =>
	typeof value === 'string' ||
	typeof value === 'number' ||
	Array.isArray(value) ||
	value === null ||
	value === false ||
	value === undefined ||
	(typeof value === 'object' && typeof value.type === 'string');

function split(args) {
	if (args.length === 0) return [{}, []];
	const [first, ...rest] = args;
	return isChild(first) ? [{}, args] : [first, rest];
}

const children = (list) =>
	list
		.flat(Infinity)
		.filter(
			(child) => child !== null && child !== undefined && child !== false && child !== true
		)
		.map((child) => (typeof child === 'number' ? String(child) : child));

const container =
	(type) =>
	(...args) => {
		const [props, rest] = split(args);
		const own = Array.isArray(props.children) ? props.children : [];
		return { ...props, type, children: children([...own, ...rest]) };
	};

export const panel = container('panel');
export const column = container('column');
export const row = container('row');
export const list = container('list');

export function text(first, second) {
	if (typeof first === 'string' || typeof first === 'number') {
		return { type: 'text', text: String(first) };
	}
	return { ...first, type: 'text', text: String(second ?? first?.text ?? '') };
}

export const heading = (value) => ({
	type: 'text',
	size: 'title',
	weight: 600,
	text: String(value)
});
export const caption = (value) => ({
	type: 'text',
	size: 'label',
	color: 'muted',
	text: String(value)
});

export function button(props, label) {
	return { ...props, type: 'button', label: String(label ?? props.label ?? '') };
}

export function chip(props, label) {
	if (typeof props === 'string') return { type: 'chip', label: props };
	return { ...props, type: 'chip', label: String(label ?? props.label ?? '') };
}

export const toggle = (props) => ({ ...props, type: 'toggle', checked: Boolean(props.checked) });
export const field = (props) => ({ ...props, type: 'field', value: String(props.value ?? '') });
export const specimen = (props) => ({ ...props, type: 'specimen' });
export const divider = () => ({ type: 'divider' });
export const icon = (name, props = {}) =>
	typeof name === 'string' ? { ...props, type: 'icon', name } : { ...name, type: 'icon' };
export const spacer = (size) =>
	size === undefined ? { type: 'spacer' } : { type: 'spacer', size };
