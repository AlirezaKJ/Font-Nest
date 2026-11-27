// An example mod. Copy this folder into mods/, then enable it in Settings.
import { panel, column, row, text, caption, field, button, divider, specimen } from 'fontnest';

const notesIn = (ctx) => ctx.storage.get('notes') ?? {};

export default {
	render(ctx) {
		const family = ctx.selection.family();
		const notes = notesIn(ctx);
		if (family && ctx.state.draftFor !== family.id) {
			ctx.state.draftFor = family.id;
			ctx.state.draft = notes[family.id]?.text ?? '';
		}
		const others = Object.entries(notes)
			.filter(([id]) => id !== family?.id)
			.slice(0, 12);

		return panel(
			{
				title: 'Family notes',
				subtitle: family ? family.name : 'Select a family in the library'
			},
			family &&
				column(
					{ gap: 8 },
					specimen({ family: family.id, size: 28 }),
					field({
						id: 'note',
						label: `Note on ${family.name}`,
						value: ctx.state.draft,
						placeholder: 'Pairs well with…',
						multiline: true,
						onInput: 'type'
					}),
					row(
						{ gap: 8 },
						button({
							id: 'save',
							label: 'Save note',
							variant: 'primary',
							onClick: 'save'
						}),
						notes[family.id] &&
							button({
								id: 'remove',
								label: 'Remove',
								variant: 'ghost',
								onClick: 'remove'
							})
					)
				),
			others.length > 0 && divider(),
			others.length > 0 && caption('Other notes'),
			others.map(([id, note]) =>
				row(
					{ id: `open:${id}`, onClick: 'open', gap: 8 },
					column(
						{ gap: 2 },
						text({ weight: 600 }, note.family),
						text({ size: 'label', color: 'muted', truncate: true }, note.text)
					)
				)
			)
		);
	},

	on(ctx, event) {
		const notes = notesIn(ctx);
		const family = ctx.selection.family();
		if (event.action === 'type') {
			ctx.state.draft = event.value;
		} else if (event.action === 'save' && family) {
			notes[family.id] = { family: family.name, text: ctx.state.draft ?? '' };
			ctx.storage.set('notes', notes);
		} else if (event.action === 'remove' && family) {
			delete notes[family.id];
			ctx.storage.set('notes', notes);
			ctx.state.draft = '';
		} else if (event.action === 'open') {
			ctx.preview(event.id.slice('open:'.length));
		} else if (event.action === 'clear') {
			ctx.storage.remove('notes');
			ctx.state.draft = '';
		}
	}
};
