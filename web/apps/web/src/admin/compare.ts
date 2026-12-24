import type { AdminKey } from '../i18n/pages/admin.ts';
import type { FieldErrors, Row, SettingsGroup } from './groups.ts';

/** A line of a settings group that differs between two versions. */
export interface Difference<Label = AdminKey> {
  readonly label: Label;
  readonly before: string;
  readonly after: string;
}

/** The lines that read differently; a line that only one side has reads `none` on the other. */
export function differences<Label = AdminKey>(
  before: readonly Row<Label>[],
  after: readonly Row<Label>[],
  none: string,
): readonly Difference<Label>[] {
  const labels = new Set([...before, ...after].map((row) => row.label));
  const textOf = (rows: readonly Row<Label>[], label: Label): string =>
    rows.find((row) => row.label === label)?.text ?? none;
  return [...labels]
    .map((label) => ({ label, before: textOf(before, label), after: textOf(after, label) }))
    .filter((row) => row.before !== row.after);
}

/**
 * The fields a `422` names, as texts of the form. A pointer into a list (`names/2`) counts as a place in
 * that field; a pointer the form has a text of its own for (`password/value`) stands for itself. `undefined` when it names a field the form does not know: then it is no mistake of the visitor.
 */
export function errorsOf(
  group: Pick<SettingsGroup<never, object>, 'invalid'>,
  fields: ReadonlyMap<string, string>,
): FieldErrors | undefined {
  const places = new Map<string, number[]>();
  for (const pointer of fields.keys()) {
    const [, index] = pointer.split('/');
    const field = pointer in group.invalid ? pointer : pointer.replace(/\/.*/, '');
    const known = places.get(field) ?? [];
    places.set(field, /^\d+$/.test(String(index)) ? [...known, Number(index) + 1] : known);
  }
  const errors: Record<string, () => string> = {};
  for (const [field, found] of places) {
    const text = group.invalid[field];
    if (text === undefined) {
      return undefined;
    }
    errors[field] = () => text(found);
  }
  return places.size === 0 ? undefined : errors;
}
